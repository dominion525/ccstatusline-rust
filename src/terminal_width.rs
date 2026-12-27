//! How many columns the terminal has.

use std::fs;
use std::path::Path;

use crate::js;
use crate::node;
use crate::system::{Invocation, System};

/// How far up the process tree to look for a terminal.
const MAX_ANCESTORS: usize = 8;

/// Columns left free at the right edge for the padding Claude Code puts around
/// the status line.
const RESERVED_COLUMNS: usize = 5;

/// Where Linux tells about processes. Not every system has `ps`.
const PROC: &str = "/proc";

/// The columns a line may take.
pub fn usable(terminal_columns: usize) -> usize {
    terminal_columns.saturating_sub(RESERVED_COLUMNS)
}

/// `None` when no terminal is found.
pub fn detect(system: &dyn System, process_id: u32) -> Option<usize> {
    // Claude Code sets COLUMNS, as it gives the status line no terminal to ask
    ["CCSTATUSLINE_WIDTH", "COLUMNS"]
        .iter()
        .find_map(|name| parse_columns(&system.env(name)?))
        // Windows has none of what this asks
        .or_else(|| (!cfg!(windows)).then(|| probe(system, process_id, Path::new(PROC)))?)
}

fn parse_columns(text: &str) -> Option<usize> {
    let columns = usize::try_from(js::parse_int(text)?).ok()?;
    (columns > 0).then_some(columns)
}

/// Asks the terminal of the closest ancestor that has one.
fn probe(system: &dyn System, process_id: u32, proc: &Path) -> Option<usize> {
    probe_files(system, process_id, proc).or_else(|| probe_processes(system, process_id))
}

fn probe_files(system: &dyn System, process_id: u32, proc: &Path) -> Option<usize> {
    let mut id = process_id.to_string();
    for _ in 0..MAX_ANCESTORS {
        let stat = node::read_text(&proc.join(&id).join("stat"))?;
        // `40 (name) S 30 …`, where the name can have spaces and parentheses
        let (_, fields) = stat.rsplit_once(')')?;
        id = fields.split_whitespace().nth(1)?.to_owned();
        if matches!(id.as_str(), "0" | "1") {
            return None;
        }
        let mut files = (0..3).filter_map(|number| {
            let file = fs::read_link(proc.join(&id).join(format!("fd/{number}"))).ok()?;
            file.into_os_string().into_string().ok()
        });
        let is_terminal = |file: &String| {
            ["/dev/pts/", "/dev/tty"]
                .iter()
                .any(|start| file.starts_with(start))
        };
        let columns = files
            .find(is_terminal)
            .and_then(|device| columns_of(system, &device));
        if columns.is_some() {
            return columns;
        }
    }
    None
}

fn probe_processes(system: &dyn System, process_id: u32) -> Option<usize> {
    let (mut parent, _) = process(system, &process_id.to_string())?;
    for _ in 0..MAX_ANCESTORS {
        let (next, terminal) = process(system, &parent)?;
        if let Some(columns) = terminal.and_then(|name| columns_of(system, &format!("/dev/{name}")))
        {
            return Some(columns);
        }
        parent = next;
    }
    None
}

/// The parent of a process, and its terminal. Listing every process at once takes
/// `ps` far longer than a call for each ancestor.
fn process(system: &dyn System, id: &str) -> Option<(String, Option<String>)> {
    let output = system
        .run(&Invocation::new("ps", &["-o", "ppid=,tty=", "-p", id]))
        .ok()?;
    let mut fields = output.split_whitespace();
    let parent = fields.next()?.to_owned();
    let terminal = fields.next().filter(|name| !name.starts_with('?'));
    Some((parent, terminal.map(str::to_owned)))
}

fn columns_of(system: &dyn System, device: &str) -> Option<usize> {
    // GNU's stty and the BSDs' name the option differently
    let option = if cfg!(target_os = "linux") {
        "-F"
    } else {
        "-f"
    };
    let size = system
        .run(&Invocation::new("stty", &[option, device, "size"]))
        .ok()?;
    parse_columns(size.split_whitespace().nth(1)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;
    #[cfg(unix)]
    use crate::test_support::TempDir;

    /// So that ps has to answer.
    const NO_PROC: &str = "/nonexistent";

    #[test]
    fn takes_the_width_from_the_environment() {
        for (width, columns, expected) in [
            (Some("80"), Some("100"), 80),
            (Some("0"), Some("100"), 100),
            (Some("x"), Some("100"), 100),
            (Some(""), Some("90x"), 90),
            (None, Some(" 70"), 70),
        ] {
            let mut system = FakeSystem::new([]);
            for (name, value) in [("CCSTATUSLINE_WIDTH", width), ("COLUMNS", columns)] {
                if let Some(value) = value {
                    system.set_env(name, value);
                }
            }
            assert_eq!(detect(&system, 40), Some(expected), "{width:?} {columns:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn follows_the_files_of_processes_first() {
        let proc = TempDir::new();
        for (id, parent, file) in [
            (40, 30, None),
            (30, 20, Some("/dev/null")),
            (20, 10, Some("/dev/pts/3")),
            (10, 5, Some("/dev/tty1")),
            (5, 1, None),
        ] {
            let files = proc.join(format!("{id}/fd"));
            fs::create_dir_all(&files).unwrap();
            let stat = format!("{id} (a) b (c)) S {parent} 1 1 0\n");
            fs::write(proc.join(format!("{id}/stat")), stat).unwrap();
            if let Some(file) = file {
                std::os::unix::fs::symlink(file, files.join("2")).unwrap();
            }
        }
        for (outputs, expected, devices) in [
            (vec![Some("50 70\n")], Some(70), vec!["/dev/pts/3"]),
            (
                vec![None, Some("50 80\n")],
                Some(80),
                vec!["/dev/pts/3", "/dev/tty1"],
            ),
            // With ps after them
            (vec![None; 3], None, vec!["/dev/pts/3", "/dev/tty1"]),
        ] {
            let system = FakeSystem::new(outputs);
            assert_eq!(probe(&system, 40, &proc), expected);
            let commands = system.commands();
            for (command, device) in commands.iter().zip(&devices) {
                assert!(command.ends_with(&format!(" {device} size")), "{command}");
            }
            let asks_ps = usize::from(expected.is_none());
            assert_eq!(commands.len(), devices.len() + asks_ps);
        }
    }

    #[test]
    fn asks_the_closest_terminal_that_answers() {
        let own = Some("   30 ??\n");
        let system = FakeSystem::new([own, Some(" 20 ??"), Some(" 10 ttys002"), Some("50 120\n")]);
        assert_eq!(probe(&system, 40, NO_PROC.as_ref()), Some(120));
        let commands = system.commands();
        assert_eq!(commands[0], "ps -o ppid=,tty= -p 40");
        assert_eq!(commands[2], "ps -o ppid=,tty= -p 20");
        assert!(commands[3].ends_with(" /dev/ttys002 size"));

        for unusable in [None, Some("0 0\n"), Some("")] {
            let system = FakeSystem::new([
                own,
                Some("10 ttys002"),
                unusable,
                Some("1 ttys001"),
                Some("50 90\n"),
            ]);
            assert_eq!(
                probe(&system, 40, NO_PROC.as_ref()),
                Some(90),
                "{unusable:?}"
            );
        }
    }

    #[test]
    fn finds_no_width_without_a_terminal() {
        assert_eq!(probe(&FakeSystem::new([None]), 40, NO_PROC.as_ref()), None);
        assert_eq!(
            probe(
                &FakeSystem::new([Some("1 ??"), Some("0 ??"), None]),
                40,
                NO_PROC.as_ref()
            ),
            None
        );
    }

    #[test]
    fn gives_up_after_eight_ancestors() {
        let system = FakeSystem::new([Some("9 ??"); 9]);
        assert_eq!(probe(&system, 40, NO_PROC.as_ref()), None);
        assert_eq!(system.commands().len(), 9);
    }
}
