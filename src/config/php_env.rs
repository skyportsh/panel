//! The PHP panel's `.env` values that the framework names differently, translated before the
//! framework reads them, so an existing `.env` works unchanged.
//!
//! | Variable | PHP value | Becomes |
//! | --- | --- | --- |
//! | `LOG_CHANNEL` | `stack` | The channels in `LOG_STACK` (default `single`), each translated |
//! | | `single`, `daily`, `emergency` | `daily` (`storage/logs/laravel.<date>.log`) |
//! | | `errorlog`, `syslog` | `stderr` |
//! | | `null` | No channel |
//! | | `slack`, `papertrail` | Left out, with a warning |
//! | `CACHE_STORE` | `array`, `file` | `memory`, `database` |
//! | `SESSION_DRIVER` | `array` | `memory` |
//! | `QUEUE_CONNECTION` | `deferred`, `background` | `sync` |
//! | `REDIS_HOST`, `REDIS_PORT`, `REDIS_USERNAME`, `REDIS_PASSWORD` | | `REDIS_URL`, when it isn't set |
//!
//! A variable set to `null` reads as unset, in PHP and here, so for example `CACHE_STORE=null`
//! keeps the default store. The `MAIL_*` variables are read by `config::mail`.

use laravel::config::Env;
use laravel::foundation::ApplicationBuilder;

/// The translations of one environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhpEnv {
    /// The variables to set over the environment, with the framework's names for PHP's values.
    pub overrides: Vec<(String, String)>,
    /// What was translated, for the line logged at startup.
    pub translated: Vec<String>,
    /// What can't be translated and is left out, for a warning at startup.
    pub dropped: Vec<String>,
    /// `LOG_CHANNEL` names only channels that log nowhere, such as `null`.
    pub no_log_channels: bool,
}

impl PhpEnv {
    pub fn read(env: &Env) -> Self {
        let mut php = Self::default();
        php.log_channels(env);
        php.rename(env, "CACHE_STORE", &[("array", "memory"), ("file", "database")]);
        php.rename(env, "SESSION_DRIVER", &[("array", "memory")]);
        php.rename(env, "QUEUE_CONNECTION", &[("deferred", "sync"), ("background", "sync")]);
        php.redis_url(env);

        php
    }

    /// Applies the translations to the application, and logs them once it has booted.
    pub fn apply(self, builder: ApplicationBuilder) -> ApplicationBuilder {
        let Self {
            overrides,
            translated,
            dropped,
            no_log_channels,
        } = self;
        let mut builder = builder.with_envs(overrides);
        if no_log_channels {
            builder = builder.with_config(|config, _| config.logging.channels.clear());
        }
        if !translated.is_empty() || !dropped.is_empty() {
            builder = builder.booted(move |_| async move {
                if !translated.is_empty() {
                    tracing::info!("Translated the PHP panel's .env: {}", translated.join("; "));
                }
                if !dropped.is_empty() {
                    tracing::warn!("Not supported by the Rust panel, ignored: {}", dropped.join("; "));
                }
            });
        }

        builder
    }

    fn set(&mut self, key: &str, value: impl Into<String>) {
        self.overrides.push((key.to_owned(), value.into()));
    }

    fn rename(&mut self, env: &Env, key: &str, names: &[(&str, &str)]) {
        let Some(value) = env.get::<String>(key) else {
            return;
        };
        let lowercase = value.trim().to_ascii_lowercase();
        if let Some((_, name)) = names.iter().find(|(php, _)| *php == lowercase) {
            self.set(key, *name);
            self.translated.push(format!("{key}={value} is {name}"));
        }
    }

    fn log_channels(&mut self, env: &Env) {
        let Some(value) = env.get::<String>("LOG_CHANNEL") else {
            return;
        };
        let stack = env.get::<String>("LOG_STACK").unwrap_or_else(|| "single".to_owned());
        let mut expanded_stack = false;
        let mut channels: Vec<String> = Vec::new();
        for name in list(&value) {
            let names = if name == "stack" {
                expanded_stack = true;
                list(&stack).into_iter().filter(|name| name != "stack").collect()
            } else {
                vec![name]
            };
            for name in names {
                let channel = match name.as_str() {
                    "single" | "daily" | "emergency" => "daily",
                    "errorlog" | "syslog" => "stderr",
                    "null" => continue,
                    "slack" | "papertrail" => {
                        self.dropped.push(format!("the `{name}` log channel"));
                        continue;
                    }
                    other => other,
                };
                if !channels.iter().any(|known| known == channel) {
                    channels.push(channel.to_owned());
                }
            }
        }

        let translated = channels.join(",");
        if translated == list(&value).join(",") {
            return;
        }
        let from = if expanded_stack {
            format!("LOG_CHANNEL={value} (LOG_STACK={stack})")
        } else {
            format!("LOG_CHANNEL={value}")
        };
        if channels.is_empty() {
            // A valid placeholder for the framework to read; `apply` clears the channels.
            self.set("LOG_CHANNEL", "stderr");
            self.no_log_channels = true;
            self.translated.push(format!("{from} logs nowhere"));
        } else {
            self.set("LOG_CHANNEL", translated.as_str());
            self.translated.push(format!("{from} is {translated}"));
        }
    }

    fn redis_url(&mut self, env: &Env) {
        let get = |key: &str| env.get::<String>(key).filter(|value| !value.is_empty());
        if get("REDIS_URL").is_some() {
            return;
        }
        let host = get("REDIS_HOST");
        let port = get("REDIS_PORT");
        let username = get("REDIS_USERNAME");
        let password = get("REDIS_PASSWORD");
        if username.is_none()
            && password.is_none()
            && host.as_deref().is_none_or(|host| host == "127.0.0.1")
            && port.as_deref().is_none_or(|port| port == "6379")
        {
            return;
        }

        let encode =
            |value: &str| percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string();
        let credentials = match (username, password) {
            (None, None) => String::new(),
            (username, None) => format!("{}@", encode(&username.unwrap_or_default())),
            (username, Some(password)) => format!("{}:{}@", encode(&username.unwrap_or_default()), encode(&password)),
        };
        let host = host.unwrap_or_else(|| "127.0.0.1".to_owned());
        let port = port.unwrap_or_else(|| "6379".to_owned());
        self.set("REDIS_URL", format!("redis://{credentials}{host}:{port}"));
        self.translated.push(format!(
            "REDIS_HOST/REDIS_PORT/REDIS_PASSWORD are REDIS_URL=redis://{host}:{port}"
        ));
    }
}

/// The lowercased names in a comma-separated list.
fn list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(vars: &[(&str, &str)]) -> PhpEnv {
        PhpEnv::read(&Env::from_iter(vars.iter().copied()))
    }

    fn log_channel(vars: &[(&str, &str)]) -> Option<String> {
        read(vars)
            .overrides
            .into_iter()
            .find_map(|(key, value)| (key == "LOG_CHANNEL").then_some(value))
    }

    #[test]
    fn the_php_stack_becomes_its_channels() {
        let php = read(&[("LOG_CHANNEL", "stack"), ("LOG_STACK", "single")]);

        assert_eq!(php.overrides, [("LOG_CHANNEL".to_owned(), "daily".to_owned())]);
        assert_eq!(php.translated, ["LOG_CHANNEL=stack (LOG_STACK=single) is daily"]);
        assert!(!php.no_log_channels);

        assert_eq!(log_channel(&[("LOG_CHANNEL", "stack")]).as_deref(), Some("daily"));
        assert_eq!(
            log_channel(&[("LOG_CHANNEL", "stack"), ("LOG_STACK", "single, stderr,daily,stack")]).as_deref(),
            Some("daily,stderr")
        );
    }

    #[test]
    fn php_channels_become_the_nearest_channel() {
        assert_eq!(log_channel(&[("LOG_CHANNEL", "single")]).as_deref(), Some("daily"));
        assert_eq!(log_channel(&[("LOG_CHANNEL", "errorlog")]).as_deref(), Some("stderr"));
        assert_eq!(log_channel(&[("LOG_CHANNEL", "SYSLOG")]).as_deref(), Some("stderr"));
        assert_eq!(
            log_channel(&[("LOG_CHANNEL", "emergency,stdout")]).as_deref(),
            Some("daily,stdout")
        );
        // Names the framework knows are left alone, and unknown names are left for it to reject.
        assert_eq!(log_channel(&[("LOG_CHANNEL", "daily")]), None);
        assert_eq!(log_channel(&[("LOG_CHANNEL", "stderr,daily")]), None);
        assert_eq!(log_channel(&[("LOG_CHANNEL", "custom")]), None);
        assert_eq!(log_channel(&[("LOG_CHANNEL", "null")]), None);
        assert_eq!(log_channel(&[]), None);
    }

    #[test]
    fn slack_is_left_out_with_a_warning() {
        let php = read(&[("LOG_CHANNEL", "stack"), ("LOG_STACK", "daily,slack")]);

        assert_eq!(php.overrides, [("LOG_CHANNEL".to_owned(), "daily".to_owned())]);
        assert_eq!(php.dropped, ["the `slack` log channel"]);
    }

    #[test]
    fn the_null_channel_logs_nowhere() {
        // `LOG_STACK=null` alone reads as unset (the default `single`), in PHP too.
        let php = read(&[("LOG_CHANNEL", "stack"), ("LOG_STACK", "null,slack")]);

        assert!(php.no_log_channels);
        assert_eq!(php.overrides, [("LOG_CHANNEL".to_owned(), "stderr".to_owned())]);
        assert_eq!(
            php.translated,
            ["LOG_CHANNEL=stack (LOG_STACK=null,slack) logs nowhere"]
        );
        assert_eq!(
            log_channel(&[("LOG_CHANNEL", "stack"), ("LOG_STACK", "null")]).as_deref(),
            Some("daily")
        );
    }

    #[test]
    fn php_driver_names_become_the_frameworks() {
        let php = read(&[
            ("CACHE_STORE", "array"),
            ("SESSION_DRIVER", "Array"),
            ("QUEUE_CONNECTION", "deferred"),
        ]);

        assert_eq!(
            php.overrides,
            [
                ("CACHE_STORE".to_owned(), "memory".to_owned()),
                ("SESSION_DRIVER".to_owned(), "memory".to_owned()),
                ("QUEUE_CONNECTION".to_owned(), "sync".to_owned()),
            ]
        );
        assert_eq!(read(&[("CACHE_STORE", "file")]).overrides[0].1, "database");
        assert!(
            read(&[
                ("CACHE_STORE", "database"),
                ("SESSION_DRIVER", "database"),
                ("QUEUE_CONNECTION", "database")
            ])
            .overrides
            .is_empty()
        );
    }

    #[test]
    fn redis_variables_become_a_url() {
        let url = |vars: &[(&str, &str)]| {
            read(vars)
                .overrides
                .into_iter()
                .find_map(|(key, value)| (key == "REDIS_URL").then_some(value))
        };

        // The PHP .env.example's values are the framework's default.
        assert_eq!(
            url(&[
                ("REDIS_HOST", "127.0.0.1"),
                ("REDIS_PASSWORD", "null"),
                ("REDIS_PORT", "6379")
            ]),
            None
        );
        assert_eq!(
            url(&[
                ("REDIS_HOST", "redis"),
                ("REDIS_PASSWORD", "p@ss"),
                ("REDIS_PORT", "6380")
            ])
            .as_deref(),
            Some("redis://:p%40ss@redis:6380")
        );
        assert_eq!(
            url(&[("REDIS_USERNAME", "panel")]).as_deref(),
            Some("redis://panel@127.0.0.1:6379")
        );
        assert_eq!(url(&[("REDIS_HOST", "redis"), ("REDIS_URL", "redis://other")]), None);
        assert!(!read(&[("REDIS_PASSWORD", "secret")]).translated[0].contains("secret"));
    }
}
