use anyhow::Result;
use dotenvy::dotenv;

use monitor::handlers::scheduler::scheduler;
use jsonwebtoken::{DecodingKey, EncodingKey};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use std::env;
use std::sync::Arc;
use monitor::AppState;
use monitor::router;

async fn database_connection() -> Result<PgPool> {
    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL Must be set in .env");
    let connect = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await?;
    println!("Database connection successful");
    Ok(connect)
}

#[tokio::main]
async fn main() -> Result<()> {
         dotenv().ok();
    tracing_subscriber::fmt::init();
    let pool = database_connection().await?;
    let jwt_secret = env::var("JWT_SECRET").expect("JWT_SECRET must be set");
    let encode_key = EncodingKey::from_secret(jwt_secret.as_bytes());
    let decode_key = DecodingKey::from_secret(jwt_secret.as_bytes());
    let state = Arc::new(AppState {
        db: pool,
        encode_key: encode_key,
        decode_key: decode_key,
    });

        tokio::spawn(scheduler(state.clone()));
   let app = router(state);
    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await?;
    axum::serve(listener, app).await?;

    Ok(())
}

