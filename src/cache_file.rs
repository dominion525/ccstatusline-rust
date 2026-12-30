//! Writing files that several renders, of this port and the original, share.

use std::fs::{self, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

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
/// costs what was new. Also makes its directory, and removes the temporary files of
/// renders that ended before they could.
pub fn replace(path: &Path, content: &str, now_ms: f64) {
    create_directory_of(path);
    replace_by(path, now_ms, |temporary| fs::write(temporary, content));
}

/// The same for a file, and a directory, that only the user can read.
pub fn replace_private(path: &Path, content: &str, now_ms: f64) {
    if let Some(directory) = path.parent() {
        let _ = create_private_directory(directory);
    }
    replace_by(path, now_ms, |temporary| create_private(temporary, content));
}

fn replace_by(path: &Path, now_ms: f64, write: impl FnOnce(&Path) -> io::Result<()>) {
    let temporary = with_suffix(path, &format!(".{}.tmp", std::process::id()));
    let _ = replace_through(&temporary, path, write);
    remove_orphans(path, now_ms);
}

/// Replaces the file by one written under a temporary name, which doesn't stay
/// when that fails.
pub fn replace_through(
    temporary: &Path,
    path: &Path,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let written = write(temporary).and_then(|()| fs::rename(temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(temporary);
    }
    written
}

/// Failing to shows when the file can't be written.
fn create_directory_of(path: &Path) {
    if let Some(directory) = path.parent() {
        let _ = fs::create_dir_all(directory);
    }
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
    update_where(path, now_ms, |age_ms| age_ms > STALE_LOCK_MS, update)
}

/// The same, where `is_stale` tells by its age whether a lock was left behind.
pub fn update_where<T>(
    path: &Path,
    now_ms: f64,
    is_stale: impl Fn(f64) -> bool,
    update: impl FnOnce() -> T,
) -> Option<T> {
    create_directory_of(path);
    let lock = with_suffix(path, ".lock");
    // Tells the lock from that of a render that took this one for stale
    let owner = node::random_hex();
    let create = || create_lock(&lock)?.write_all(owner.as_bytes());
    let has_lock = match create() {
        Ok(()) => true,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let _guard = guard_stale(&lock, |ms| is_stale(now_ms - ms))?;
            fs::remove_file(&lock).and_then(|()| create()).ok()?;
            true
        }
        Err(_) => false,
    };
    let result = update();
    if has_lock && node::read_text(&lock).as_ref() == Some(&owner) {
        let _ = fs::remove_file(lock);
    }
    Some(result)
}

/// Windows denies access for a moment to a file that another render removes.
fn create_lock(lock: &Path) -> io::Result<fs::File> {
    let mut attempts = if cfg!(windows) { 10 } else { 1 };
    loop {
        attempts -= 1;
        match fs::File::create_new(lock) {
            Err(error) if attempts > 0 && error.kind() == ErrorKind::PermissionDenied => {
                thread::sleep(Duration::from_millis(1));
            }
            result => return result,
        }
    }
}

/// Lets only one render replace a lock that was left behind. While it has the
/// file locked, the others can't, and later they find the lock that replaced it.
fn guard_stale(lock: &Path, is_stale_since: impl Fn(f64) -> bool) -> Option<fs::File> {
    let file = fs::File::open(lock).ok()?;
    // Not to lock the one that replaced it: on Windows, its owner couldn't read it
    let modified_ms = node::modified_ms(&file.metadata().ok()?)?;
    if !is_stale_since(modified_ms) {
        return None;
    }
    // Some file systems have no such locks
    if matches!(file.try_lock(), Err(TryLockError::WouldBlock)) {
        return None;
    }
    let is_still_stale = node::mtime_ms(lock).is_some_and(is_stale_since);
    is_still_stale.then_some(file)
}

/// Creates a lock that the program started next removes. Whether there was none, or
/// only one so old that it was left behind.
pub fn take_lock(lock: &Path, now_ms: f64, stale_ms: f64) -> bool {
    let directory = lock.parent().map_or(Ok(()), fs::create_dir_all);
    let create = || fs::File::create_new(lock);
    match directory.and_then(|()| create()) {
        Ok(_) => true,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            node::mtime_ms(lock).is_some_and(|ms| now_ms - ms > stale_ms)
                && fs::remove_file(lock).and_then(|()| create()).is_ok()
        }
        Err(_) => false,
    }
}

/// Creates a directory that only the user can use, and those above it, unless it
/// exists.
fn create_private_directory(path: &Path) -> io::Result<()> {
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

        // One that took this lock for stale has its own now
        let lock = directory.join("daily.json.lock");
        update(&path, NOW, || fs::write(&lock, "other").unwrap());
        assert_eq!(files(&directory), ["daily.json.lock"]);
        fs::remove_file(lock).unwrap();
        let missing = directory.join("missing/daily.json");
        update(&missing, NOW, || fs::write(&missing, "").unwrap());
        // Where there can be no lock
        assert_eq!(update(&missing.join("x"), NOW, || ()), Some(()));
    }

    #[test]
    fn lets_one_render_replace_a_stale_lock() {
        use std::sync::Barrier;
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::time::{SystemTime, UNIX_EPOCH};

        let directory = TempDir::new();
        let path = directory.join("daily.json");
        for _ in 0..200 {
            leave(&directory, "daily.json.lock", 0.0);
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            let now_ms = now.as_millis() as f64;
            let (running, most) = (AtomicU32::new(0), AtomicU32::new(0));
            let start = Barrier::new(4);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        start.wait();
                        update(&path, now_ms, || {
                            let count = running.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(count, Ordering::SeqCst);
                            std::thread::sleep(Duration::from_micros(200));
                            running.fetch_sub(1, Ordering::SeqCst);
                        });
                    });
                }
            });
            assert_eq!(most.load(Ordering::SeqCst), 1);
            assert!(files(&directory).is_empty());
        }
    }
}
