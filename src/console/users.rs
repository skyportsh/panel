//! `user:create` (PHP's `CreateUser` command), which is how a fresh install gets its first admin.

use laravel::console::{Console, command};
use laravel::model::create;
use laravel::validation::{Validate, ValidationError};

use crate::models::User;

/// The PHP command's rules.
#[derive(Validate)]
struct NewUser {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255), unique(User::email))]
    email: String,
    #[validate(required, min_length(8))]
    password: String,
}

/// Create a new user account
#[command("user:create")]
pub async fn create_user(
    /// The name of the user
    #[arg(long)]
    name: Option<String>,
    /// The email address
    #[arg(long)]
    email: Option<String>,
    /// The password (insecure: visible in shell history and the process list; omit to be prompted)
    #[arg(long, conflicts_with = "password_file")]
    password: Option<String>,
    /// Read the password from this file (its first line), for automation without exposing it
    #[arg(long, value_name = "PATH")]
    password_file: Option<std::path::PathBuf>,
    /// Grant administrator privileges
    #[arg(long)]
    admin: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let name = match name {
        Some(name) => name,
        None => console.ask("Name").default("").await?,
    };
    let email = match email {
        Some(email) => email,
        None => console.ask("Email address").default("").await?,
    };
    // 71f4ff2: the password is asked for with hidden input; `--password` stays for automation,
    // with a warning, because argv ends up in shell history and the process list.
    let password = match (password, password_file) {
        (_, Some(path)) => match std::fs::read_to_string(&path) {
            Ok(contents) => contents.lines().next().unwrap_or_default().to_owned(),
            Err(error) => {
                console.error(format!("Couldn't read the password file {}: {error}", path.display()));
                return Ok(1);
            }
        },
        (Some(password), None) => {
            console.warn(
                "Passing --password exposes it in your shell history and the process list. Omit it to be prompted securely, and rotate this password after first login.",
            );
            password
        }
        (None, None) => console.password("Password (input hidden)").default("").await?,
    };
    // Without interaction the question takes its default, as PHP skips it with --no-interaction.
    let is_admin = admin
        || console
            .confirm("Should this user be an administrator?")
            .default(false)
            .await?;

    let input = NewUser { name, email, password };
    match input.validate().await {
        Ok(()) => {}
        Err(ValidationError::Invalid(errors)) => {
            for (_, messages) in errors.errors() {
                for message in messages {
                    console.error(message);
                }
            }
            return Ok(1);
        }
        Err(ValidationError::Failed(error)) => return Err(error),
    }

    let user = create!(User {
        name: &input.name,
        email: &input.email,
        password: &input.password,
        is_admin: is_admin,
        email_verified_at: laravel::now(),
    })
    .await?;
    // PHP marks the email verified and fires `Verified`, whose listener links waiting invitations.
    crate::services::server_subusers::link_pending_invitations(&user).await?;

    console.info(format!("User {} <{}> created successfully.", user.name, user.email));
    if is_admin {
        console.info("Administrator privileges granted.");
    }

    Ok(0)
}
