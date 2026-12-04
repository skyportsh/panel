//! The panel setting that makes administrators, or everyone, set up two-factor authentication.

use app::http::handlers::auth::confirm_password::CONFIRMED_AT;
use app::http::middleware::TWO_FACTOR_REQUIRED_MESSAGE;
use app::models::User;
use app::services::app_settings;
use app::testing::{admin, user};
use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test]
async fn nobody_is_held_up_by_default(app: Application) -> laravel::Result<()> {
    app.get("/home").acting_as(&user().await?).await.assert_ok();
    app.get("/admin").acting_as(&admin().await?).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn accounts_without_two_factor_are_sent_to_set_it_up(app: Application) -> laravel::Result<()> {
    app_settings::set_two_factor_requirement("all").await?;
    let user = user().await?;

    app.get("/home")
        .acting_as(&user)
        .await
        .assert_redirect_to("/settings/security")
        .assert_session_has("warning", TWO_FACTOR_REQUIRED_MESSAGE);
    app.get("/home")
        .acting_as(&user)
        .header("accept", "application/json")
        .await
        .assert_forbidden();

    app.get("/settings/security")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("twoFactorRequired", true);
    app.post("/logout").acting_as(&user).await.assert_redirect();

    let secured = User::factory().with_two_factor().create().await?;
    app.get("/home").acting_as(&secured).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn the_admin_requirement_leaves_other_accounts_alone(app: Application) -> laravel::Result<()> {
    app_settings::set_two_factor_requirement("admins").await?;

    app.get("/home").acting_as(&user().await?).await.assert_ok();
    app.get("/admin")
        .acting_as(&admin().await?)
        .await
        .assert_redirect_to("/settings/security");

    Ok(())
}

#[laravel::test]
async fn required_two_factor_can_not_be_turned_off(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;
    let confirmed = json!({ CONFIRMED_AT: laravel::now().timestamp().as_second() });
    app_settings::set_two_factor_requirement("all").await?;

    app.delete("/user/two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed)
        .header("accept", "application/json")
        .await
        .assert_status(422);
    assert!(
        User::find(user.id)
            .await?
            .expect("the user exists")
            .has_enabled_two_factor()
    );

    Ok(())
}
