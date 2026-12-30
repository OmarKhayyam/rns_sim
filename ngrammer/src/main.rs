use ngrammer::auth::{KeySource, Verifier};
use ngrammer::config::AuthConfig;
use ngrammer::env_mgmt::SimilarityConfig;
use ngrammer::server::{AppState, app};
use ngrammer::storage::Storage;
use std::{collections::HashMap, sync::Arc};

#[tokio::main]
async fn main() {
    let cfg: SimilarityConfig = SimilarityConfig::get_similarity_env().unwrap();
    tracing_subscriber::fmt().init();
    let auth = AuthConfig::from_env().expect("auth settings");
    let verifier = Verifier::new(
        KeySource::remote(&auth.jwks_url),
        &auth.issuer,
        &auth.audience,
    );
    let tenants = HashMap::from([("pilot-client".to_string(), "pilot".to_string())]);
    let region = std::env::var("AWS_REGION").expect("set AWS_REGION, e.g. ap-south-1");
    let state = AppState {
        verifier: Arc::new(verifier),
        tenants: Arc::new(tenants),
        storage: Arc::new(Storage::new(region)),
    };

    let bindstr = format!("0.0.0.0:{}", cfg.port);
    let listener = tokio::net::TcpListener::bind(&bindstr).await.unwrap();
    println!("Listening on http://localhost:{0}", cfg.port);
    axum::serve(listener, app(state)).await.unwrap();
}
