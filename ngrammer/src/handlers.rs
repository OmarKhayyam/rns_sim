use axum::response::Html;
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use ngrammer::{
    document::Doc, config::Config,
    similarity_computation_api::{ 
        ClusterResult, cluster_docs 
    }
};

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
    docs: Vec<InDocument>
}


#[derive(Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum Message {
    Clusters(ClusterResult),
    Info(String)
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

pub async fn receive_clusters_input(Json(req): Json<ClusterRequest>) -> (StatusCode, Json<ClusterResponse>) { 
    let cfg: Config = Config::new(req.window, req.threshold);
    let documents: Vec<Doc> = req.docs.into_iter().map(
                |doc| Doc::new(doc.payload, req.path_to_file, doc.id)
    ).collect();
    if let Ok(cr) = cluster_docs(&documents, cfg) {
         (StatusCode::OK, 
            Json(
                ClusterResponse {
                        message: Message::Clusters(cr),
                    }
            )
         )
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, 
         Json(
            ClusterResponse {
                message: Message::Info("Error: An internal error occurred. Duplicate documents could not be identified at this time. Please contact support.".into()),
            }
        ))
    }
}
