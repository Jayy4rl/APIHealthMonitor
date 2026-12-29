use axum::{Json, Router, routing::get, routing::post, http::StatusCode};
use jsonwebtoken::{DecodingKey, EncodingKey};
use sqlx::PgPool;
use serde::Deserialize;

use handlers::auth::{login, register};
use handlers::endpoints::{
    create_endpoint, delete_endpoint, get_endpoint_by_id, get_endpoints, update_endpoint,
};
use handlers::health_check::get_health_check_history;
use handlers::webhooks::{
    create_webhook, delete_webhook, get_webhook_by_id, get_webhooks, update_webhook,
};

use std::sync::Arc;


pub mod handlers;
pub mod middleware;
pub mod models;

#[derive(Deserialize)]
pub struct AuthRequest {
    email: String,
    password: String,
}
pub struct AppState {
   pub db: PgPool,
   pub encode_key: EncodingKey,
   pub decode_key: DecodingKey,
}

type ApiResult<T> = Result<T, (StatusCode, Json<serde_json::Value>)>;

pub fn router(state: Arc<AppState>) -> Router{


    Router::new()
        .route("/register", post(register))
        .route("/login", post(login))
        .route("/endpoints", post(create_endpoint).get(get_endpoints))
        .route(
            "/endpoints/{id}",
            get(get_endpoint_by_id)
                .put(update_endpoint)
                .delete(delete_endpoint),
        )
        .route("/endpoints/{id}/history", get(get_health_check_history))
        .route("/webhooks", post(create_webhook).get(get_webhooks))
        .route(
            "/webhooks/{id}",
            get(get_webhook_by_id)
                .put(update_webhook)
                .delete(delete_webhook),
        )
        .with_state(state)
    
}