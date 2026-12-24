//! Writing files that several renders, of this port and the original, share.

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::node;

/// A temporary file this old was left behind.
const ORPHAN_AGE_MS: f64 = 60.0 * 1000.0;

/// So was a lock this old, as one is held for moments.
const STALE_LOCK_MS: f64 = 2000.0;

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

/// Replaces the file, so that no other render reads half of it. Failing to only
/// costs what was new. Also removes the temporary files of renders that ended
/// before they could.
pub fn replace(path: &Path, content: &str, now_ms: f64) {
    replace_by(path, now_ms, |temporary| fs::write(temporary, content));
}

/// The same for a file that only the user can read.
pub fn replace_private(path: &Path, content: &str, now_ms: f64) {
    replace_by(path, now_ms, |temporary| create_private(temporary, content));
}

fn replace_by(path: &Path, now_ms: f64, write: impl Fn(&Path) -> io::Result<()>) {
    let temporary = with_suffix(path, &format!(".{}.tmp", std::process::id()));
    let written = write(&temporary).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    remove_orphans(path, now_ms);
}

fn remove_orphans(path: &Path, now_ms: f64) {
    let entries = path.parent().map(fs::read_dir);
    for entry in entries.into_iter().flatten().flatten().flatten() {
        let name = entry.file_name();
        let process = (name.to_str())
            .and_then(|name| name.strip_prefix(path.file_name()?.to_str()?))
            .and_then(|name| name.strip_prefix('.')?.strip_suffix(".tmp"));
        let is_temporary = process
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
        let path = entry.path();
        if is_temporary && node::mtime_ms(&path).is_some_and(|ms| now_ms - ms >= ORPHAN_AGE_MS) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Runs the update unless another render is at one of the same file. Without a
/// way to lock, it runs all the same.
pub fn update<T>(path: &Path, now_ms: f64, update: impl FnOnce() -> T) -> Option<T> {
    let lock = with_suffix(path, ".lock");
    let create = || fs::File::create_new(&lock);
    let has_lock = match create() {
        Ok(_) => true,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let is_stale = node::mtime_ms(&lock).is_some_and(|ms| now_ms - ms > STALE_LOCK_MS);
            if !is_stale || fs::remove_file(&lock).and_then(|()| create()).is_err() {
                return None;
            }
            true
        }
        Err(_) => false,
    };
    let result = update();
    if has_lock {
        let _ = fs::remove_file(lock);
    }
    Some(result)
}

/// Creates a directory that only the user can use, and those above it, unless it
/// exists.
pub fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Creates a file that only the user can read. Fails if there is one.
pub fn create_private(path: &Path, content: &str) -> io::Result<()> {
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content.as_bytes())
}

/// Ported from src/utils/__tests__/daily-state.test.ts and
/// session-usage-history.test.ts.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_support::{TempDir, set_mtime};

    const NOW: f64 = 1_793_196_000_000.0;

    fn leave(directory: &TempDir, name: &str, modified_ms: f64) {
        let path = directory.join(name);
        fs::write(&path, "").unwrap();
        set_mtime(&path, Duration::from_millis(modified_ms as u64));
    }

    fn files(directory: &TempDir) -> Vec<String> {
        let entries = fs::read_dir(&**directory).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn removes_what_other_renders_left() {
        let directory = TempDir::new();
        let old = NOW - 120_000.0;
        leave(&directory, "daily.json.4242.tmp", old);
        leave(&directory, "daily.json.4141.tmp", NOW - 60_000.0);
        leave(&directory, "daily.json.4343.tmp", NOW - 10_000.0);
        leave(&directory, "daily.json.bak.tmp", old);
        leave(&directory, "daily.json.tmp", old);
        leave(&directory, "history.json.4444.tmp", old);
        replace(&directory.join("daily.json"), "{}", NOW);
        assert_eq!(
            files(&directory),
            [
                "daily.json",
                "daily.json.4343.tmp",
                "daily.json.bak.tmp",
                "daily.json.tmp",
                "history.json.4444.tmp"
            ]
        );
    }

    #[test]
    fn leaves_no_temporary_file_after_failing() {
        let directory = TempDir::new();
        fs::create_dir(directory.join("daily.json")).unwrap();
        replace(&directory.join("daily.json"), "{}", NOW);
        assert_eq!(files(&directory), ["daily.json"]);
    }

    #[test]
    fn updates_unless_another_render_does() {
        let directory = TempDir::new();
        let path = directory.join("daily.json");
        assert_eq!(update(&path, NOW, || files(&directory).len()), Some(1));
        assert!(files(&directory).is_empty());

        leave(&directory, "daily.json.lock", NOW - 2000.0);
        assert_eq!(update(&path, NOW, || ()), None);
        assert_eq!(files(&directory), ["daily.json.lock"]);
        assert_eq!(update(&path, NOW + 1.0, || ()), Some(()));
        assert!(files(&directory).is_empty());

        // Where there can be no lock
        let missing = directory.join("missing/daily.json");
        assert_eq!(update(&missing, NOW, || ()), Some(()));
    }
}
