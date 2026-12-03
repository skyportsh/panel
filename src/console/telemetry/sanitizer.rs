//! `TelemetryService::sanitizeErrorMessage`: strips anything sensitive from an error message
//! before it leaves the panel.
//!
//! The PHP patterns use lookarounds, which the `regex` crate doesn't support. Each one is
//! rewritten here as a pattern without the lookaround plus a check in code, which accepts or
//! rejects the match; a rejected match resumes the search one character after its start, as
//! PCRE does when a lookaround fails. `\s` is PCRE's ASCII whitespace class throughout.
//! `tests/fixtures/telemetry/sanitizer.json` holds the PHP service's output for a set of messages,
//! and the tests check this port against it.

use std::sync::LazyLock;

use regex::{Captures, Regex};

/// The longest message the sanitizer returns, in characters.
const MAX_MESSAGE_LENGTH: usize = 500;

/// PCRE's `\s` without the `u` flag.
const SPACE: &str = r"[\t\n\x0B\x0C\r ]";

/// Compiles a PHP pattern, with `\s` meaning PCRE's ASCII whitespace.
fn pattern(source: &str) -> Regex {
    Regex::new(&source.replace(r"\s", SPACE)).expect("the sanitizer's patterns compile")
}

macro_rules! patterns {
    ($($name:ident = $source:expr;)*) => {
        $(static $name: LazyLock<Regex> = LazyLock::new(|| pattern($source));)*
    };
}

patterns! {
    JSON_CONTEXT = r#"(?s)(?:^|\s+)\{"[a-zA-Z0-9_.-]+":.*$"#;
    EMPTY_CONTEXT = r"(?:^|\s+)(?:\[\]|\{\})\s*$";
    PRIVATE_KEY = r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?s:.)*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)";
    QUERY_EXCEPTION = r"(?is)\(Connection:\s*[^,)]+,\s*SQL:\s*.*$";
    SQL_SUFFIX = r"(?is)\(SQL:\s*.*$";
    RAW_SQL = r"(?is)\b(?:SELECT|INSERT\s+INTO|UPDATE|DELETE\s+FROM)\b[^;]*?(?:\bWHERE\b|\bVALUES\b|\bSET\b).*$";
    DUPLICATE_ENTRY = r"(?i)Duplicate entry '[^']*'";
    KEY_VALUES = r"(?i)Key \([^)]+\)=\([^)]+\)";
    AUTHORIZATION = r"(?i)\b(Authorization\s*:\s*(?:Bearer|Basic|Token|ApiKey))\s+[A-Za-z0-9._~+/-]+=*";
    BEARER = r"(?i)\b(Bearer)\s+[A-Za-z0-9._~+/-]+=*";
    SCHEME_TOKEN = r"(?i)\b(Basic|Token|ApiKey)\s+([A-Za-z0-9._~+/-]+)=*";
    SIGNED_SCHEME = r#"(?i)\b(AWS4-HMAC-SHA256|Digest)(\s+)((?:[^\r\n"'}\]]+|"(?:\\.|[^"\\])*(?:"|$))+)"#;
    COOKIE = r#"(?i)\b((?:Set-)?Cookie\s*[:=])\s*(?:"(?:\\.|[^"\\])*(?:"|$)|[^\r\n"'}\]]+(?:"(?:\\.|[^"\\])*(?:"|$)[^\r\n"'}\]]*)*)"#;
    JWT_RUN = r"\bey[A-Za-z0-9_.-]*";
    JWT = r"\Aey[A-Za-z0-9_-]{6,}(?:\.[A-Za-z0-9_-]{6,}){1,3}\.[A-Za-z0-9_-]*\z";
    BASE64_KEY = r"(?i)\bbase64:[A-Za-z0-9+/=]{16,}";
    PROVIDER_TOKEN = r"\b(?:sk_(?:live|test)_[A-Za-z0-9]+|rk_(?:live|test)_[A-Za-z0-9]+|whsec_[A-Za-z0-9]+|gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|sk-(?:proj|ant)-[A-Za-z0-9_-]{20,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|ptl[ac]_[A-Za-z0-9]{20,})\b";
    SENSITIVE_PAIR = r#"(?i)(?:"|')?\b([a-z0-9_.-]*(?:password|passwd|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|private[_-]?key|client[_-]?secret|cookie|set-cookie|session|authorization|app_key|telemetry_key|dsn)[a-z0-9_.-]*)\b(?:"|')?(\s*(?:=>|[:=]))(\s*)(?:"(?:\\.|[^"\\])*(?:"|$)|'(?:\\.|[^'\\])*(?:'|$)|[^\s,;&'"}\]]+)"#;
    PAIR_VALUE = r#"\A(?:"(?:\\.|[^"\\])*(?:"|$)|'(?:\\.|[^'\\])*(?:'|$)|[^\s,;&'"}\]]+)"#;
    REDACTED_AHEAD = r"\A\s*\[redacted\]";
    URL_USERINFO = r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/?#]+@";
    URL_QUERY = r#"(?i)\b([a-z][a-z0-9+.-]*://[^\s?#"']+)(?:\?[^\s#"']*(?:#[^\s"']*)?|#[^\s"']+)"#;
    EMAIL = r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}";
    IPV4 = r"\b(?:[0-9]{1,3}\.){3}[0-9]{1,3}(?::[0-9]{1,5})?\b";
    IPV6_RUN = r"[A-Za-z0-9:]+";
    IPV6 = r"(?i)\A(?:(?:[0-9a-f]{1,4}:){3,7}[0-9a-f]{1,4}|(?:[0-9a-f]{1,4}:){1,7}:|:(?::[0-9a-f]{1,4}){1,7}|(?:[0-9a-f]{1,4}:){1,6}(?::[0-9a-f]{1,4}){1,6}|::1)\z";
    WINDOWS_PATH = r#"\b[A-Za-z]:(?:\\\\|\\|/)[^\s'"(),;]+"#;
    FILE_PATH = r"(?i)/(?:[a-zA-Z0-9_.@-]+/)*[a-zA-Z0-9_.@-]+\.(?:php|js|ts|tsx|jsx|env|log|sqlite3?|db|key|pem|crt|p12|pfx|jks|pub|json|ya?ml|conf|ini|sh|sql|txt|bak)\b";
    SYSTEM_PATH = r#"/(?:var|home|etc|opt|srv|root|tmp|usr|private|Users|app|data|mnt|run|proc|www|code|Library)/[^\s'"(),;]+"#;
    HEX_TOKEN = r"\b[a-fA-F0-9]{32,}\b";
    CONTROL = r"[\x00-\x1F\x7F]+";
    SPACES = r"\s{2,}";
}

/// Strips potentially sensitive data from an error message. Running it again on its own output
/// changes nothing, except where PHP's doesn't either (a `key => [redacted]` pair).
pub fn sanitize_error_message(message: &str) -> String {
    let message = JSON_CONTEXT.replace_all(message, "");
    let message = EMPTY_CONTEXT.replace_all(&message, "");
    let message = PRIVATE_KEY.replace_all(&message, "[redacted]");

    let message = QUERY_EXCEPTION.replace_all(&message, "(SQL: [redacted])");
    let message = SQL_SUFFIX.replace_all(&message, "(SQL: [redacted])");
    let message = RAW_SQL.replace_all(&message, "[sql redacted]");
    let message = DUPLICATE_ENTRY.replace_all(&message, "Duplicate entry '[redacted]'");
    let message = KEY_VALUES.replace_all(&message, "Key ([redacted])=([redacted])");

    let message = AUTHORIZATION.replace_all(&message, "${1} [redacted]");
    let message = BEARER.replace_all(&message, "${1} [redacted]");
    let message = replace_checked(&SCHEME_TOKEN, &message, scheme_token);
    let message = replace_checked(&SIGNED_SCHEME, &message, signed_scheme);
    let message = replace_checked(&COOKIE, &message, |text, captures| {
        let rest = &text[captures.get(1)?.end()..];
        (!REDACTED_AHEAD.is_match(rest)).then(|| Replacement::whole(captures, format!("{} [redacted]", &captures[1])))
    });

    let message = replace_checked(&JWT_RUN, &message, |_, captures| {
        JWT.is_match(&captures[0])
            .then(|| Replacement::whole(captures, "[jwt]".to_owned()))
    });
    let message = BASE64_KEY.replace_all(&message, "[redacted]");
    let message = PROVIDER_TOKEN.replace_all(&message, "[redacted]");
    let message = replace_checked(&SENSITIVE_PAIR, &message, sensitive_pair);

    let message = replace_checked(&URL_USERINFO, &message, |text, captures| {
        let rest = &text[captures.get(1)?.end()..];
        (!rest.starts_with("[credentials]@"))
            .then(|| Replacement::whole(captures, format!("{}[credentials]@", &captures[1])))
    });
    let message = replace_checked(&URL_QUERY, &message, |text, captures| {
        let rest = &text[captures.get(1)?.end()..];
        (!rest.starts_with("?[redacted]")).then(|| Replacement::whole(captures, format!("{}?[redacted]", &captures[1])))
    });

    let message = EMAIL.replace_all(&message, "[email]");
    let message = IPV4.replace_all(&message, "[ip]");
    let message = ipv6(&message);

    let message = WINDOWS_PATH.replace_all(&message, "[path]");
    let message = replace_checked(&FILE_PATH, &message, path_after_boundary);
    let message = replace_checked(&SYSTEM_PATH, &message, path_after_boundary);

    let message = HEX_TOKEN.replace_all(&message, "[redacted]");

    let message = CONTROL.replace_all(&message, " ");
    let message = SPACES.replace_all(&message, " ");
    let message = message.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\x0B'));

    message.chars().take(MAX_MESSAGE_LENGTH).collect()
}

/// What replaces a match: the text from the match's start to `end`.
struct Replacement {
    end: usize,
    text: String,
}

impl Replacement {
    fn whole(captures: &Captures<'_>, text: String) -> Self {
        Self {
            end: captures.get(0).map_or(0, |found| found.end()),
            text,
        }
    }
}

/// Replaces the matches `check` accepts. A rejected match consumes nothing: the search resumes
/// one character after its start, which is how PCRE moves on when a lookaround fails.
fn replace_checked(
    regex: &Regex,
    text: &str,
    mut check: impl FnMut(&str, &Captures<'_>) -> Option<Replacement>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut at) = (0, 0);
    while at <= text.len() {
        let Some(captures) = regex.captures_at(text, at) else {
            break;
        };
        let start = captures.get(0).map_or(at, |found| found.start());
        match check(text, &captures) {
            Some(replacement) => {
                out.push_str(&text[copied..start]);
                out.push_str(&replacement.text);
                copied = replacement.end;
                at = if replacement.end > start {
                    replacement.end
                } else {
                    next_char(text, start)
                };
            }
            None => at = next_char(text, start),
        }
    }
    out.push_str(&text[copied..]);
    out
}

fn next_char(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(1, char::len_utf8)
}

/// `(?=[A-Za-z0-9._~+\/-]*[\d._~+\/-])[A-Za-z0-9._~+\/-]{4,}=*|[A-Za-z0-9._~+\/-]{16,}=*`: a
/// credential of 4+ characters with a digit or punctuation in it, or of 16+ characters.
fn scheme_token(_: &str, captures: &Captures<'_>) -> Option<Replacement> {
    let token = &captures[2];
    let punctuated = token.chars().any(|c| c.is_ascii_digit() || "._~+/-".contains(c));
    let long_enough = token.len() >= 16 || (token.len() >= 4 && punctuated);

    long_enough.then(|| Replacement::whole(captures, format!("{} [redacted]", &captures[1])))
}

/// `\b(AWS4-HMAC-SHA256|Digest)\s+(?!\[redacted\])...`. When the credential already reads
/// `[redacted]`, PCRE gives back whitespace until the lookahead passes, and the credential
/// then starts at that whitespace character (which mustn't be a line break).
fn signed_scheme(text: &str, captures: &Captures<'_>) -> Option<Replacement> {
    let scheme = &captures[1];
    let whole = captures.get(0)?;
    let whitespace = captures.get(2)?;
    // The capture stops before `]`, so look at the text itself.
    if !text[whitespace.end()..].starts_with("[redacted]") {
        return Some(Replacement::whole(captures, format!("{scheme} [redacted]")));
    }

    let spaces: Vec<(usize, char)> = whitespace.as_str().char_indices().skip(1).collect();
    let (index, _) = spaces.iter().rev().find(|(_, c)| !matches!(c, '\r' | '\n'))?;
    let restart = whitespace.start() + index;
    // The credential runs from that whitespace character to the next line break, or through
    // the original credential when no line break follows.
    let end = match text_line_break(&whole.as_str()[restart - whole.start()..whitespace.end() - whole.start()]) {
        Some(offset) => restart + offset,
        None => whole.end(),
    };

    Some(Replacement {
        end,
        text: format!("{scheme} [redacted]"),
    })
}

fn text_line_break(text: &str) -> Option<usize> {
    text.find(['\r', '\n'])
}

/// The `key=value` pairs, with PHP's `(?!\s*\[redacted\])` after the separator. When `=>`
/// fails the lookahead, PCRE retries with `=` alone, and the value then starts at the `>`.
fn sensitive_pair(text: &str, captures: &Captures<'_>) -> Option<Replacement> {
    let key = &captures[1];
    let separator = captures.get(2)?;
    let after = &text[separator.end()..];
    if !REDACTED_AHEAD.is_match(after) {
        return Some(Replacement::whole(
            captures,
            format!("{key}{}{}[redacted]", separator.as_str(), &captures[3]),
        ));
    }

    let shorter = separator.as_str().strip_suffix("=>")?;
    let value_start = separator.end() - 1;
    let value = PAIR_VALUE.find(&text[value_start..])?;

    Some(Replacement {
        end: value_start + value.end(),
        text: format!("{key}{shorter}=[redacted]"),
    })
}

/// `(?<![a-zA-Z0-9:])/...`: a path that doesn't continue a word or a URL.
fn path_after_boundary(text: &str, captures: &Captures<'_>) -> Option<Replacement> {
    let start = captures.get(0)?.start();
    let before = text[..start].chars().next_back();
    if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == ':') {
        return None;
    }

    Some(Replacement::whole(captures, "[path]".to_owned()))
}

/// PHP's IPv6 pattern sits between `(?<![A-Za-z0-9:])` and `(?![A-Za-z0-9:])`, and all but one
/// of its alternatives use only those characters, so a match is a whole run of them. The
/// exception, `::ffff:[ip]`, is an IPv4-mapped address the IPv4 pass already redacted.
fn ipv6(text: &str) -> String {
    const MAPPED: &str = "::ffff:[ip]";

    let mut out = String::with_capacity(text.len());
    let (mut copied, mut at) = (0, 0);
    while let Some(run) = IPV6_RUN.find_at(text, at) {
        let start = run.start();
        let end = if IPV6.is_match(run.as_str()) {
            run.end()
        } else if text
            .get(start..start + MAPPED.len())
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(MAPPED))
            && !text[start + MAPPED.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == ':')
        {
            start + MAPPED.len()
        } else {
            at = run.end();
            continue;
        };
        out.push_str(&text[copied..start]);
        out.push_str("[ip]");
        (copied, at) = (end, end);
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::sanitize_error_message;

    #[test]
    fn matches_the_php_service_on_every_recorded_message() {
        let fixture = include_str!("../../../tests/fixtures/telemetry/sanitizer.json");
        let cases: Vec<(String, String, String)> = serde_json::from_str(fixture).unwrap();
        assert!(cases.len() > 50);

        for (input, once, twice) in cases {
            assert_eq!(sanitize_error_message(&input), once, "first pass of {input:?}");
            assert_eq!(sanitize_error_message(&once), twice, "second pass of {input:?}");
        }
    }
}
