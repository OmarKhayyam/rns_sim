use crate::limits::MAX_DOC_BYTES;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

pub enum ReadFailure {
    Denied(String),
    NotFound(String),
    TooLarge(String),
    NotText(String),
    Unavailable(String), // timeouts, throttling, outages: our side, not the request
}

#[derive(Serialize)]
struct UnreadableDocument {
    error: &'static str,
    reason: &'static str,
    path: String,
    message: String,
}

impl IntoResponse for ReadFailure {
    fn into_response(self) -> Response {
        let (status, reason, path, detail) = match self {
            ReadFailure::Denied(p) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "access_denied",
                p,
                "ngrammer's role was not allowed to read it".to_string(),
            ),
            ReadFailure::NotFound(p) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "not_found",
                p,
                "it does not exist".to_string(),
            ),
            ReadFailure::TooLarge(p) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "too_large",
                p,
                format!("it is larger than the {MAX_DOC_BYTES}-byte limit"),
            ),
            ReadFailure::NotText(p) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "not_text",
                p,
                "it is not UTF-8 text".to_string(),
            ),
            ReadFailure::Unavailable(p) => (
                StatusCode::BAD_GATEWAY,
                "storage_unavailable",
                p,
                "storage did not respond; please try again".to_string(),
            ),
        };
        let message = format!(
            "could not read {path}: {detail}. Processing stopped at this document; nothing was clustered."
        );
        let body = UnreadableDocument {
            error: "unreadable_document",
            reason,
            path,
            message,
        };
        (status, Json(body)).1.0.error.into_response()
    }
}
