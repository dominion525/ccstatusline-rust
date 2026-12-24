//! Keeps git from running programs that a repository's own config names.
//!
//! The status line runs git wherever the session is, including inside a project
//! just downloaded. Filter drivers run when `status` or `diff` reads a changed
//! file again, so those defined by the repository itself are turned off, except
//! for the ones that well-known tools install.

use std::fs;
use std::io;
use std::path::Path;

use crate::js;
use crate::node::resolve;

/// For every command. They turn off fsmonitor, stop git from using a bare
/// repository it found by searching upward, and keep `diff` from writing the index.
/// Writing it takes .git/index.lock, even without optional locks, and runs a hook.
pub const ARGS: [&str; 6] = [
    "-c",
    "core.fsmonitor=",
    "-c",
    "safe.bareRepository=explicit",
    "-c",
    "diff.autoRefreshIndex=false",
];

/// The same for the git that other programs run, as environment variables after
/// those that `GIT_CONFIG_COUNT` already counts.
pub fn env(count: Option<&str>) -> Vec<(String, String)> {
    let settings = [("core.fsmonitor", ""), ("safe.bareRepository", "explicit")];
    let start = count.and_then(js::parse_int).unwrap_or(0).max(0) as usize;
    let mut env = vec![(
        "GIT_CONFIG_COUNT".to_owned(),
        (start + settings.len()).to_string(),
    )];
    for (index, (key, value)) in (start..).zip(settings) {
        env.push((format!("GIT_CONFIG_KEY_{index}"), key.to_owned()));
        env.push((format!("GIT_CONFIG_VALUE_{index}"), value.to_owned()));
    }
    env
}

/// The options that keep a command that reads the work tree from running external
/// diff tools or going into submodules, whose own config isn't checked. `None` for
/// other commands.
pub fn work_tree_args(subcommand: &str) -> Option<&'static [&'static str]> {
    match subcommand {
        "status" => Some(&["--ignore-submodules=dirty"]),
        "diff" => Some(&[
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=dirty",
        ]),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ConfigEntry<'a> {
    /// Whether the repository's own config has it, and not the user's.
    is_from_repository: bool,
    key: &'a str,
    value: &'a str,
}

/// Reads what `git config -z --get-regexp` prints: `<key>\n<value>\0` for each
/// entry, after `<scope>\0` with `--show-scope`. Without scopes, all entries count
/// as the repository's own.
pub fn parse_config(output: &str, has_scopes: bool) -> Vec<ConfigEntry<'_>> {
    let mut fields = output.split('\0');
    let mut entries = Vec::new();
    loop {
        let scope = if has_scopes {
            fields.next()
        } else {
            Some("local")
        };
        let (Some(scope), Some(field)) = (scope, fields.next()) else {
            return entries;
        };
        let (key, value) = field.split_once('\n').unwrap_or((field, ""));
        if !key.is_empty() {
            entries.push(ConfigEntry {
                is_from_repository: matches!(scope, "local" | "worktree"),
                key,
                value,
            });
        }
    }
}

/// The arguments that turn off the repository's own filters. `None` when that
/// can't be done, so the command must not run. `search_path` is the user's PATH.
pub fn filter_overrides(
    entries: &[ConfigEntry],
    work_trees: &[&Path],
    search_path: &str,
) -> Option<Vec<String>> {
    let mut names: Vec<&str> = Vec::new();
    for entry in entries.iter().filter(|entry| entry.is_from_repository) {
        // Git LFS runs the commands of its extensions, even if the user installed it.
        // It reads the config line by line, so a value with several lines can pass
        // for one.
        let key = entry.key.to_ascii_lowercase();
        let value = entry.value.to_ascii_lowercase();
        if key.starts_with("lfs.extension.")
            || (value.contains('\n') && value.contains("lfs.extension"))
        {
            return None;
        }
        let named = entry.key.strip_prefix("filter.");
        let Some((name, key)) = named.and_then(|key| key.rsplit_once('.')) else {
            continue;
        };
        if matches!(key, "clean" | "smudge" | "process")
            && !is_known_command(key, entry.value, work_trees, search_path)
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    // The command line can't have a name with a `=`. An empty name or one that wasn't
    // UTF-8, and so was changed when read, might not reach the same filter.
    let is_unusable = |name: &&str| name.is_empty() || name.contains(['=', '\u{fffd}']);
    if names.iter().any(is_unusable) {
        return None;
    }
    let settings = ["clean=", "smudge=", "process=", "required=false"];
    let args = names.iter().flat_map(|name| {
        settings
            .iter()
            .flat_map(move |setting| ["-c".to_owned(), format!("filter.{name}.{setting}")])
    });
    Some(args.collect())
}

/// Whether Git LFS or git-crypt installed the filter. Without them, all of their
/// files would show as changed.
fn is_known_command(key: &str, command: &str, work_trees: &[&Path], search_path: &str) -> bool {
    // With --skip after `git lfs install --skip-smudge`
    let lfs: &[&str] = match key {
        "clean" => &["git-lfs clean -- %f"],
        "smudge" => &["git-lfs smudge -- %f", "git-lfs smudge --skip -- %f"],
        _ => &["git-lfs filter-process", "git-lfs filter-process --skip"],
    };
    lfs.contains(&command) || is_git_crypt(key, command, work_trees, search_path).unwrap_or(false)
}

/// git-crypt writes its absolute path, quoted, then the key and maybe
/// ` --key-name <name>`. Git runs the command through a shell, so nothing else may
/// be in it. The program must be the one the user installed: anyone can name one
/// git-crypt and put it next to the repository.
fn is_git_crypt(key: &str, command: &str, work_trees: &[&Path], search_path: &str) -> Option<bool> {
    if !matches!(key, "clean" | "smudge") {
        return None;
    }
    let (program, arguments) = match command.strip_prefix('"') {
        Some(rest) => rest.split_once("\" ")?,
        None => command.split_once(' ')?,
    };
    let is_quoted = command.starts_with('"');
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let has_only_path_characters = program
        .chars()
        .all(|c| is_word(c) || r"./\:+@-".contains(c) || (is_quoted && c == ' '));

    let has_only_the_key = match arguments.strip_prefix(key)? {
        "" => true,
        rest => {
            let name = rest.strip_prefix(" --key-name ")?;
            !name.is_empty() && name.chars().all(|c| is_word(c) || c == '-')
        }
    };

    let has_drive = matches!(program.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic());
    let is_absolute = program.starts_with('/') || has_drive;
    let name = program.rsplit(['/', '\\']).next();
    Some(
        has_only_path_characters
            && has_only_the_key
            && is_absolute
            && matches!(name, Some("git-crypt" | "git-crypt.exe"))
            && is_on_path(program, search_path)
            && !work_trees
                .iter()
                .any(|work_tree| may_be_inside(program, work_tree)),
    )
}

/// Whether the program is a git-crypt on the PATH, following links.
fn is_on_path(program: &str, search_path: &str) -> bool {
    let Ok(program) = identity(Path::new(program)) else {
        return false;
    };
    std::env::split_paths(search_path)
        .filter(|directory| directory.is_absolute())
        .flat_map(|directory| ["git-crypt", "git-crypt.exe"].map(|name| directory.join(name)))
        .any(|installed| identity(&installed).is_ok_and(|installed| installed == program))
}

/// The same for every path to a file. On macOS, not even canonical paths are:
/// /System/Volumes/Data has everything under another name.
#[cfg(unix)]
fn identity(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn identity(path: &Path) -> io::Result<std::path::PathBuf> {
    fs::canonicalize(path)
}

/// Whether the program could come from the repository, following links. Also when
/// that can't be told: a path that depends on the process, such as
/// /proc/self/cwd, leads somewhere else in git.
fn may_be_inside(program: &str, work_tree: &Path) -> bool {
    let lexical = resolve(Path::new("/"), program);
    if ["/proc", "/dev"]
        .iter()
        .any(|root| lexical.starts_with(root))
    {
        return true;
    }
    let (Ok(program), Ok(work_tree)) = (fs::canonicalize(program), identity(work_tree)) else {
        return true;
    };
    program
        .ancestors()
        .any(|ancestor| identity(ancestor).is_ok_and(|ancestor| ancestor == work_tree))
}

/// Ported from src/utils/__tests__/git-hardening.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn adds_to_the_config_in_the_environment() {
        for (count, first) in [
            (None, 0),
            (Some(""), 0),
            (Some("x"), 0),
            (Some("-1"), 0),
            (Some("2"), 2),
        ] {
            let expected = [
                ("GIT_CONFIG_COUNT".to_owned(), (first + 2).to_string()),
                (
                    format!("GIT_CONFIG_KEY_{first}"),
                    "core.fsmonitor".to_owned(),
                ),
                (format!("GIT_CONFIG_VALUE_{first}"), String::new()),
                (
                    format!("GIT_CONFIG_KEY_{}", first + 1),
                    "safe.bareRepository".to_owned(),
                ),
                (
                    format!("GIT_CONFIG_VALUE_{}", first + 1),
                    "explicit".to_owned(),
                ),
            ];
            assert_eq!(env(count), expected, "{count:?}");
        }
    }

    fn overrides(entries: &[(&str, &str, &str)]) -> Option<Vec<String>> {
        let output: String = entries
            .iter()
            .map(|(scope, key, value)| format!("{scope}\0{key}\n{value}\0"))
            .collect();
        filter_overrides(&parse_config(&output, true), &[Path::new("/repo")], "")
    }

    fn turned_off(names: &[&str]) -> Option<Vec<String>> {
        let args = names.iter().flat_map(|name| {
            [
                "-c".to_owned(),
                format!("filter.{name}.clean="),
                "-c".to_owned(),
                format!("filter.{name}.smudge="),
                "-c".to_owned(),
                format!("filter.{name}.process="),
                "-c".to_owned(),
                format!("filter.{name}.required=false"),
            ]
        });
        Some(args.collect())
    }

    #[test]
    fn reads_entries_with_and_without_scopes() {
        let entry = |is_from_repository, key, value| ConfigEntry {
            is_from_repository,
            key,
            value,
        };
        assert_eq!(
            parse_config(
                "local\0filter.evil.clean\ntouch x; cat\0global\0filter.my.dotted.smudge\ncat\0",
                true
            ),
            [
                entry(true, "filter.evil.clean", "touch x; cat"),
                entry(false, "filter.my.dotted.smudge", "cat")
            ]
        );
        assert_eq!(
            parse_config("filter.evil.process\nrun\nme\0filter.a.clean\0", false),
            [
                entry(true, "filter.evil.process", "run\nme"),
                entry(true, "filter.a.clean", "")
            ]
        );
        assert_eq!(parse_config("", true), []);
    }

    #[test]
    fn turns_off_each_filter_of_the_repository_once() {
        assert_eq!(
            overrides(&[
                ("local", "filter.a.clean", "x"),
                ("local", "filter.a.smudge", "y"),
                ("worktree", "filter.b.process", "z"),
                ("local", "filter.c.required", "true"),
            ]),
            turned_off(&["a", "b"])
        );
    }

    #[test]
    fn leaves_the_users_own_filters_alone() {
        assert_eq!(
            overrides(&[
                ("global", "filter.mine.clean", "my-tool clean"),
                ("system", "filter.theirs.smudge", "their-tool smudge"),
            ]),
            turned_off(&[])
        );
    }

    #[test]
    fn keeps_git_lfs_unless_a_command_differs() {
        assert_eq!(
            overrides(&[
                ("local", "filter.lfs.clean", "git-lfs clean -- %f"),
                ("local", "filter.lfs.smudge", "git-lfs smudge -- %f"),
                ("local", "filter.lfs.process", "git-lfs filter-process"),
                ("local", "filter.lfs.required", "true"),
            ]),
            turned_off(&[])
        );
        assert_eq!(
            overrides(&[
                ("local", "filter.lfs.smudge", "git-lfs smudge --skip -- %f"),
                (
                    "local",
                    "filter.lfs.process",
                    "git-lfs filter-process --skip"
                ),
            ]),
            turned_off(&[])
        );
        for command in ["git-lfs filter-process; touch x", "git-lfs clean -- %f"] {
            assert_eq!(
                overrides(&[("local", "filter.lfs.process", command)]),
                turned_off(&["lfs"]),
                "{command}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeps_only_the_git_crypt_the_user_installed() {
        let root = TempDir::new();
        for directory in ["my apps", "repo/tools", "repository", "cellar", "beside"] {
            fs::create_dir_all(root.join(directory)).unwrap();
            fs::write(root.join(directory).join("git-crypt"), "").unwrap();
        }
        fs::write(root.join("my apps/git-crypt-helper"), "").unwrap();
        let link = |to: &str, from: &str| {
            std::os::unix::fs::symlink(root.join(to), root.join(from)).unwrap();
        };
        link("repo", "link");
        fs::create_dir(root.join("bin")).unwrap();
        link("cellar/git-crypt", "bin/git-crypt");
        // One in the repository doesn't count, even on the PATH
        let search_path = "ROOT/bin:ROOT/my apps:ROOT/repository:ROOT/repo/tools:beside";
        let search_path = search_path.replace("ROOT", root.str());

        for (command, is_kept) in [
            (r#""ROOT/my apps/git-crypt" clean"#, true),
            (r#""ROOT/my apps/git-crypt" clean --key-name work"#, true),
            ("ROOT/repository/git-crypt clean", true),
            (r#""ROOT/cellar/git-crypt" clean"#, true),
            (r#""ROOT/bin/git-crypt" clean"#, true),
            (r#""ROOT/beside/git-crypt" clean"#, false),
            (r#""ROOT/repo/tools/git-crypt" clean"#, false),
            (r#""ROOT/repository/../repo/tools/git-crypt" clean"#, false),
            (r#""ROOT/link/tools/git-crypt" clean"#, false),
            (r#""ROOT/missing/git-crypt" clean"#, false),
            (r#""/proc/self/cwd/tools/git-crypt" clean"#, false),
            (r#""//x/../dev/fd/3/git-crypt" clean"#, false),
            (r#""tools/git-crypt" clean"#, false),
            (r#""ROOT/my apps/git-crypt" clean; touch x"#, false),
            (r#""ROOT/my apps/git-crypt" clean --key-name "#, false),
            (r#""ROOT/my apps/git-crypt" clean --key-name a;b"#, false),
            (r#""ROOT/my apps/git-crypt" smudge"#, false),
            (r#""ROOT/my apps/git-crypt-helper" clean"#, false),
            (r#""/$(touch x)/git-crypt" clean"#, false),
            // Would import from the repository first
            (r#""/usr/bin/python3" -m nbstripout"#, false),
        ] {
            let command = command.replace("ROOT", root.str());
            let output = format!("local\0filter.crypt.clean\n{command}\0");
            let entries = parse_config(&output, true);
            let expected: &[&str] = if is_kept { &[] } else { &["crypt"] };
            assert_eq!(
                filter_overrides(&entries, &[&root.join("repo")], &search_path),
                turned_off(expected),
                "{command}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeps_git_crypt_only_for_what_it_installs() {
        let root = TempDir::new();
        fs::write(root.join("git-crypt"), "").unwrap();
        for (key, is_kept) in [("clean", true), ("smudge", true), ("process", false)] {
            let command = format!("\"{}/git-crypt\" {key}", root.str());
            let is_known = is_known_command(key, &command, &[], root.str());
            assert_eq!(is_known, is_kept, "{key}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_the_repository_under_its_other_name() {
        let root = TempDir::new();
        fs::write(root.join("git-crypt"), "").unwrap();
        let root = fs::canonicalize(&*root).unwrap();
        let program = format!("/System/Volumes/Data{}/git-crypt", root.display());
        assert!(Path::new(&program).exists());
        assert!(may_be_inside(&program, &root));
    }

    #[test]
    fn gives_up_on_git_lfs_extensions_of_the_repository() {
        let lfs = ("global", "filter.lfs.clean", "git-lfs clean -- %f");
        for (scope, key, expected) in [
            ("local", "lfs.extension.x.clean", None),
            ("worktree", "lfs.Extension.x.clean", None),
            ("global", "lfs.extension.x.clean", turned_off(&[])),
            ("local", "lfs.url", turned_off(&[])),
            (
                "local",
                "branch.docs/lfs.extension-setup.remote",
                turned_off(&[]),
            ),
            ("local", "branch.lfs.extension.x.remote", turned_off(&[])),
        ] {
            assert_eq!(
                overrides(&[lfs, (scope, key, "x")]),
                expected,
                "{scope} {key}"
            );
        }
        let injected = "a\nLFS.extension.x.clean=run";
        assert_eq!(overrides(&[lfs, ("local", "x.y", injected)]), None);
        assert_eq!(
            overrides(&[lfs, ("global", "x.y", injected)]),
            turned_off(&[])
        );
    }

    #[test]
    fn gives_up_on_a_name_that_cannot_be_overridden() {
        for name in ["a=b", "", "a\u{fffd}"] {
            let key = format!("filter.{name}.clean");
            assert_eq!(overrides(&[("local", &key, "x")]), None, "{key}");
        }
        assert_eq!(
            overrides(&[("global", "filter.a=b.clean", "x")]),
            turned_off(&[])
        );
    }
}
