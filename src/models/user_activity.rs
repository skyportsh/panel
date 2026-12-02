//! The `user_activities` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::User;


#[model(table = "user_activities")]
pub struct UserActivity {
    pub id: i64,
    pub user_id: i64,
    pub action: String,
    pub context: Option<serde_json::Value>,
    pub method: String,
    pub path: String,
    pub route_name: Option<String>,
    pub status_code: Option<i64>,
    pub user_agent: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<User>,
}

#[factory(UserActivity)]
pub struct UserActivityFactory;

impl UserActivityFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<UserActivity> {
        let context = serde_json::json!({ "query": [], "full_url": fake.url() });
        create!(UserActivity {
            user: User::factory(),
            action: *fake.pick(&["Viewed profile settings", "Updated profile", "Visited home"]),
            route_name: *fake.pick(&["profile.edit", "profile.update", "home"]),
            method: *fake.pick(&["GET", "PATCH"]),
            path: *fake.pick(&["/settings/profile", "/home"]),
            status_code: *fake.pick(&[200_i64, 302]),
            user_agent: "Mozilla/5.0",
            context,
        })
    }
}
