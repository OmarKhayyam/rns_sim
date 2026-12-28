use crate::auth::{AuthError, Claims};
use crate::server::AppState;
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::time::Instant;

/// Who is calling: attached to every authenticated request.
#[derive(Clone, Debug)]
pub struct Caller {
    pub client_id: String,
    pub tenant: String,
    pub claims: Claims,
}

impl Caller {
    pub fn require_scope(&self, scope: &'static str) -> Result<(), AuthRejection> {
        if self.claims.has_scope(scope) {
            Ok(())
        } else {
            Err(AuthRejection::InsufficientScope(scope))
        }
    }
}

#[derive(Debug)]
pub enum AuthRejection {
    MissingToken,
    InvalidToken,
    UnknownClient,
    InsufficientScope(&'static str),
    Unavailable, // couldn't fetch the signing keys
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
    message: String,
}

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        let (status, code, message, challenge) = match self {
            AuthRejection::MissingToken => (
                StatusCode::UNAUTHORIZED,
                "missing_token",
                "an access token is required".to_string(),
                Some(r#"Bearer realm="neardup""#.to_string()),
            ),
            AuthRejection::InvalidToken => (
                StatusCode::UNAUTHORIZED,
                "invalid_token",
                "the access token is invalid or expired".to_string(),
                Some(r#"Bearer realm="neardup", error="invalid_token""#.to_string()),
            ),
            AuthRejection::UnknownClient => (
                StatusCode::FORBIDDEN,
                "unknown_client",
                "this client is not registered for the API".to_string(),
                None,
            ),
            AuthRejection::InsufficientScope(s) => (
                StatusCode::FORBIDDEN,
                "insufficient_scope",
                format!("this request needs the {s} scope"),
                Some(format!(
                    r#"Bearer realm="neardup", error="insufficient_scope", scope="{s}""#
                )),
            ),
            AuthRejection::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "auth_unavailable",
                "authentication is temporarily unavailable".to_string(),
                None,
            ),
        };
        let mut resp = (
            status,
            Json(ErrorBody {
                error: code,
                message,
            }),
        )
            .into_response();
        if let Some(v) = challenge.and_then(|c| HeaderValue::from_str(&c).ok()) {
            resp.headers_mut().insert(header::WWW_AUTHENTICATE, v);
        }
        resp
    }
}

// Middleware

pub async fn require_auth(
    State(app): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, AuthRejection> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();

    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or_else(|| {
            tracing::warn!(%method, %path, "rejected: no bearer token");
            AuthRejection::MissingToken
        })?;

    let claims = app.verifier.verify(token).await.map_err(|e| {
        tracing::warn!(%method, %path, reason = %e, "rejected: token failed verification");
        match e {
            AuthError::KeyFetch(_) => AuthRejection::Unavailable, // our problem, not the caller's
            _ => AuthRejection::InvalidToken,
        }
    })?;

    let client_id = claims.azp.clone().unwrap_or_default();
    let tenant = app.tenants.get(&client_id).cloned().ok_or_else(|| {
        tracing::warn!(%method, %path, client = %client_id, "rejected: client has no tenant");
        AuthRejection::UnknownClient
    })?;

    tracing::info!(client = %client_id, %tenant, %method, %path, "request received");
    req.extensions_mut().insert(Caller {
        client_id: client_id.clone(),
        tenant: tenant.clone(),
        claims,
    });

    let start = Instant::now();
    let resp = next.run(req).await;
    tracing::info!(client = %client_id, %tenant, status = resp.status().as_u16(),
                   elapsed_ms = start.elapsed().as_millis() as u64, "request finished");
    Ok(resp)
}
