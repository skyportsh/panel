//! `environment:setup` (PHP's `EnvironmentSetup` command): writes the production settings into
//! `.env`, creating it from `.env.example` when it doesn't exist.
//!
//! eae7d8b hardened the PHP command against `.env` injection, and this port keeps every part of
//! it: a value with a line break or NUL byte is refused before anything is written, values that
//! aren't plain are double-quoted with `\`, `"` and `$` escaped, existing keys (commented out or
//! not) are replaced on their own line only, and the file ends up readable by its owner alone.

use std::path::Path;

use laravel::console::{Console, clap, command};
use regex::{NoExpand, Regex};

/// `environment:setup`'s options, with PHP's defaults.
#[derive(Debug, Clone, clap::Args)]
pub struct EnvironmentOptions {
    /// The application URL
    #[arg(long)]
    url: Option<String>,
    /// The database driver (sqlite or mysql)
    #[arg(long, default_value = "sqlite")]
    db_connection: String,
    /// The database host
    #[arg(long, default_value = "127.0.0.1")]
    db_host: String,
    /// The database port
    #[arg(long, default_value = "3306")]
    db_port: String,
    /// The database name
    #[arg(long)]
    db_database: Option<String>,
    /// The database username
    #[arg(long)]
    db_username: Option<String>,
    /// The database password
    #[arg(long)]
    db_password: Option<String>,
    /// The cache driver
    #[arg(long, default_value = "database")]
    cache: String,
    /// The queue driver
    #[arg(long, default_value = "database")]
    queue: String,
    /// The session driver
    #[arg(long, default_value = "database")]
    session: String,
}

/// Configure the environment file for production
#[command("environment:setup")]
pub async fn environment_setup(
    #[command(flatten)] options: EnvironmentOptions,
    console: &mut Console,
) -> laravel::Result<u8> {
    let EnvironmentOptions {
        url,
        db_connection,
        db_host,
        db_port,
        db_database,
        db_username,
        db_password,
        cache,
        queue,
        session,
    } = options;
    let checked: [(&str, Option<&str>); 10] = [
        ("url", url.as_deref()),
        ("db-connection", Some(&db_connection)),
        ("db-host", Some(&db_host)),
        ("db-port", Some(&db_port)),
        ("db-database", db_database.as_deref()),
        ("db-username", db_username.as_deref()),
        ("db-password", db_password.as_deref()),
        ("cache", Some(&cache)),
        ("queue", Some(&queue)),
        ("session", Some(&session)),
    ];
    for (option, value) in checked {
        if let Some(value) = value
            && let Err(message) = assert_safe_env_value(&format!("--{option}"), value)
        {
            console.error(message);
            return Ok(1);
        }
    }

    let mut replacements = vec![
        ("APP_ENV", "production".to_owned()),
        ("APP_DEBUG", "false".to_owned()),
        ("APP_URL", url.unwrap_or_else(|| "http://localhost".to_owned())),
        ("DB_CONNECTION", db_connection.clone()),
        ("CACHE_STORE", cache),
        ("QUEUE_CONNECTION", queue),
        ("SESSION_DRIVER", session),
    ];
    if db_connection == "mysql" {
        replacements.extend([
            ("DB_HOST", db_host),
            ("DB_PORT", db_port),
            ("DB_DATABASE", db_database.unwrap_or_else(|| "skyport".to_owned())),
            ("DB_USERNAME", db_username.unwrap_or_else(|| "skyport".to_owned())),
            ("DB_PASSWORD", db_password.unwrap_or_default()),
        ]);
    }
    let mut formatted = Vec::with_capacity(replacements.len());
    for (key, value) in replacements {
        match format_env_value(key, &value) {
            Ok(value) => formatted.push((key, value)),
            Err(message) => {
                console.error(message);
                return Ok(1);
            }
        }
    }

    let base_path = laravel::config().app.base_path.clone();
    match write_env_file(&base_path, &formatted, console) {
        Ok(()) => {
            console.info("Environment configured for production.");
            Ok(0)
        }
        Err(message) => {
            console.error(message);
            Ok(1)
        }
    }
}

/// Refuses line breaks and NUL bytes, which would let a value start a line of its own.
pub fn assert_safe_env_value(label: &str, value: &str) -> Result<(), String> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(format!("Invalid control character in environment value for {label}."));
    }

    Ok(())
}

/// The value as it's written after `KEY=`: plain values as they are, anything else
/// double-quoted with `\`, `"` and `$` escaped, so it can't end the quotes or expand a variable.
pub fn format_env_value(key: &str, value: &str) -> Result<String, String> {
    static PLAIN: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_.:/@-]+\z").expect("the pattern compiles"));

    assert_safe_env_value(key, value)?;
    if value.is_empty() {
        return Ok(String::new());
    }
    if PLAIN.is_match(value) {
        return Ok(value.to_owned());
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$");

    Ok(format!("\"{escaped}\""))
}

/// Replaces each key's first line, commented out or not, or appends the key, then leaves the
/// file readable by its owner only.
fn write_env_file(base_path: &Path, values: &[(&str, String)], console: &mut Console) -> Result<(), String> {
    let path = base_path.join(".env");
    if !path.exists() {
        std::fs::copy(base_path.join(".env.example"), &path)
            .map_err(|_| format!("Unable to create environment file at {}.", path.display()))?;
        console.info("Created .env from .env.example.");
    }
    let mut contents = std::fs::read_to_string(&path)
        .map_err(|_| format!("Unable to read environment file at {}.", path.display()))?;

    for (key, value) in values {
        contents = set_env_line(&contents, key, value);
    }

    restrict_permissions(&path);
    std::fs::write(&path, contents).map_err(|_| format!("Unable to write environment file at {}.", path.display()))?;
    restrict_permissions(&path);

    Ok(())
}

/// The contents with `KEY=value` in place of the key's first line, or appended at the end.
pub fn set_env_line(contents: &str, key: &str, value: &str) -> String {
    let line = format!("{key}={value}");
    let pattern = Regex::new(&format!(r"(?m)^#?[ \t]*{}=[^\r\n]*", regex::escape(key))).expect("the pattern compiles");
    if pattern.is_match(contents) {
        return pattern.replacen(contents, 1, NoExpand(&line)).into_owned();
    }
    let trimmed = contents.trim_end_matches([' ', '\t', '\n', '\r', '\0', '\x0B']);

    format!("{trimmed}\n{line}\n")
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    // Like PHP's `@chmod`, a failure here doesn't fail the command.
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_values_stay_bare_and_others_are_quoted_and_escaped() {
        assert_eq!(
            format_env_value("APP_URL", "https://panel.example.com").unwrap(),
            "https://panel.example.com"
        );
        assert_eq!(format_env_value("DB_PASSWORD", "").unwrap(), "");
        assert_eq!(format_env_value("DB_USERNAME", "sky$user").unwrap(), r#""sky\$user""#);
        assert_eq!(
            format_env_value("DB_PASSWORD", r#"a\b "c" #d"#).unwrap(),
            r#""a\\b \"c\" #d""#
        );
        for value in ["a\nB=c", "a\rB=c", "a\0B=c"] {
            assert_eq!(
                format_env_value("DB_PASSWORD", value).unwrap_err(),
                "Invalid control character in environment value for DB_PASSWORD."
            );
        }
    }

    #[test]
    fn keys_replace_their_first_line_commented_or_not_and_are_appended_otherwise() {
        let contents = "APP_ENV=local\n# DB_HOST=127.0.0.1\nDB_HOST=other\nAPP_KEY=base64:x\n";

        assert_eq!(
            set_env_line(contents, "DB_HOST", "10.0.0.5"),
            "APP_ENV=local\nDB_HOST=10.0.0.5\nDB_HOST=other\nAPP_KEY=base64:x\n"
        );
        assert_eq!(
            set_env_line(contents, "APP_ENV", r#""$1 \0""#),
            "APP_ENV=\"$1 \\0\"\n# DB_HOST=127.0.0.1\nDB_HOST=other\nAPP_KEY=base64:x\n"
        );
        assert_eq!(
            set_env_line("APP_KEY=x\n\n\n", "DB_PASSWORD", "y"),
            "APP_KEY=x\nDB_PASSWORD=y\n"
        );
        assert_eq!(
            set_env_line("XAPP_ENV=1", "APP_ENV", "production"),
            "XAPP_ENV=1\nAPP_ENV=production\n"
        );
    }
}
