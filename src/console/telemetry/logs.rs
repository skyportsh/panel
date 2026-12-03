//! `TelemetryReport::collectRecentErrors`: the errors at the end of the newest log file, grouped
//! by level and sanitised message.
//!
//! PHP reads Monolog's `storage/logs/laravel.log`. The Rust panel writes log files only with the
//! `daily` channel (`storage/logs/laravel.YYYY-MM-DD.log`), as text or JSON lines. The newest of
//! these files is read, whichever wrote it, and entries in all three formats count.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::sanitizer::sanitize_error_message;
use super::service::ErrorEntry;

/// How much of the end of the log file is read.
const TAIL_BYTES: u64 = 100 * 1024;

/// Monolog's entry header, `[2026-11-27 12:00:00] production.ERROR: `.
static MONOLOG_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\[[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}:[0-9]{2}[^\]]*\][\t\n\x0B\x0C\r ]*[A-Za-z0-9_.-]+\.(ERROR|CRITICAL|EMERGENCY):[\t\n\x0B\x0C\r ]*",
    )
    .expect("the pattern compiles")
});

/// A `text` line of the Rust panel's log: `2026-11-27T12:00:00.123456Z ERROR spans: target: message`.
static TEXT_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\S*\s+ERROR\s+(.+)$")
        .expect("the pattern compiles")
});

/// A span or target prefix of a text line: `request{id=… path=/x}: ` or `app::module: `.
static TARGET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z0-9_]+)*: ").expect("the pattern compiles"));

/// The errors in the newest `laravel*.log` file in `directory`, or none when there is no file.
pub fn collect_recent_errors(directory: &Path) -> Vec<ErrorEntry> {
    let Some(path) = newest_log(directory) else {
        return Vec::new();
    };
    let Some(content) = tail(&path) else {
        return Vec::new();
    };

    group(extract_errors(&content))
}

/// The error entries in a log excerpt, as (level, first line of the message).
pub fn extract_errors(content: &str) -> Vec<(String, String)> {
    let mut entries = monolog_errors(content);
    for line in content.lines() {
        if let Some(entry) = text_error(line).or_else(|| json_error(line)) {
            entries.push(entry);
        }
    }
    entries
}

/// Sanitises each message, drops the ones that sanitise to nothing, and counts the rest by level
/// and message, in order of first appearance.
pub fn group(entries: Vec<(String, String)>) -> Vec<ErrorEntry> {
    let mut grouped: Vec<ErrorEntry> = Vec::new();
    for (kind, message) in entries {
        let message = sanitize_error_message(message.trim());
        if message.is_empty() {
            continue;
        }
        match grouped
            .iter_mut()
            .find(|entry| entry.kind == kind && entry.message == message)
        {
            Some(entry) => entry.count += 1,
            None => grouped.push(ErrorEntry::new(kind, message, 1)),
        }
    }
    grouped
}

fn newest_log(directory: &Path) -> Option<PathBuf> {
    std::fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("laravel") && name.ends_with(".log")
        })
        .filter_map(|entry| {
            let metadata = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((metadata.modified().ok()?, entry.path()))
        })
        .max()
        .map(|(_, path)| path)
}

/// The last [`TAIL_BYTES`] of the file, or `None` when it's empty or unreadable.
fn tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size == 0 {
        return None;
    }
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;

    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// PHP's `/\[date...\]\s*[\w.-]+\.(ERROR|CRITICAL|EMERGENCY):\s*(.+?)(?=\n\[|\z)/s`: an entry runs
/// until a line that starts with `[`, and only its first line is kept.
fn monolog_errors(content: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let mut at = 0;
    while let Some(header) = MONOLOG_HEADER.captures_at(content, at) {
        let whole = header.get(0).expect("a match has a whole group");
        let mut body_start = whole.end();
        if body_start == content.len() {
            // `.+?` needs a character: PCRE gives one back from the whitespace, if there is any.
            if whole.as_str().ends_with(char::is_whitespace) {
                body_start -= 1;
            } else {
                break;
            }
        }
        let first = next_boundary(content, body_start);
        let body_end = content[first..]
            .find("\n[")
            .map_or(content.len(), |offset| first + offset);
        let body = &content[body_start..body_end];
        let first_line = body.split('\n').next().unwrap_or_default().trim();
        entries.push((header[1].to_ascii_lowercase(), first_line.to_owned()));
        at = body_end;
    }
    entries
}

fn next_boundary(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(0, char::len_utf8)
}

/// An `ERROR` line in the `text` format, without its spans and target, which carry request IDs
/// and would keep identical errors apart.
fn text_error(line: &str) -> Option<(String, String)> {
    let captures = TEXT_LINE.captures(line)?;
    let mut rest = captures.get(1)?.as_str();
    while let Some(after) = strip_span(rest) {
        rest = after;
    }
    if let Some(target) = TARGET.find(rest) {
        rest = &rest[target.end()..];
    }

    Some(("error".to_owned(), rest.trim().to_owned()))
}

/// Strips one leading `name{fields}:` span, skipping braces inside quoted field values.
fn strip_span(text: &str) -> Option<&str> {
    let open = text.find('{')?;
    let name = &text[..open];
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
    for (index, c) in text[open..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    // Nested spans are joined by `:`, the last one is followed by `: `.
                    let rest = text[open + index + 1..].strip_prefix(':')?;
                    return Some(rest.strip_prefix(' ').unwrap_or(rest));
                }
            }
            _ => {}
        }
    }
    None
}

/// An `error` entry in the `json` format.
fn json_error(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if !line.starts_with('{') {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    if entry.get("level")?.as_str()? != "error" {
        return None;
    }
    let message = entry.get("message")?.as_str()?;

    Some((
        "error".to_owned(),
        message.lines().next().unwrap_or_default().to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monolog_entries_keep_their_first_line_until_the_next_entry() {
        let content = "[2026-11-27 12:00:00] production.ERROR: First failure {\"id\":1}\n#0 /var/www/app.php(12): [2026-11-27 12:00:00] production.ERROR: swallowed\n[2026-11-27 12:01:00] production.INFO: fine\n[2026-11-27 12:02:00] production.CRITICAL:   Second\n";

        assert_eq!(
            extract_errors(content),
            [
                ("error".to_owned(), "First failure {\"id\":1}".to_owned()),
                ("critical".to_owned(), "Second".to_owned()),
            ]
        );
    }

    #[test]
    fn text_lines_drop_their_spans_and_target() {
        let line = r#"2026-11-27T12:00:00.123456Z ERROR request{id=4bf92f method=GET path="/a{b}"}:command{name="x"}: laravel::errors: the disk is full type="std::io::Error" location=src/x.rs:1:2"#;

        assert_eq!(
            text_error(line),
            Some((
                "error".to_owned(),
                r#"the disk is full type="std::io::Error" location=src/x.rs:1:2"#.to_owned()
            ))
        );
        assert_eq!(text_error("2026-11-27T12:00:00Z  INFO app: fine"), None);
    }

    #[test]
    fn json_lines_count_at_the_error_level() {
        assert_eq!(
            json_error(r#"{"time":"2026-11-25T15:02:58Z","level":"error","message":"boom\nmore","target":"app"}"#),
            Some(("error".to_owned(), "boom".to_owned()))
        );
        assert_eq!(json_error(r#"{"level":"warning","message":"careful"}"#), None);
        assert_eq!(json_error("not json"), None);
    }

    #[test]
    fn errors_are_grouped_by_level_and_sanitised_message() {
        let grouped = group(vec![
            ("error".into(), "Failed for alice@example.com".into()),
            ("error".into(), "Failed for bob@example.com".into()),
            ("critical".into(), "Failed for bob@example.com".into()),
            ("error".into(), "{\"only\":\"context\"}".into()),
        ]);

        assert_eq!(
            grouped,
            [
                ErrorEntry::new("error", "Failed for [email]", 2),
                ErrorEntry::new("critical", "Failed for [email]", 1),
            ]
        );
    }
}
