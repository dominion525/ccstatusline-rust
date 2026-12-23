//! Runs jj (Jujutsu).

use crate::system::{Invocation, System};

/// jj finds its workspace from the nearest .jj above, past a git repository's
/// own root.
pub fn is_inside_repository(system: &dyn System, cwd: Option<&str>) -> bool {
    system
        .run(&Invocation {
            cwd,
            ..Invocation::new("jj", &["--color=never", "root"])
        })
        .is_ok_and(|output| !crate::js::trim_end(&output).is_empty())
}
