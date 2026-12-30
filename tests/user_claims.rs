use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use chrono::Utc;
use jsonwebtoken::{DecodingKey, EncodingKey, Header, encode};
use monitor::models::Claims;
use monitor::{AppState, router};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

const SECRET: &str = "secret-used-only-in-tests";
const ONE_HOUR: i64 = 3600;

const ENDPOINT_BODY: &str = r#"{"name":"changed","url":"https://changed.example"}"#;
const WEBHOOK_BODY: &str = r#"{"target_url":"https://changed.example"}"#;

fn app(pool: PgPool) -> Router {
    router(Arc::new(AppState {
        db: pool,
        encode_key: EncodingKey::from_secret(SECRET.as_bytes()),
        decode_key: DecodingKey::from_secret(SECRET.as_bytes()),
    }))
}

fn unused_pool() -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
        .unwrap()
}

fn token(user_id: i32, secret: &str, expires_in: i64) -> String {
    let claims = Claims {
        sub: user_id.to_string(),
        exp: (Utc::now().timestamp() + expires_in) as usize,
    };
    let key = EncodingKey::from_secret(secret.as_bytes());
    encode(&Header::default(), &claims, &key).unwrap()
}

async fn send(
    app: &Router,
    method: &str,
    path: &str,
    authorization: Option<&str>,
    body: &'static str,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("Content-Type", "application/json");
    if let Some(value) = authorization {
        request = request.header("Authorization", value);
    }
    let request = request.body(Body::from(body)).unwrap();

    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn add_user(pool: &PgPool, email: &str) -> i32 {
    sqlx::query_scalar("INSERT INTO users (email, password_hash) VALUES ($1, 'unused') RETURNING id")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn add_endpoint(pool: &PgPool, user_id: i32, name: &str) -> i32 {
    sqlx::query_scalar(
        "INSERT INTO endpoints (user_id, name, url) VALUES ($1, $2, 'https://a.example') RETURNING id",
    )
    .bind(user_id)
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn add_webhook(pool: &PgPool, user_id: i32) -> i32 {
    sqlx::query_scalar(
        "INSERT INTO webhook (user_id, target_url) VALUES ($1, 'https://a.example') RETURNING id",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn snapshot(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT row_to_json(e)::text FROM endpoints e
         UNION ALL
         SELECT row_to_json(w)::text FROM webhook w
         ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn untrusted_tokens_are_rejected_on_every_protected_route() {
    let user_a = 1;
    let user_b = 2;

    let real_b = token(user_b, SECRET, ONE_HOUR);
    let claims_a = token(user_a, "a-guess-at-the-secret", ONE_HOUR);
    let b: Vec<&str> = real_b.split('.').collect();
    let a: Vec<&str> = claims_a.split('.').collect();
    let edited = format!("Bearer {}.{}.{}", b[0], a[1], b[2]);

    let wrong_secret = format!("Bearer {claims_a}");
    let expired = format!("Bearer {}", token(user_a, SECRET, -ONE_HOUR));
    let no_bearer = token(user_a, SECRET, ONE_HOUR);

    let bad_tokens = [
        ("no token", None),
        ("nonsense token", Some("Bearer nonsense")),
        ("missing 'Bearer '", Some(no_bearer.as_str())),
        ("signed with wrong secret", Some(wrong_secret.as_str())),
        ("edited to name user A", Some(edited.as_str())),
        ("expired", Some(expired.as_str())),
    ];

    let routes = [
        ("GET", "/endpoints", ""),
        ("POST", "/endpoints", ENDPOINT_BODY),
        ("GET", "/endpoints/1", ""),
        ("PUT", "/endpoints/1", ENDPOINT_BODY),
        ("DELETE", "/endpoints/1", ""),
        ("GET", "/endpoints/1/history", ""),
        ("GET", "/webhooks", ""),
        ("POST", "/webhooks", WEBHOOK_BODY),
        ("GET", "/webhooks/1", ""),
        ("PUT", "/webhooks/1", WEBHOOK_BODY),
        ("DELETE", "/webhooks/1", ""),
    ];

    let app = app(unused_pool());
    for (reason, authorization) in bad_tokens {
        for (method, path, body) in routes {
            let (status, _) = send(&app, method, path, authorization, body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}: {reason}");
        }
    }
}

#[sqlx::test]
async fn user_b_cannot_touch_user_a_data(pool: PgPool) {
    let user_a = add_user(&pool, "a@example.com").await;
    let user_b = add_user(&pool, "b@example.com").await;
    let endpoint = format!("/endpoints/{}", add_endpoint(&pool, user_a, "A's API").await);
    let webhook = format!("/webhooks/{}", add_webhook(&pool, user_a).await);
    let before = snapshot(&pool).await;

    let app = app(pool.clone());
    let as_b = format!("Bearer {}", token(user_b, SECRET, ONE_HOUR));

    let attempts = [
        ("GET", &endpoint, ""),
        ("PUT", &endpoint, ENDPOINT_BODY),
        ("DELETE", &endpoint, ""),
        ("GET", &webhook, ""),
        ("PUT", &webhook, WEBHOOK_BODY),
        ("DELETE", &webhook, ""),
    ];
    for (method, path, body) in attempts {
        let (status, _) = send(&app, method, path, Some(&as_b), body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }

    assert_eq!(snapshot(&pool).await, before, "A's data changed");
}

#[sqlx::test]
async fn history_is_only_visible_to_the_owner(pool: PgPool) {
    let user_a = add_user(&pool, "a@example.com").await;
    let user_b = add_user(&pool, "b@example.com").await;
    let endpoint_id = add_endpoint(&pool, user_a, "A's API").await;
    sqlx::query("INSERT INTO health_check (endpoint_id, health_status) VALUES ($1, 'Healthy')")
        .bind(endpoint_id)
        .execute(&pool)
        .await
        .unwrap();

    let app = app(pool);
    let path = format!("/endpoints/{endpoint_id}/history");
    let as_a = format!("Bearer {}", token(user_a, SECRET, ONE_HOUR));
    let as_b = format!("Bearer {}", token(user_b, SECRET, ONE_HOUR));

    let (status, seen_by_a) = send(&app, "GET", &path, Some(&as_a), "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen_by_a.as_array().unwrap().len(), 1);

    let (_, seen_by_b) = send(&app, "GET", &path, Some(&as_b), "").await;
    let leaked = seen_by_b.as_array().is_some_and(|checks| !checks.is_empty());
    assert!(!leaked, "B saw A's history: {seen_by_b}");
}

#[sqlx::test]
async fn valid_token_lists_only_its_own_endpoints(pool: PgPool) {
    let user_a = add_user(&pool, "a@example.com").await;
    let user_b = add_user(&pool, "b@example.com").await;
    add_endpoint(&pool, user_a, "A's API").await;
    add_endpoint(&pool, user_b, "B's API").await;

    let as_a = format!("Bearer {}", token(user_a, SECRET, ONE_HOUR));
    let (status, body) = send(&app(pool), "GET", "/endpoints", Some(&as_a), "").await;

    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|endpoint| endpoint["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["A's API"]);
}
