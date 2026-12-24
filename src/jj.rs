//! Runs jj (Jujutsu).

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::git::LineChanges;
use crate::js;
use crate::system::{Invocation, System};

/// Keeps jj from running any signing program. Without recording the files it signs
/// nothing, but the config can also redefine what a template shows, as whether a
/// signature is valid.
const WITHOUT_SIGNING: [&str; 4] = [
    "--ignore-working-copy",
    r#"--config=signing.backends.gpg.program="""#,
    r#"--config=signing.backends.gpgsm.program="""#,
    r#"--config=signing.backends.ssh.program="""#,
];

pub struct Jj<'a> {
    system: &'a dyn System,
    cwd: Option<&'a str>,
    /// What the commands of this render printed. Unlike the original, which runs
    /// them for each widget again.
    outputs: RefCell<HashMap<String, Option<String>>>,
    can_sign: OnceCell<bool>,
}

impl<'a> Jj<'a> {
    pub fn new(system: &'a dyn System, cwd: Option<&'a str>) -> Self {
        Jj {
            system,
            cwd,
            outputs: RefCell::default(),
            can_sign: OnceCell::new(),
        }
    }

    /// The top directory of the workspace. jj finds it from the nearest .jj above,
    /// past a git repository's own root.
    pub fn root(&self) -> Option<String> {
        self.run(&["root"]).filter(|root| !root.is_empty())
    }

    /// The first line of the description, which can be empty.
    pub fn description(&self) -> Option<String> {
        self.log("@", "description.first_line()")
    }

    /// The shortest prefix of the change ID that no other change has.
    pub fn change_id(&self) -> Option<String> {
        self.log("@", "change_id.shortest()")
            .filter(|id| !id.is_empty())
    }

    /// The nearest bookmarks, of this change or the ones before it. Marked as jj does
    /// when they differ from their remote or are in conflict.
    pub fn bookmarks(&self) -> Vec<String> {
        // One line for each head, whose bookmarks would run together
        let output = self.log("heads(::@ & bookmarks())", r#"bookmarks ++ "\n""#);
        let output = output.unwrap_or_default();
        let names = output.split(js::is_whitespace);
        let names = names.filter(|name| !name.is_empty());
        names.map(str::to_owned).collect()
    }

    /// The name of the workspace.
    pub fn workspace(&self) -> Option<String> {
        // With a line break of its own, as jj takes one from the original
        let template = "if(target.current_working_copy(), name ++ \"\n\")";
        let output = self.show(&["workspace", "list", "--template", template])?;
        let mut names = output.split('\n').map(js::trim);
        names.find(|name| !name.is_empty()).map(str::to_owned)
    }

    /// None when jj fails, as in the original.
    pub fn line_changes(&self) -> LineChanges {
        let stat = self.show(&["diff", "--stat"]).unwrap_or_default();
        // After a line for each file, whose name can look like the last one
        LineChanges::parse(stat.lines().next_back().unwrap_or_default())
    }

    fn log(&self, revisions: &str, template: &str) -> Option<String> {
        self.show(&["log", "--no-graph", "-r", revisions, "-T", template])
    }

    /// Runs a command that first records the files as they are now, which signs the
    /// change when the config says so. A repository's own config can name any program
    /// for that, so with one that might, shows what was last recorded instead.
    fn show(&self, args: &[&str]) -> Option<String> {
        if *self.can_sign.get_or_init(|| self.may_sign_by_own_config()) {
            self.run(&[&WITHOUT_SIGNING, args].concat())
        } else {
            self.run(args)
        }
    }

    fn may_sign_by_own_config(&self) -> bool {
        let Some(root) = self.path(&["root"]) else {
            return true;
        };
        let workspace = root.join(".jj");
        // A file with the path to it in all workspaces but the first
        let mut repository = workspace.join("repo");
        if repository.is_file() {
            let Ok(path) = fs::read_to_string(&repository) else {
                return true;
            };
            repository = workspace.join(path);
        }
        if !repository.is_dir() {
            return true;
        }
        // Newer versions keep the config in the user's directory, under this ID. They
        // move the older files there, even those that came with the repository
        let is_moved_and_may_sign = |id: &Path, option: &str| {
            fs::symlink_metadata(id).is_ok()
                && self
                    .path(&["config", "path", option])
                    .is_none_or(|path| may_sign(&path))
        };
        may_sign(&repository.join("config.toml"))
            || may_sign(&workspace.join("workspace-config.toml"))
            || is_moved_and_may_sign(&repository.join("config-id"), "--repo")
            || is_moved_and_may_sign(&workspace.join("workspace-config-id"), "--workspace")
    }

    /// The path that the command prints, or `None` when it isn't known exactly.
    fn path(&self, args: &[&str]) -> Option<PathBuf> {
        let output = self.run_untrimmed(args)?;
        // The name can end in whitespace too
        let path = output.strip_suffix('\n').unwrap_or(&output);
        // What stands for bytes that aren't UTF-8
        (!path.contains(char::REPLACEMENT_CHARACTER)).then(|| path.into())
    }

    /// The output without trailing whitespace, or `None` when jj fails.
    fn run(&self, args: &[&str]) -> Option<String> {
        let output = self.run_untrimmed(args)?;
        Some(js::trim_end(&output).to_owned())
    }

    fn run_untrimmed(&self, args: &[&str]) -> Option<String> {
        let mut outputs = self.outputs.borrow_mut();
        let output = outputs.entry(args.join("\0")).or_insert_with(|| {
            // The user's config can ask for colors even without a terminal
            let args = [&["--color=never"], args].concat();
            let output = self.system.run(&Invocation {
                cwd: self.cwd,
                ..Invocation::new("jj", &args)
            });
            output.ok()
        });
        output.clone()
    }
}

/// Whether the config file mentions signing, or can't be read to tell. Asking jj for
/// the settings would miss those that only apply to some commands.
fn may_sign(config: &Path) -> bool {
    match fs::metadata(config) {
        Ok(metadata) if metadata.is_file() => fs::read(config).map_or(true, |content| {
            // TOML can also spell a letter by its number
            let marks: [&[u8]; 4] = [b"signing", br"\u", br"\U", br"\x"];
            marks
                .iter()
                .any(|mark| memchr::memmem::find(&content, mark).is_some())
        }),
        Ok(_) => true,
        Err(error) => error.kind() != ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir};

    const SIGNING: &str = "[signing]\nbehavior = \"force\"\n";

    /// The commands after `jj root` for a workspace with these files.
    fn commands(files: &[(&str, &str)], outputs: &[Option<&str>]) -> Vec<String> {
        let directory = TempDir::new();
        if !files.iter().any(|(name, _)| *name == ".jj/repo") {
            fs::create_dir_all(directory.join(".jj/repo")).unwrap();
        }
        for (name, content) in files {
            let path = directory.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let config = directory.join("config.toml");
        let outputs = outputs
            .iter()
            .map(|output| output.map(|o| o.replace("{config}", config.to_str().unwrap())));
        let outputs: Vec<_> = [Some(directory.str().to_owned())]
            .into_iter()
            .chain(outputs)
            .collect();
        let system = FakeSystem::new(outputs.iter().map(Option::as_deref));
        let jj = Jj::new(&system, None);
        jj.line_changes();
        // Looked up once
        jj.line_changes();
        system.commands().split_off(1)
    }

    const RECORDS: &str = "jj --color=never diff --stat";
    const ONLY_READS: &str = "jj --color=never --ignore-working-copy \
        --config=signing.backends.gpg.program=\"\" \
        --config=signing.backends.gpgsm.program=\"\" \
        --config=signing.backends.ssh.program=\"\" diff --stat";
    const REPO_PATH: &str = "jj --color=never config path --repo";
    const WORKSPACE_PATH: &str = "jj --color=never config path --workspace";

    #[test]
    fn records_the_files_unless_the_repository_may_name_a_signing_program() {
        for (files, expected) in [
            (vec![], RECORDS),
            (
                vec![(".jj/repo/config.toml", "ui.color = \"never\"\n")],
                RECORDS,
            ),
            (vec![(".jj/repo/config.toml", SIGNING)], ONLY_READS),
            (
                vec![(".jj/repo/config.toml", r#""sign\u0069ng".x = 1"#)],
                ONLY_READS,
            ),
            (vec![(".jj/repo/config.toml/directory", "")], ONLY_READS),
            (vec![(".jj/workspace-config.toml", SIGNING)], ONLY_READS),
            // A workspace that isn't the first
            (
                vec![
                    (".jj/repo", "../first/repo"),
                    ("first/repo/config.toml", SIGNING),
                ],
                ONLY_READS,
            ),
            (
                vec![
                    (".jj/repo", "../first/repo"),
                    ("first/repo/config.toml", ""),
                ],
                RECORDS,
            ),
        ] {
            assert_eq!(commands(&files, &[Some("")]), [expected], "{files:?}");
        }
    }

    #[test]
    fn does_not_take_another_directory_for_the_workspace() {
        let directory = TempDir::new();
        for name in ["a", "\u{fffd}"] {
            fs::create_dir_all(directory.join(name).join(".jj/repo")).unwrap();
        }
        for (name, expected) in [
            ("a", RECORDS),
            // Nothing by that name, though there is without the space
            ("a ", ONLY_READS),
            ("\u{fffd}", ONLY_READS),
        ] {
            let root = format!("{}/{name}\n", directory.str());
            let system = FakeSystem::new([Some(root.as_str()), Some("")]);
            Jj::new(&system, None).line_changes();
            assert_eq!(system.commands()[1..], [expected], "{name:?}");
        }
    }

    #[test]
    fn asks_jj_where_a_moved_config_is() {
        let path = Some("{config}\n");
        for (id, asks) in [
            (".jj/repo/config-id", REPO_PATH),
            (".jj/workspace-config-id", WORKSPACE_PATH),
        ] {
            for (config, path, expected) in [
                (SIGNING, path, ONLY_READS),
                ("", path, RECORDS),
                ("", None, ONLY_READS),
            ] {
                let files = [(id, "0123"), ("config.toml", config)];
                assert_eq!(commands(&files, &[path, Some("")]), [asks, expected]);
            }
        }
    }
}
