//! Reads files that a repository may have brought.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

pub const MAX_BYTES: u64 = 10 * 1024 * 1024;

/// A link in the repository can lead anywhere, so this doesn't wait for a pipe
/// or read without end.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut content = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut content)?;
    if content.len() as u64 > MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(content)
}
