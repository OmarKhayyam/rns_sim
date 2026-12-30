use crate::auth::Verifier;
use crate::auth_layer::require_auth;
use crate::env_mgmt::SimilarityConfig;
use crate::handlers::{about, health, receive_clusters_input};
use crate::storage::Storage;
use axum::{Router, extract::DefaultBodyLimit, middleware, routing::get, routing::post};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone)]
pub struct AppState {
    pub verifier: Arc<Verifier>,
    pub tenants: Arc<HashMap<String, String>>, // client id (azp) → tenant
    pub storage: Arc<Storage>,
}

pub fn app(state: AppState) -> Router {
    let cfg: SimilarityConfig = SimilarityConfig::get_similarity_env().unwrap();
    let protected = Router::new()
        .route(
            "/v1/clusters",
            post(receive_clusters_input)
                .layer(DefaultBodyLimit::max(cfg.data_limit as usize * 1024 * 1024)),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .route("/health", get(health))
        .route("/about", get(about))
        .merge(protected)
        .with_state(state)
}
