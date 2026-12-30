use dotenvy::dotenv;
use monitor::database_connection;
use std::env;
use monitor::AppState;
use monitor::router;

#[tokio::test]
async fn empty_database_url_fails(){
    let database_url ="";
       let result = database_connection(database_url).await;
       assert!(result.is_err());

}

#[tokio::test]

async fn successful_database_connection(){
     dotenv().ok();
    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL Must be set in .env");
    let result = database_connection(&database_url).await;
    assert!(result.is_ok());
}