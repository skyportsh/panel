//! The `smtp` and `sendmail` mail transports of the PHP panel, which the framework doesn't ship.
//! `crate::config::mail` reads their settings from PHP's `MAIL_*` variables.

use laravel::mail::{Address, Email, SentMessage, Transport};
use lettre::message::header::{ContentType, HeaderName, HeaderValue};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{AsyncSendmailTransport, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::config::mail::{SendmailSettings, SmtpSecurity, SmtpSettings};

/// The driver name of the `smtp` mailer.
pub const SMTP: &str = "smtp";
/// The driver name of the `sendmail` mailer.
pub const SENDMAIL: &str = "sendmail";

/// Registers the `smtp` and `sendmail` drivers.
pub fn register(app: &mut laravel::container::Registrar) {
    app.mail()
        .extend(SMTP, async |_app, mailer| {
            SmtpTransport::new(mailer.settings::<SmtpSettings>()?)
        })
        .extend(SENDMAIL, async |_app, mailer| {
            Ok(SendmailTransport::new(mailer.settings::<SendmailSettings>()?))
        });
}

fn failed(what: &str, error: &(dyn std::error::Error + 'static)) -> laravel::Error {
    let causes: Vec<String> = std::iter::successors(Some(error), |error| error.source())
        .map(ToString::to_string)
        .collect();
    laravel::Error::msg(format!("{what}: {}", causes.join(": ")))
}

/// Sends mail to an SMTP server, as PHP's Symfony `EsmtpTransport` does.
pub struct SmtpTransport {
    transport: AsyncSmtpTransport<Tokio1Executor>,
}

impl SmtpTransport {
    /// Builds the transport. It connects on each send, not here.
    ///
    /// # Errors
    ///
    /// Fails when the TLS settings can't be built.
    pub fn new(settings: &SmtpSettings) -> laravel::Result<Self> {
        let parameters = || {
            TlsParameters::builder(settings.host.clone())
                .dangerous_accept_invalid_certs(!settings.verify_peer)
                .dangerous_accept_invalid_hostnames(!settings.verify_peer)
                .build_rustls()
                .map_err(|error| failed("the SMTP TLS settings are invalid", &error))
        };
        let tls = match settings.security {
            SmtpSecurity::Implicit => Tls::Wrapper(parameters()?),
            SmtpSecurity::StartTlsWhenOffered => Tls::Opportunistic(parameters()?),
            SmtpSecurity::StartTlsRequired => Tls::Required(parameters()?),
            SmtpSecurity::Plain => Tls::None,
        };
        let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(settings.host.as_str())
            .port(settings.port)
            .tls(tls)
            .timeout(Some(settings.timeout));
        if let Some(username) = &settings.username {
            builder = builder.credentials(Credentials::new(
                username.clone(),
                settings.password.clone().unwrap_or_default(),
            ));
        }
        if let Some(domain) = &settings.local_domain {
            builder = builder.hello_name(ClientId::Domain(domain.clone()));
        }

        Ok(Self {
            transport: builder.build(),
        })
    }
}

impl Transport for SmtpTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let message = message(email).await?;
        let response = self
            .transport
            .send(message)
            .await
            .map_err(|error| failed("the SMTP server didn't accept the mail", &error))?;

        Ok(SentMessage::new(response.message().collect::<Vec<_>>().join(" ")))
    }
}

/// Hands mail to a local sendmail-compatible program.
pub struct SendmailTransport {
    transport: AsyncSendmailTransport<Tokio1Executor>,
}

impl SendmailTransport {
    pub fn new(settings: &SendmailSettings) -> Self {
        Self {
            transport: AsyncSendmailTransport::new_with_command(settings.program.as_str()),
        }
    }
}

impl Transport for SendmailTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let message = message(email).await?;
        self.transport
            .send(message)
            .await
            .map_err(|error| failed("sendmail didn't accept the mail", &error))?;

        Ok(SentMessage::new(email.id()))
    }
}

fn mailbox(address: &Address) -> laravel::Result<Mailbox> {
    let email = address
        .email()
        .parse()
        .map_err(|error| failed(&format!("`{}` can't be mailed", address.email()), &error))?;

    Ok(Mailbox::new(address.name().map(str::to_owned), email))
}

/// The email as a MIME message: the text and HTML bodies as alternatives, inline images next to
/// them, and attachments after them. The `Bcc` header is left out of the message; the recipients
/// still receive it through the envelope.
pub async fn message(email: &Email) -> laravel::Result<Message> {
    let domain = email
        .from()
        .email()
        .rsplit_once('@')
        .map_or("localhost", |(_, domain)| domain);
    let mut builder = Message::builder()
        .from(mailbox(email.from())?)
        .subject(email.subject())
        .message_id(Some(format!("<{}@{domain}>", email.id())))
        .date_now();
    for address in email.reply_to() {
        builder = builder.reply_to(mailbox(address)?);
    }
    for address in email.to() {
        builder = builder.to(mailbox(address)?);
    }
    for address in email.cc() {
        builder = builder.cc(mailbox(address)?);
    }
    for address in email.bcc() {
        builder = builder.bcc(mailbox(address)?);
    }
    for (name, value) in email.headers() {
        let name = HeaderName::new_from_ascii(name.clone())
            .map_err(|error| failed(&format!("the header `{name}` is invalid"), &error))?;
        builder = builder.raw_header(HeaderValue::new(name, value.clone()));
    }

    let mut inline = Vec::new();
    let mut attached = Vec::new();
    for attachment in email.attachments() {
        let contents = attachment.bytes().await?.to_vec();
        let content_type = ContentType::parse(attachment.mime_type())
            .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("a valid type"));
        match attachment.content_id() {
            Some(id) => inline.push(
                Attachment::new_inline_with_name(id.to_owned(), attachment.file_name().to_owned())
                    .body(contents, content_type),
            ),
            None => attached.push(Attachment::new(attachment.file_name().to_owned()).body(contents, content_type)),
        }
    }

    let mut body = match (email.text(), email.html()) {
        (Some(text), Some(html)) => Part::Multi(MultiPart::alternative_plain_html(text.to_owned(), html.to_owned())),
        (None, Some(html)) => Part::Single(SinglePart::html(html.to_owned())),
        (text, None) => Part::Single(SinglePart::plain(text.unwrap_or_default().to_owned())),
    };
    if !inline.is_empty() {
        body = Part::Multi(
            inline
                .into_iter()
                .fold(body.into(MultiPart::related()), MultiPart::singlepart),
        );
    }
    if !attached.is_empty() {
        body = Part::Multi(
            attached
                .into_iter()
                .fold(body.into(MultiPart::mixed()), MultiPart::singlepart),
        );
    }

    match body {
        Part::Single(part) => builder.singlepart(part),
        Part::Multi(part) => builder.multipart(part),
    }
    .map_err(|error| failed("the mail can't be built", &error))
}

enum Part {
    Single(SinglePart),
    Multi(MultiPart),
}

impl Part {
    /// This part as the first part of a new multipart.
    fn into(self, multipart: lettre::message::MultiPartBuilder) -> MultiPart {
        match self {
            Self::Single(part) => multipart.singlepart(part),
            Self::Multi(part) => multipart.multipart(part),
        }
    }
}
