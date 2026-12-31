use crate::api_errors::reject;
use crate::{
    auth_layer::Caller,
    config::Config,
    document::Doc,
    limits::MAX_DOCS,
    request_types::{ClusterRequest, DocSource},
    s3_read::read_all,
    server::AppState,
    similarity_computation_api::{ClusterResult, SketchError, cluster_docs},
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;

static ABOUTSTR: &str = include_str!("./html/about.html");

#[derive(Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum Message {
    Clusters(ClusterResult),
    #[expect(
        dead_code,
        reason = "for non-cluster results such as batch-job status; not used yet"
    )]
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
    State(app): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(req): Json<ClusterRequest>,
) -> Result<(StatusCode, Json<ClusterResponse>), Response> {
    caller
        .require_scope("cluster:write")
        .map_err(IntoResponse::into_response)?;
    let cfg: Config = Config::new(req.window, req.threshold);
    cfg.validate().map_err(|e| {
        reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_config",
            e.to_string(),
        )
    })?;
    let count = match &req.source {
        DocSource::Inline { docs } => docs.len(),
        DocSource::Paths { docs } => docs.len(),
    };
    if count > MAX_DOCS {
        return Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "too_many_documents",
            format!("{count} documents sent; the limit is {MAX_DOCS}"),
        ));
    }

    tracing::info!(client = %caller.client_id, docs = count, "clustering request");
    let documents: Vec<Doc> = match req.source {
        DocSource::Inline { docs } => docs.into_iter()
            .map(|d| Doc::new(d.payload, false, d.id))
            .collect(),
        DocSource::Paths { docs } => read_all(&app.storage, &docs).await.inspect_err(|resp| tracing::warn!(client = %caller.client_id, error = %resp, "rejected: a document could not be read"))
            .map_err(IntoResponse::into_response)?,
    };
    // Cluster off the async threads, so other requests and /health keep being served.
    let result = tokio::task::spawn_blocking(move || cluster_docs(&documents, cfg))
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "clustering task failed");
            reject(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "clustering failed unexpectedly".to_string(),
            )
        })?;

    match result {
        Ok(cr) => Ok((
            StatusCode::OK,
            Json(ClusterResponse {
                message: Message::Clusters(cr),
            }),
        )),
        Err(e) => {
            tracing::error!(client = %caller.client_id, error = %e, "clustering failed");
            let (status, message) = match e {
                SketchError::EmptyInput
                | SketchError::TooManyDocs { .. }
                | SketchError::InvalidConfig(_) => {
                    (StatusCode::UNPROCESSABLE_ENTITY, e.to_string())
                }
                _ => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "clustering failed; please contact support".to_string(),
                ),
            };
            Err(reject(status, "clustering_failed", message))
        }
    }
}
