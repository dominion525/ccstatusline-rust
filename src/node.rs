//! What Node's `path`, `fs` and `crypto` modules return, where file names and
//! contents shared with the original depend on it.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

/// `path.resolve(base, path)`: absolute, with `.` and `..` folded without
/// looking at the file system.
pub fn resolve(base: &Path, path: impl AsRef<Path>) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in base.join(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

/// `stats.mtimeMs`, down to the last bit: the original compares it with the
/// number it stored.
pub fn mtime_ms(path: &Path) -> Option<f64> {
    modified_ms(&fs::metadata(path).ok()?)
}

pub fn modified_ms(metadata: &fs::Metadata) -> Option<f64> {
    let modified = metadata.modified().ok()?;
    let elapsed = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(elapsed.as_secs() as f64 * 1000.0 + f64::from(elapsed.subsec_nanos()) / 1e6)
}

/// `fs.readFileSync(path, 'utf8')`.
pub fn read_text(path: &Path) -> Option<String> {
    Some(String::from_utf8_lossy(&fs::read(path).ok()?).into_owned())
}

/// 16 random digits.
pub fn random_hex() -> String {
    // The standard library seeds its hash maps with random numbers
    format!("{:016x}", RandomState::new().build_hasher().finish())
}

/// A UUID of version 4.
pub fn random_uuid() -> String {
    let digits = random_hex() + &random_hex();
    let variant = ["8", "9", "a", "b"][usize::from(digits.as_bytes()[16] % 4)];
    format!(
        "{}-{}-4{}-{variant}{}-{}",
        &digits[..8],
        &digits[8..12],
        &digits[13..16],
        &digits[17..20],
        &digits[20..]
    )
}

/// The first digits of the text's SHA-256 in hexadecimal.
pub fn sha256_hex(text: &str, digits: usize) -> String {
    let digest = Sha256::digest(text);
    let mut hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    hex.truncate(digits);
    hex
}

/// Whether it is a Windows path with a drive, such as `C:\x`.
pub fn is_drive_path(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

/// Whether it is a Windows path to a share, such as `\\server\x`.
pub fn is_share(path: &str) -> bool {
    path.strip_prefix(r"\\")
        .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('\\'))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::Value;

    use super::*;
    use crate::test_support::{TempDir, set_mtime};

    #[test]
    fn resolves_paths_as_node_does() {
        for (path, expected) in [
            ("/a/b/", "/a/b"),
            ("/a//./b/../c", "/a/c"),
            ("/../a", "/a"),
            ("x/../y", "/base/y"),
            ("", "/base"),
        ] {
            assert_eq!(
                resolve(Path::new("/base"), path),
                Path::new(expected),
                "{path:?}"
            );
        }
    }

    // Times and the numbers Node printed for them. The default float parsing of
    // serde_json gets some of these wrong by one bit.
    #[test]
    fn reads_and_computes_times_as_node_does() {
        let root = TempDir::new();
        let path = root.join("file");
        fs::write(&path, "").unwrap();
        let samples = include_str!("../tests/fixtures/node_mtimes.txt");
        assert!(samples.lines().count() >= 200);
        for line in samples.lines() {
            let (nanoseconds, printed) = line.split_once(' ').unwrap();
            let expected: f64 = printed.parse().unwrap();
            set_mtime(&path, Duration::from_nanos(nanoseconds.parse().unwrap()));
            // Windows counts in steps of 100 ns
            if cfg!(unix) {
                assert_eq!(mtime_ms(&path), Some(expected), "{line}");
            }
            let parsed: Value = serde_json::from_str(printed).unwrap();
            assert_eq!(parsed.as_f64(), Some(expected), "{line}");
        }
    }

    #[test]
    fn makes_a_uuid() {
        let id = random_uuid();
        let lengths: Vec<_> = id.split('-').map(str::len).collect();
        assert_eq!(lengths, [8, 4, 4, 4, 12]);
        let bytes = id.as_bytes();
        assert!(bytes[14] == b'4' && b"89ab".contains(&bytes[19]), "{id}");
        assert_ne!(id, random_uuid());
    }
}
