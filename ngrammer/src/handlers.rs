use crate::{
    auth_layer::Caller,
    config::Config,
    document::Doc,
    similarity_computation_api::{ClusterResult, cluster_docs},
};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

static ABOUTSTR: &str = include_str!("./html/about.html");

// Shape of the incoming request
#[derive(Deserialize, Debug)]
struct InDocument {
    pub id: String,
    pub payload: String,
}

#[derive(Deserialize, Debug)]
pub struct ClusterRequest {
    threshold: f32,
    path_to_file: bool,
    window: u8,
    docs: Vec<InDocument>,
}

#[derive(Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum Message {
    Clusters(ClusterResult),
    Info(String),
}

#[derive(Serialize)]
pub struct ClusterResponse {
    message: Message,
}

pub async fn health() -> (StatusCode, &'static str) {
    (StatusCode::OK, "OK")
}
pub async fn about() -> Html<&'static str> {
    axum::response::Html(ABOUTSTR)
}

pub async fn receive_clusters_input(
    Extension(caller): Extension<Caller>,
    Json(req): Json<ClusterRequest>,
) -> Result<(StatusCode, Json<ClusterResponse>), Response> {
    caller
        .require_scope("cluster:write")
        .map_err(IntoResponse::into_response)?;
    tracing::info!(client = %caller.client_id, docs = req.docs.len(), "clustering");
    let cfg: Config = Config::new(req.window, req.threshold);
    let documents: Vec<Doc> = req
        .docs
        .into_iter()
        .map(|doc| Doc::new(doc.payload, req.path_to_file, doc.id))
        .collect();
    if let Ok(cr) = cluster_docs(&documents, cfg) {
        Ok((
            StatusCode::OK,
            Json(ClusterResponse {
                message: Message::Clusters(cr),
            }),
        ))
    } else {
        Err((StatusCode::INTERNAL_SERVER_ERROR,
         Json(
            ClusterResponse {
                message: Message::Info("Error: An internal error occurred. Duplicate documents could not be identified at this time. Please contact support.".into()),
            }
        )).into_response())
    }
}
