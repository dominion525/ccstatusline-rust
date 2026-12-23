//! How many columns the terminal has.

use crate::js;
use crate::system::{Invocation, System};

/// How far up the process tree to look for a terminal.
const MAX_ANCESTORS: usize = 8;

/// Columns left free at the right edge for the padding Claude Code puts around
/// the status line.
const RESERVED_COLUMNS: usize = 5;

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
        .or_else(|| probe(system, process_id))
}

fn parse_columns(text: &str) -> Option<usize> {
    let columns = usize::try_from(js::parse_int(text)?).ok()?;
    (columns > 0).then_some(columns)
}

/// Asks the terminal of the closest ancestor that has one.
fn probe(system: &dyn System, process_id: u32) -> Option<usize> {
    let (mut parent, _) = process(system, &process_id.to_string())?;
    for _ in 0..MAX_ANCESTORS {
        let (next, terminal) = process(system, &parent)?;
        if let Some(columns) = terminal.and_then(|name| columns_of(system, &name)) {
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

fn columns_of(system: &dyn System, terminal: &str) -> Option<usize> {
    let device = format!("/dev/{terminal}");
    // GNU's stty and the BSDs' name the option differently
    let option = if cfg!(target_os = "linux") {
        "-F"
    } else {
        "-f"
    };
    let size = system
        .run(&Invocation::new("stty", &[option, &device, "size"]))
        .ok()?;
    parse_columns(size.split_whitespace().nth(1)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;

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

    #[test]
    fn asks_the_closest_terminal_that_answers() {
        let own = Some("   30 ??\n");
        let mut system =
            FakeSystem::new([own, Some(" 20 ??"), Some(" 10 ttys002"), Some("50 120\n")]);
        system.set_env("COLUMNS", "-5");
        assert_eq!(detect(&system, 40), Some(120));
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
            assert_eq!(detect(&system, 40), Some(90), "{unusable:?}");
        }
    }

    #[test]
    fn finds_no_width_without_a_terminal() {
        assert_eq!(detect(&FakeSystem::new([None]), 40), None);
        assert_eq!(
            detect(&FakeSystem::new([Some("1 ??"), Some("0 ??"), None]), 40),
            None
        );
    }

    #[test]
    fn gives_up_after_eight_ancestors() {
        let system = FakeSystem::new([Some("9 ??"); 9]);
        assert_eq!(detect(&system, 40), None);
        assert_eq!(system.commands().len(), 9);
    }
}
