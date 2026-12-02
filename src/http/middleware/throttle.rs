//! The PHP panel's named rate limiters for client routes (`AppServiceProvider::configureDefaults`).
//! Fortify's `login` and `two-factor` limiters live in their handlers.

use laravel::auth::Auth;
use laravel::http::middleware::Throttle;
use laravel::http::{Next, Request, Response, middleware};

use crate::models::User;

/// A client rate limiter: requests a minute, per user (or IP address for guests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientLimiter {
    /// `client-mutations`: 120 a minute, counting only unsafe methods.
    Mutations,
    /// `client-power`: 30 a minute.
    Power,
    /// `client-allocations`: 20 a minute.
    Allocations,
    /// `client-databases`: 10 a minute.
    Databases,
    /// `client-uploads`: 60 a minute.
    Uploads,
    /// `client-archives`: 10 a minute.
    Archives,
}

impl ClientLimiter {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mutations => "client-mutations",
            Self::Power => "client-power",
            Self::Allocations => "client-allocations",
            Self::Databases => "client-databases",
            Self::Uploads => "client-uploads",
            Self::Archives => "client-archives",
        }
    }

    pub const fn per_minute(self) -> u32 {
        match self {
            Self::Mutations => 120,
            Self::Power => 30,
            Self::Allocations => 20,
            Self::Uploads => 60,
            Self::Databases | Self::Archives => 10,
        }
    }
}

#[middleware]
pub async fn throttle_client(
    auth: Auth<User>,
    request: Request,
    next: Next,
    limiter: ClientLimiter,
) -> laravel::Result<Response> {
    if limiter == ClientLimiter::Mutations && matches!(request.method().as_str(), "GET" | "HEAD" | "OPTIONS" | "TRACE")
    {
        return Ok(next.run(request).await);
    }

    let key = match auth.user().await? {
        Some(user) => format!("{}:{}", limiter.name(), user.id),
        None => format!("{}:{}", limiter.name(), request.ip()),
    };

    Throttle::per_minute(limiter.per_minute())
        .bucket(limiter.name())
        .by(key)
        .handle(request, next)
        .await
}
