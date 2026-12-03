//! The PHP panel's `smtp` and `sendmail` mailers, against an SMTP server and a sendmail program
//! faked in this process. No test sends real mail.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

use app::models::User;
use app::services::password_resets;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::mail::{self, Attachment, Mailable, Message};
use laravel::testing::prelude::*;

/// One mail the fake SMTP server accepted, with the session that sent it.
#[derive(Debug, Clone, Default)]
struct Delivery {
    ehlo: String,
    auth: Option<String>,
    mail_from: String,
    rcpt_to: Vec<String>,
    data: String,
}

/// An SMTP server that accepts every mail and keeps it, speaking just enough ESMTP for lettre:
/// `EHLO` (offering `AUTH PLAIN LOGIN`, not `STARTTLS`), `AUTH PLAIN`, `MAIL`, `RCPT`, `DATA`,
/// `RSET`, `NOOP`, `QUIT`.
struct FakeSmtp {
    port: u16,
    deliveries: Arc<Mutex<Vec<Delivery>>>,
}

impl FakeSmtp {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("the bound address").port();
        let deliveries = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&deliveries);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let kept = Arc::clone(&kept);
                std::thread::spawn(move || {
                    let _ = session(stream, &kept);
                });
            }
        });

        Self { port, deliveries }
    }

    /// The mail delivered to `recipient`, the only one.
    fn delivered_to(&self, recipient: &str) -> Delivery {
        let deliveries: Vec<Delivery> = self
            .deliveries
            .lock()
            .unwrap()
            .iter()
            .filter(|delivery| delivery.rcpt_to.iter().any(|to| to == recipient))
            .cloned()
            .collect();
        assert_eq!(deliveries.len(), 1, "one mail to {recipient}: {deliveries:#?}");
        deliveries.into_iter().next().unwrap()
    }
}

fn session(stream: TcpStream, deliveries: &Mutex<Vec<Delivery>>) -> std::io::Result<()> {
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let mut delivery = Delivery::default();
    writer.write_all(b"220 fake.test ESMTP\r\n")?;

    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let command = line.trim_end();
        let upper = command.to_ascii_uppercase();
        let reply: &[u8] = if upper.starts_with("EHLO ") || upper.starts_with("HELO ") {
            delivery.ehlo = command[5..].to_owned();
            b"250-fake.test\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n"
        } else if upper.starts_with("AUTH PLAIN ") {
            let decoded = STANDARD.decode(&command[11..]).unwrap_or_default();
            delivery.auth = Some(String::from_utf8_lossy(&decoded).into_owned());
            b"235 2.7.0 Authentication successful\r\n"
        } else if upper.starts_with("MAIL FROM:") {
            delivery.mail_from = address(&command[10..]);
            b"250 2.1.0 Ok\r\n"
        } else if upper.starts_with("RCPT TO:") {
            delivery.rcpt_to.push(address(&command[8..]));
            b"250 2.1.5 Ok\r\n"
        } else if upper == "DATA" {
            writer.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")?;
            let mut data = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                if line == ".\r\n" {
                    break;
                }
                data.push_str(line.strip_prefix('.').unwrap_or(&line));
            }
            let mut sent = std::mem::take(&mut delivery);
            sent.data = data;
            delivery.ehlo.clone_from(&sent.ehlo);
            delivery.auth.clone_from(&sent.auth);
            deliveries.lock().unwrap().push(sent);
            b"250 2.0.0 Ok: queued as FAKE1\r\n"
        } else if upper == "RSET" || upper == "NOOP" {
            b"250 2.0.0 Ok\r\n"
        } else if upper == "QUIT" {
            writer.write_all(b"221 2.0.0 Bye\r\n")?;
            return Ok(());
        } else {
            b"502 5.5.2 Command not recognized\r\n"
        };
        writer.write_all(reply)?;
    }
}

/// `<a@b> BODY=8BITMIME` as `a@b`.
fn address(argument: &str) -> String {
    let argument = argument.trim();
    let end = argument.find('>').unwrap_or(argument.len());
    argument[..end].trim_start_matches('<').to_owned()
}

/// The server every test in this file shares; tests tell their mail apart by recipient.
static SMTP: LazyLock<FakeSmtp> = LazyLock::new(FakeSmtp::start);

fn smtp_envs() -> Vec<(&'static str, String)> {
    vec![
        ("MAIL_MAILER", "smtp".into()),
        ("MAIL_SCHEME", "null".into()),
        ("MAIL_HOST", "127.0.0.1".into()),
        ("MAIL_PORT", SMTP.port.to_string()),
        ("MAIL_FROM_ADDRESS", "noreply@panel.test".into()),
        ("MAIL_FROM_NAME", "Skyport Panel".into()),
        ("APP_URL", "http://localhost".into()),
    ]
}

fn app_with_smtp() -> Application {
    let mut envs = smtp_envs();
    envs.extend([("MAIL_USERNAME", "panel".into()), ("MAIL_PASSWORD", "s3cret".into())]);
    app::testing::configure().with_envs(envs).create()
}

fn app_with_anonymous_smtp() -> Application {
    app::testing::configure().with_envs(smtp_envs()).create()
}

/// The fake server speaks plain SMTP and offers no STARTTLS.
fn app_with_implicit_tls() -> Application {
    let mut envs = smtp_envs();
    envs.push(("MAIL_SCHEME", "smtps".into()));
    app::testing::configure().with_envs(envs).create()
}

fn app_requiring_starttls() -> Application {
    let mut envs = smtp_envs();
    envs.push(("MAIL_URL", format!("smtp://127.0.0.1:{}?require_tls=true", SMTP.port)));
    app::testing::configure().with_envs(envs).create()
}

fn app_with_closed_smtp_port() -> Application {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let mut envs = smtp_envs();
    envs.push(("MAIL_PORT", port.to_string()));
    app::testing::configure().with_envs(envs).create()
}

/// The headers of a MIME entity, unfolded and keyed by lowercase name, and its body.
fn parse(entity: &str) -> (HashMap<String, String>, String) {
    let (head, body) = entity.split_once("\r\n\r\n").unwrap_or((entity, ""));
    let mut headers: HashMap<String, String> = HashMap::new();
    let mut last = String::new();
    for line in head.split("\r\n") {
        if line.starts_with([' ', '\t']) {
            headers.get_mut(&last).unwrap().push_str(line.trim_start());
        } else if let Some((name, value)) = line.split_once(':') {
            last = name.to_ascii_lowercase();
            headers.insert(last.clone(), value.trim().to_owned());
        }
    }
    (headers, body.to_owned())
}

/// The decoded parts of a multipart body, by content type.
fn parts(content_type: &str, body: &str) -> HashMap<String, String> {
    let boundary = content_type
        .split("boundary=")
        .nth(1)
        .expect("a multipart boundary")
        .trim_matches('"');
    body.split(&format!("--{boundary}"))
        .skip(1)
        .filter(|part| !part.starts_with("--"))
        .flat_map(|part| {
            // The line break before the next delimiter belongs to the delimiter.
            let part = part.trim_start_matches("\r\n");
            let (headers, body) = parse(part.strip_suffix("\r\n").unwrap_or(part));
            let kind = headers["content-type"].split(';').next().unwrap().to_owned();
            if kind.starts_with("multipart/") {
                return parts(&headers["content-type"], &body).into_iter().collect::<Vec<_>>();
            }
            let encoding = headers.get("content-transfer-encoding").map(String::as_str);
            vec![(kind, decode(encoding, &body))]
        })
        .collect()
}

fn decode(encoding: Option<&str>, body: &str) -> String {
    match encoding {
        Some("base64") => {
            let compact: String = body.split_whitespace().collect();
            String::from_utf8(STANDARD.decode(compact).expect("base64")).expect("UTF-8")
        }
        Some("quoted-printable") => {
            let joined = body.replace("=\r\n", "");
            let bytes = joined.as_bytes();
            let mut out = Vec::new();
            let mut index = 0;
            while index < bytes.len() {
                if bytes[index] == b'=' && index + 2 < bytes.len() {
                    let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
                    out.push(u8::from_str_radix(hex, 16).expect("a QP escape"));
                    index += 3;
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            String::from_utf8(out).expect("UTF-8")
        }
        _ => body.to_owned(),
    }
}

#[laravel::test(app = app_with_smtp)]
async fn password_reset_mail_is_sent_over_smtp(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/forgot-password")
        .from("/forgot-password")
        .form([("email", user.email.as_str())])
        .await
        .assert_redirect_back()
        .assert_session_has("status", password_resets::SENT);

    let delivery = SMTP.delivered_to(&user.email);
    assert_eq!(delivery.ehlo, "localhost");
    assert_eq!(delivery.auth.as_deref(), Some("\0panel\0s3cret"));
    assert_eq!(delivery.mail_from, "noreply@panel.test");
    assert_eq!(delivery.rcpt_to, std::slice::from_ref(&user.email));

    let (headers, body) = parse(&delivery.data);
    assert_eq!(headers["from"], "\"Skyport Panel\" <noreply@panel.test>");
    assert!(headers["to"].contains(&user.email), "{}", headers["to"]);
    assert_eq!(headers["subject"], "Reset your password");
    assert!(
        headers["message-id"].ends_with("@panel.test>"),
        "{}",
        headers["message-id"]
    );
    assert!(headers.contains_key("date"));
    assert!(!headers.contains_key("bcc"));
    assert!(headers["content-type"].starts_with("multipart/alternative"));

    let parts = parts(&headers["content-type"], &body);
    let text = &parts["text/plain"];
    let html = &parts["text/html"];
    let link_start = text.find("http://localhost/reset-password/").expect("the reset link");
    let link = text[link_start..].split_whitespace().next().unwrap();
    assert!(html.contains(&link.replace('&', "&amp;")), "{html}");
    let token = link["http://localhost/reset-password/".len()..]
        .split('?')
        .next()
        .unwrap();
    assert!(password_resets::token_is_valid(&user, token).await?);

    Ok(())
}

#[laravel::test(app = app_with_anonymous_smtp)]
async fn smtp_without_a_username_does_not_authenticate(_app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    assert_eq!(password_resets::send_reset_link(&user.email).await?, Ok(()));

    assert_eq!(SMTP.delivered_to(&user.email).auth, None);

    Ok(())
}

struct Report;

impl Mailable for Report {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject("Weekly report")
            .reply_to("support@panel.test")
            .cc("cc@panel.test")
            .bcc("hidden@panel.test")
            .header("X-Skyport-Report", "weekly")
            .text("The report is attached.")
            .attach(Attachment::from_bytes(b"node,cpu\nfra-1,42\n".to_vec(), "report.csv")))
    }
}

#[laravel::test(app = app_with_anonymous_smtp)]
async fn attachments_cc_and_bcc_go_over_smtp(_app: Application) -> laravel::Result<()> {
    mail::to("report-owner@panel.test").send(Report).await?;

    let delivery = SMTP.delivered_to("report-owner@panel.test");
    assert_eq!(
        delivery.rcpt_to,
        ["report-owner@panel.test", "cc@panel.test", "hidden@panel.test"]
    );
    let (headers, body) = parse(&delivery.data);
    assert_eq!(headers["reply-to"], "support@panel.test");
    assert_eq!(headers["cc"], "cc@panel.test");
    assert!(!headers.contains_key("bcc"), "Bcc stays out of the message");
    assert_eq!(headers["x-skyport-report"], "weekly");
    assert!(headers["content-type"].starts_with("multipart/mixed"));
    let parts = parts(&headers["content-type"], &body);
    assert_eq!(parts["text/plain"].trim_end(), "The report is attached.");
    assert_eq!(parts["text/csv"].replace("\r\n", "\n"), "node,cpu\nfra-1,42\n");

    Ok(())
}

#[laravel::test(app = app_with_closed_smtp_port)]
async fn an_unreachable_smtp_server_fails_the_send(_app: Application) -> laravel::Result<()> {
    let error = mail::to("nobody@panel.test")
        .send(Report)
        .await
        .expect_err("nothing listens on the port");

    assert!(
        error.to_string().contains("the SMTP server didn't accept the mail"),
        "{error}"
    );

    Ok(())
}

#[laravel::test(app = app_with_implicit_tls)]
async fn smtps_speaks_tls_from_the_first_byte(_app: Application) -> laravel::Result<()> {
    let result = mail::to("implicit-tls@panel.test").send(Report).await;

    assert!(result.is_err(), "the plain server can't complete a TLS handshake");
    assert!(
        SMTP.deliveries
            .lock()
            .unwrap()
            .iter()
            .all(|delivery| !delivery.rcpt_to.iter().any(|to| to == "implicit-tls@panel.test"))
    );

    Ok(())
}

#[laravel::test(app = app_requiring_starttls)]
async fn required_starttls_sends_nothing_when_the_server_offers_none(_app: Application) -> laravel::Result<()> {
    let error = mail::to("required-tls@panel.test")
        .send(Report)
        .await
        .expect_err("the server offers no STARTTLS");

    assert!(
        error.to_string().contains("the SMTP server didn't accept the mail"),
        "{error}"
    );
    assert!(
        SMTP.deliveries
            .lock()
            .unwrap()
            .iter()
            .all(|delivery| !delivery.rcpt_to.iter().any(|to| to == "required-tls@panel.test"))
    );

    Ok(())
}

/// A directory of its own for this process's fake sendmail.
static SENDMAIL_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("skyport-fake-sendmail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("sendmail");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\ncat > '{0}/message'\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
});

fn app_with_sendmail() -> Application {
    let path = format!("{} -bs -i", SENDMAIL_DIR.join("sendmail").display());
    app::testing::configure()
        .with_envs([
            ("MAIL_MAILER", "sendmail"),
            ("MAIL_SENDMAIL_PATH", path.as_str()),
            ("MAIL_FROM_ADDRESS", "noreply@panel.test"),
        ])
        .create()
}

#[laravel::test(app = app_with_sendmail)]
async fn sendmail_receives_the_message_on_standard_input(_app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    assert_eq!(password_resets::send_reset_link(&user.email).await?, Ok(()));

    let args = std::fs::read_to_string(SENDMAIL_DIR.join("args"))?;
    assert_eq!(
        args.lines().collect::<Vec<_>>(),
        ["-i", "-f", "noreply@panel.test", "--", user.email.as_str()]
    );
    let message = std::fs::read_to_string(SENDMAIL_DIR.join("message"))?;
    let (headers, _) = parse(&message.replace("\r\n", "\n").replace('\n', "\r\n"));
    assert_eq!(headers["subject"], "Reset your password");
    assert!(headers["to"].contains(&user.email));

    Ok(())
}
