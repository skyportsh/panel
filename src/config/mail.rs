//! Mailers, read from the same `MAIL_*` variables as the PHP panel's `config/mail.php`, so an
//! existing `.env` works unchanged.
//!
//! The framework ships `resend`, `ses`, `log` and `failover`. This section adds PHP's `smtp`
//! (the PHP panel's usual mailer) and `sendmail` as custom transports (`crate::drivers::mail`),
//! `array` (PHP keeps the mail in memory and sends nothing, so it is the `log` mailer here),
//! `ses-v2` (the `ses` mailer), and PHP's `failover` mailer, which tries `smtp`, then `log`.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `MAIL_MAILER` | One of [`SUPPORTED_MAILERS`]; anything else stops the panel at startup |
//! | `MAIL_URL` | `smtp://user:pass@host:port` or `smtps://..`; wins over the variables below. Symfony's `auto_tls`, `require_tls`, `verify_peer` and `local_domain` query options work |
//! | `MAIL_SCHEME` | `smtps` for TLS from the first byte, `smtp` (or unset) for STARTTLS when the server offers it |
//! | `MAIL_ENCRYPTION` | Laravel 10's variable, read when `MAIL_SCHEME` isn't set: `ssl`/`smtps` is `smtps`, `tls`/`starttls` is `smtp` |
//! | `MAIL_HOST`, `MAIL_PORT` | `127.0.0.1`, `2525`. Port 465 always uses TLS from the first byte, as in PHP |
//! | `MAIL_USERNAME`, `MAIL_PASSWORD` | The panel authenticates only when a username is set |
//! | `MAIL_EHLO_DOMAIN` | The name sent with `EHLO`; the host of `APP_URL` by default |
//! | `MAIL_SENDMAIL_PATH` | `/usr/sbin/sendmail -bs -i`; only the program is used (see [`SendmailSettings`]) |
//! | `MAIL_FROM_ADDRESS`, `MAIL_FROM_NAME` | The sender, read by the framework |

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use laravel::config::DriverSettings;
use laravel::config::mail::{Mail, MailerConfig, Ses};
use laravel::config::{self, Env};

/// The `MAIL_MAILER` values the panel accepts.
pub const SUPPORTED_MAILERS: &str = "smtp, sendmail, log, array, ses, ses-v2, resend, failover";

/// How long the SMTP transport waits to connect and for each reply. PHP's mailer uses PHP's
/// `default_socket_timeout` (60 seconds); a password reset request shouldn't wait that long.
pub const SMTP_TIMEOUT: Duration = Duration::from_secs(30);

#[config::section]
fn mail(env: &Env) -> Mail {
    let mut mail = Mail::from_env(env);
    if let Some(mailer) = env.get::<MailerName>("MAIL_MAILER") {
        mail.default = mailer.0;
    }

    mail.add_mailer(
        "smtp",
        MailerConfig::custom(crate::drivers::mail::SMTP).settings(SmtpSettings::from_env(env)),
    )
    .add_mailer(
        "sendmail",
        MailerConfig::custom(crate::drivers::mail::SENDMAIL).settings(SendmailSettings::from_env(env)),
    )
    .add_mailer("array", MailerConfig::Log)
    .add_mailer("ses-v2", Ses::from_env(env))
    .add_mailer("failover", MailerConfig::failover(["smtp", "log"]));

    mail
}

/// What the admin settings page shows of the mail setup. Never the password, only whether one is
/// set.
pub fn summary(mail: &Mail) -> serde_json::Value {
    let smtp = match mail.mailers.get("smtp") {
        Some(MailerConfig::Custom(mailer)) => {
            DriverSettings::downcast::<SmtpSettings>(mailer.settings.as_ref(), "smtp").ok()
        }
        _ => None,
    };
    let uses_smtp = matches!(mail.default.as_str(), "smtp" | "failover");

    serde_json::json!({
        "mailer": mail.default,
        "delivers": !matches!(mail.default.as_str(), "log" | "array"),
        "from_address": mail.from.email(),
        "from_name": mail.from.name(),
        "smtp": smtp.filter(|_| uses_smtp).map(|smtp| serde_json::json!({
            "host": smtp.host,
            "port": smtp.port,
            "security": match smtp.security {
                SmtpSecurity::Implicit => "TLS",
                SmtpSecurity::StartTlsWhenOffered => "STARTTLS when offered",
                SmtpSecurity::StartTlsRequired => "STARTTLS required",
                SmtpSecurity::Plain => "None",
            },
            "username": smtp.username,
            "password_set": smtp.password.as_deref().is_some_and(|password| !password.is_empty()),
            "verify_peer": smtp.verify_peer,
        })),
    })
}

/// A supported `MAIL_MAILER` value, lowercased.
struct MailerName(String);

impl FromStr for MailerName {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let name = value.trim().to_ascii_lowercase();
        if SUPPORTED_MAILERS.split(", ").any(|supported| supported == name) {
            Ok(Self(name))
        } else {
            Err(format!("`{value}` isn't one of: {SUPPORTED_MAILERS}"))
        }
    }
}

/// When the SMTP connection is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpSecurity {
    /// TLS from the first byte: `smtps`, or port 465.
    Implicit,
    /// STARTTLS when the server offers it, otherwise unencrypted: PHP's default for `smtp`.
    StartTlsWhenOffered,
    /// STARTTLS, or the mail isn't sent: `MAIL_URL=smtp://..?require_tls=true`.
    StartTlsRequired,
    /// Never encrypted: `MAIL_URL=smtp://..?auto_tls=false`.
    Plain,
}

/// The `smtp` mailer's settings.
#[derive(Clone, PartialEq, Eq)]
pub struct SmtpSettings {
    pub host: String,
    pub port: u16,
    pub security: SmtpSecurity,
    /// The login, or `None` to send without authenticating.
    pub username: Option<String>,
    pub password: Option<String>,
    /// Whether the server's certificate must be valid for `host`.
    pub verify_peer: bool,
    /// The name sent with `EHLO`, or `None` for the machine's hostname.
    pub local_domain: Option<String>,
    pub timeout: Duration,
}

impl fmt::Debug for SmtpSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpSettings")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("verify_peer", &self.verify_peer)
            .field("local_domain", &self.local_domain)
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// `MAIL_SCHEME`, or the scheme of `MAIL_URL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scheme {
    Smtp,
    Smtps,
}

impl FromStr for Scheme {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "smtp" => Ok(Self::Smtp),
            "smtps" => Ok(Self::Smtps),
            _ => Err(format!("`{value}` isn't one of: smtp, smtps")),
        }
    }
}

/// Laravel 10's `MAIL_ENCRYPTION`, as the scheme it stands for.
struct Encryption(Option<Scheme>);

impl FromStr for Encryption {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ssl" | "smtps" => Ok(Self(Some(Scheme::Smtps))),
            "tls" | "starttls" | "smtp" => Ok(Self(Some(Scheme::Smtp))),
            "none" | "false" => Ok(Self(None)),
            _ => Err(format!("`{value}` isn't one of: ssl, tls, none")),
        }
    }
}

/// A parsed `MAIL_URL`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct MailUrl {
    scheme: Option<Scheme>,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
    auto_tls: Option<bool>,
    require_tls: Option<bool>,
    verify_peer: Option<bool>,
    local_domain: Option<String>,
}

impl FromStr for MailUrl {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let url = url::Url::parse(value.trim()).map_err(|error| format!("it isn't a URL ({error})"))?;
        let scheme = url.scheme().parse::<Scheme>()?;
        let decode = |part: &str| {
            percent_encoding::percent_decode_str(part)
                .decode_utf8_lossy()
                .into_owned()
        };
        let flag = |value: &str| match value.to_ascii_lowercase().as_str() {
            "1" | "true" | "on" | "yes" => Ok(true),
            "0" | "false" | "off" | "no" | "" => Ok(false),
            _ => Err(format!("`{value}` isn't a boolean")),
        };
        let mut parsed = Self {
            scheme: Some(scheme),
            host: url.host_str().filter(|host| !host.is_empty()).map(decode),
            port: url.port(),
            username: Some(decode(url.username())).filter(|user| !user.is_empty()),
            password: url.password().map(decode),
            ..Self::default()
        };
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "auto_tls" => parsed.auto_tls = Some(flag(&value)?),
                "require_tls" => parsed.require_tls = Some(flag(&value)?),
                "verify_peer" => parsed.verify_peer = Some(flag(&value)?),
                "local_domain" => parsed.local_domain = Some(value.into_owned()).filter(|domain| !domain.is_empty()),
                _ => {}
            }
        }

        Ok(parsed)
    }
}

impl SmtpSettings {
    /// Reads the settings as PHP's `MailManager::createSmtpTransport` and Symfony's
    /// `EsmtpTransportFactory` do.
    pub fn from_env(env: &Env) -> Self {
        let url = env.get::<MailUrl>("MAIL_URL").unwrap_or_default();
        let scheme = url.scheme.or_else(|| env.get::<Scheme>("MAIL_SCHEME")).or_else(|| {
            env.get::<Encryption>("MAIL_ENCRYPTION")
                .and_then(|encryption| encryption.0)
        });
        let port = url
            .port
            .or_else(|| env.get::<u16>("MAIL_PORT"))
            .unwrap_or(match scheme {
                Some(Scheme::Smtps) => 465,
                _ => 2525,
            });
        let security = if scheme == Some(Scheme::Smtps) || port == 465 {
            SmtpSecurity::Implicit
        } else if url.auto_tls == Some(false) {
            SmtpSecurity::Plain
        } else if url.require_tls == Some(true) {
            SmtpSecurity::StartTlsRequired
        } else {
            SmtpSecurity::StartTlsWhenOffered
        };
        let username = url
            .username
            .or_else(|| env.get::<String>("MAIL_USERNAME"))
            .filter(|username| !username.is_empty());
        let password = url.password.or_else(|| env.get::<String>("MAIL_PASSWORD"));
        let local_domain = url
            .local_domain
            .or_else(|| env.get::<String>("MAIL_EHLO_DOMAIN"))
            .or_else(|| {
                let app_url = env.get::<String>("APP_URL")?;
                url::Url::parse(&app_url).ok()?.host_str().map(str::to_owned)
            });

        Self {
            host: url
                .host
                .or_else(|| env.get::<String>("MAIL_HOST"))
                .unwrap_or_else(|| "127.0.0.1".to_owned()),
            port,
            security,
            username,
            password,
            verify_peer: url.verify_peer.unwrap_or(true),
            local_domain,
            timeout: SMTP_TIMEOUT,
        }
    }
}

/// The `sendmail` mailer's settings.
///
/// PHP runs `MAIL_SENDMAIL_PATH` (`/usr/sbin/sendmail -bs -i`) and speaks SMTP over its standard
/// input (`-bs`). The panel runs only the program, as `<program> -i -f <sender> -- <recipients>`
/// with the message on standard input, which every sendmail-compatible program (Postfix, Exim,
/// msmtp, ssmtp) accepts; other arguments in the variable are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendmailSettings {
    pub program: String,
}

impl SendmailSettings {
    pub fn from_env(env: &Env) -> Self {
        let path = env
            .get::<String>("MAIL_SENDMAIL_PATH")
            .unwrap_or_else(|| "/usr/sbin/sendmail -bs -i".to_owned());

        Self {
            program: path
                .split_whitespace()
                .next()
                .unwrap_or("/usr/sbin/sendmail")
                .to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smtp(vars: &[(&str, &str)]) -> SmtpSettings {
        let env = Env::from_iter(vars.iter().copied());
        let settings = SmtpSettings::from_env(&env);
        assert!(env.validate().is_ok(), "{:?}", env.validate());
        settings
    }

    fn invalid(vars: &[(&str, &str)]) -> String {
        let env = Env::from_iter(vars.iter().copied());
        mail(&env);
        env.validate().expect_err("the variables are invalid").to_string()
    }

    #[test]
    fn the_php_env_example_uses_starttls_when_offered_on_587() {
        let settings = smtp(&[
            ("MAIL_SCHEME", "null"),
            ("MAIL_HOST", "smtp.eu1.unione.io"),
            ("MAIL_PORT", "587"),
            ("MAIL_USERNAME", "user"),
            ("MAIL_PASSWORD", "secret"),
            ("APP_URL", "https://panel.example.com"),
        ]);

        assert_eq!(
            settings,
            SmtpSettings {
                host: "smtp.eu1.unione.io".into(),
                port: 587,
                security: SmtpSecurity::StartTlsWhenOffered,
                username: Some("user".into()),
                password: Some("secret".into()),
                verify_peer: true,
                local_domain: Some("panel.example.com".into()),
                timeout: SMTP_TIMEOUT,
            }
        );
        assert!(!format!("{settings:?}").contains("secret"));
    }

    #[test]
    fn defaults_are_phps() {
        let settings = smtp(&[]);

        assert_eq!(settings.host, "127.0.0.1");
        assert_eq!(settings.port, 2525);
        assert_eq!(settings.security, SmtpSecurity::StartTlsWhenOffered);
        assert_eq!(settings.username, None);
        assert_eq!(settings.local_domain, None);
    }

    #[test]
    fn smtps_and_port_465_use_implicit_tls() {
        assert_eq!(smtp(&[("MAIL_SCHEME", "smtps")]).port, 465);
        assert_eq!(smtp(&[("MAIL_SCHEME", "smtps")]).security, SmtpSecurity::Implicit);
        assert_eq!(smtp(&[("MAIL_PORT", "465")]).security, SmtpSecurity::Implicit);
        assert_eq!(
            smtp(&[("MAIL_ENCRYPTION", "ssl"), ("MAIL_PORT", "2465")]).security,
            SmtpSecurity::Implicit
        );
        assert_eq!(
            smtp(&[("MAIL_ENCRYPTION", "tls"), ("MAIL_PORT", "587")]).security,
            SmtpSecurity::StartTlsWhenOffered
        );
        // MAIL_SCHEME wins over the older variable.
        assert_eq!(
            smtp(&[("MAIL_SCHEME", "smtp"), ("MAIL_ENCRYPTION", "ssl"), ("MAIL_PORT", "25")]).security,
            SmtpSecurity::StartTlsWhenOffered
        );
    }

    #[test]
    fn an_empty_username_sends_without_authenticating() {
        assert_eq!(smtp(&[("MAIL_USERNAME", ""), ("MAIL_PASSWORD", "x")]).username, None);
    }

    #[test]
    fn the_ehlo_domain_can_be_set() {
        let settings = smtp(&[
            ("MAIL_EHLO_DOMAIN", "mx.example.com"),
            ("APP_URL", "https://panel.test"),
        ]);

        assert_eq!(settings.local_domain.as_deref(), Some("mx.example.com"));
    }

    #[test]
    fn mail_url_wins_and_reads_symfonys_options() {
        let settings = smtp(&[
            (
                "MAIL_URL",
                "smtp://us%40er:p%40ss@relay.example.com:2587?verify_peer=0&local_domain=me.example.com&require_tls=1",
            ),
            ("MAIL_HOST", "ignored"),
            ("MAIL_PORT", "25"),
            ("MAIL_USERNAME", "ignored"),
        ]);

        assert_eq!(settings.host, "relay.example.com");
        assert_eq!(settings.port, 2587);
        assert_eq!(settings.security, SmtpSecurity::StartTlsRequired);
        assert_eq!(settings.username.as_deref(), Some("us@er"));
        assert_eq!(settings.password.as_deref(), Some("p@ss"));
        assert!(!settings.verify_peer);
        assert_eq!(settings.local_domain.as_deref(), Some("me.example.com"));

        assert_eq!(
            smtp(&[("MAIL_URL", "smtp://localhost:1025?auto_tls=false")]).security,
            SmtpSecurity::Plain
        );
        assert_eq!(smtp(&[("MAIL_URL", "smtps://mail.example.com")]).port, 465);
        assert_eq!(
            smtp(&[("MAIL_URL", "smtp://mail.example.com"), ("MAIL_PORT", "26")]).port,
            26
        );
    }

    #[test]
    fn invalid_values_stop_the_panel_at_startup() {
        assert!(invalid(&[("MAIL_MAILER", "mailgun")]).contains(SUPPORTED_MAILERS));
        assert!(invalid(&[("MAIL_SCHEME", "tls")]).contains("MAIL_SCHEME"));
        assert!(invalid(&[("MAIL_ENCRYPTION", "maybe")]).contains("MAIL_ENCRYPTION"));
        assert!(invalid(&[("MAIL_PORT", "smtp")]).contains("MAIL_PORT"));
        assert!(invalid(&[("MAIL_URL", "http://example.com")]).contains("MAIL_URL"));
        assert!(invalid(&[("MAIL_URL", "not a url")]).contains("MAIL_URL"));
        assert!(invalid(&[("MAIL_URL", "smtp://h?auto_tls=perhaps")]).contains("MAIL_URL"));
    }

    #[test]
    fn php_mailer_names_are_mailers() {
        for name in SUPPORTED_MAILERS.split(", ") {
            let env = Env::from_iter([("MAIL_MAILER", name.to_ascii_uppercase())]);
            let mail = mail(&env);

            assert!(env.validate().is_ok(), "{name}");
            assert_eq!(mail.default, name);
            assert!(mail.mailers.contains_key(name), "{name}");
        }

        let mail = mail(&Env::default());
        assert_eq!(mail.default, "log");
        assert_eq!(mail.mailers["smtp"].driver(), "smtp");
        assert_eq!(mail.mailers["sendmail"].driver(), "sendmail");
        assert_eq!(mail.mailers["array"].driver(), "log");
        assert_eq!(mail.mailers["ses-v2"].driver(), "ses");
        let MailerConfig::Failover(failover) = &mail.mailers["failover"] else {
            panic!("failover is a failover mailer");
        };
        assert_eq!(failover.mailers, ["smtp", "log"]);
    }

    #[test]
    fn sendmail_runs_the_program_of_the_php_path() {
        let read = |vars: &[(&str, &str)]| SendmailSettings::from_env(&Env::from_iter(vars.iter().copied())).program;

        assert_eq!(read(&[]), "/usr/sbin/sendmail");
        assert_eq!(read(&[("MAIL_SENDMAIL_PATH", "/usr/bin/msmtp -t")]), "/usr/bin/msmtp");
        assert_eq!(read(&[("MAIL_SENDMAIL_PATH", "   ")]), "/usr/sbin/sendmail");
    }
}
