mod env_mgmt;
mod handlers;

use crate::env_mgmt::SimilarityConfig;
use crate::handlers::{
    health, about,
    receive_clusters_input
};
use axum::{Router, routing::get, extract::DefaultBodyLimit, routing::post};
 
#[tokio::main]
async fn main() {
    let cfg: SimilarityConfig = SimilarityConfig::get_similarity_env().unwrap();
    let app = Router::new().route("/v1/health", get(health))
        .route("/about", get(about))
        .route("/v1/clusters", post(receive_clusters_input))
            .layer(DefaultBodyLimit::max(cfg.data_limit as usize * 1024 * 1024));
    let bindstr = format!("0.0.0.0:{}",cfg.port); 
    let listener = tokio::net::TcpListener::bind(&bindstr).await.unwrap();
    println!("Listening on http://localhost:{0}", cfg.port);
    axum::serve(listener, app).await.unwrap();
}
