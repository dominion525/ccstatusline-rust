//! Links in the terminal, and the URLs they lead to.

/// The text as a hyperlink. A URL with control characters or spaces could end
/// the sequence early and start one of its own, so it gets no link.
pub fn render(url: &str, text: &str) -> String {
    if url.chars().any(|c| c == ' ' || c.is_control()) {
        return text.to_owned();
    }
    format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
}

/// The URL that opens a file in an editor, by the editor's URL scheme.
pub fn editor_url(scheme: &str, path: &str) -> String {
    // Only in Windows paths does a backslash separate; elsewhere a name can have one
    let slashes = path.replace('\\', "/");
    let bytes = path.as_bytes();
    let is_drive =
        bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && slashes[1..].starts_with(":/");
    if is_drive {
        let (drive, rest) = slashes.split_at(2);
        return format!("{scheme}://file/{drive}{}", encode_path(rest));
    }
    let share = [r"\\", "//"]
        .iter()
        .any(|start| path.starts_with(start))
        .then(|| slashes[2..].split_at(slashes[2..].find('/').unwrap_or(slashes.len() - 2)));
    match share {
        Some((host, rest)) if !host.is_empty() => {
            let rest = if rest.is_empty() { "/" } else { rest };
            format!("{scheme}://file//{host}{}", encode_path(rest))
        }
        _ => format!("{scheme}://file{}", encode_path(path)),
    }
}

/// Encodes what has a meaning in URLs, except the slashes, as JavaScript's
/// encodeURIComponent does.
fn encode_path(path: &str) -> String {
    let mut result = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&byte) {
            result.push(byte.into());
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

/// Ported from src/utils/__tests__/hyperlink.test.ts. The tests for file URLs and
/// branches in URLs belong to widgets and options this port doesn't have yet.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_text_to_a_url() {
        for url in ["https://github.com/o/r", "https://example.com/café"] {
            let expected = format!("\x1b]8;;{url}\x1b\\repo\x1b]8;;\x1b\\");
            assert_eq!(render(url, "repo"), expected);
        }
    }

    #[test]
    fn prints_just_the_text_for_an_unsafe_url() {
        for url in [
            "https://x/\x1b]52;c;AAAA\x07",
            "https://x/a b",
            "https://x/\u{9c}",
            "a\nb",
        ] {
            assert_eq!(render(url, "repo"), "repo", "{url:?}");
        }
    }

    #[test]
    fn builds_editor_urls() {
        for (path, expected) in [
            ("/Users/example/my repo#1", "/Users/example/my%20repo%231"),
            ("/x/中文?%", "/x/%E4%B8%AD%E6%96%87%3F%25"),
            ("/x/a-_.!~*'()&+:@", "/x/a-_.!~*'()%26%2B%3A%40"),
            (r"/tmp/a\b\c", "/tmp/a%5Cb%5Cc"),
            ("/", "/"),
            ("C:/Work/my repo#1", "/C:/Work/my%20repo%231"),
            (r"C:\Work\my repo", "/C:/Work/my%20repo"),
            (r"\\server\share\my repo", "//server/share/my%20repo"),
            ("//server", "//server/"),
            ("中:/x", "%E4%B8%AD%3A/x"),
        ] {
            for scheme in ["vscode", "cursor", "zed"] {
                assert_eq!(
                    editor_url(scheme, path),
                    format!("{scheme}://file{expected}")
                );
            }
        }
    }
}
