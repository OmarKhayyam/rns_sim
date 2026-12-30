use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, encode};
use ngrammer::auth::{KeySource, Verifier};
use ngrammer::server::{AppState, app};
use ngrammer::storage::Storage;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tower::ServiceExt; // for .oneshot()

const ISS: &str = "http://test-issuer/realms/neardup";
const AUD: &str = "http://localhost:8087";
const KID: &str = "test-key-1";
const PRIV: &[u8] = include_bytes!("fixtures/test_signing_key.pem");
const PUB: &[u8] = include_bytes!("fixtures/test_signing_key.pub.pem");

// ---------- helpers ----------

fn state() -> AppState {
    let keys = HashMap::from([(KID.to_string(), DecodingKey::from_rsa_pem(PUB).unwrap())]);
    let verifier = Verifier::new(KeySource::Static(keys), ISS, AUD);
    let tenants = HashMap::from([("pilot-client".to_string(), "pilot".to_string())]);
    AppState {
        verifier: Arc::new(verifier),
        tenants: Arc::new(tenants),
        storage: Arc::new(Storage::new("us-east-1".to_string())), //assumes us-east-1 for the tests
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn good_claims() -> Value {
    json!({ "iss": ISS, "aud": AUD, "iat": now(), "exp": now() + 300,
            "sub": "svc-1", "azp": "pilot-client", "scope": "cluster:write" })
}

fn with(mut c: Value, key: &str, v: Value) -> Value {
    c[key] = v;
    c
}
fn without(mut c: Value, key: &str) -> Value {
    c.as_object_mut().unwrap().remove(key);
    c
}

fn sign_with(claims: &Value, alg: Algorithm, kid: &str, key: &EncodingKey) -> String {
    let mut h = Header::new(alg);
    h.kid = Some(kid.to_string());
    encode(&h, claims, key).unwrap()
}

fn sign(claims: &Value) -> String {
    sign_with(
        claims,
        Algorithm::RS256,
        KID,
        &EncodingKey::from_rsa_pem(PRIV).unwrap(),
    )
}

fn test_docs_dir() -> std::path::PathBuf {
    match std::env::var("TEST_DOCS_DIR") {
        Ok(dir) => dir.into(), // override
        Err(_) => {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../test_data/minhash_test_docs")
        } // default
    }
}

fn request_body() -> String {
    let dir = test_docs_dir();
    let docs: Vec<Value> = ["01_lighthouse.txt", "02_lighthouse_formatting.txt"]
        .iter()
        .map(|f| {
            let path = dir.join(f);
            let payload = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("can't read test doc {}: {e}", path.display()));
            json!({ "id": f, "payload": payload })
        })
        .collect();
    json!({ "source": "inline", "threshold": 0.8, "window": 3, "docs": docs }).to_string()
}

/// Sends POST /v1/clusters through the router in memory; returns status, WWW-Authenticate, JSON body.
async fn post(token: Option<&str>) -> (StatusCode, Option<String>, Value) {
    let mut b = Request::post("/v1/clusters").header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let resp = app(state())
        .oneshot(b.body(Body::from(request_body())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let www = resp
        .headers()
        .get(header::WWW_AUTHENTICATE)
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::String(text));
    (status, www, json)
}

// ---------- tests ----------

#[tokio::test]
async fn health_needs_no_token() {
    let resp = app(state())
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn valid_token_with_scope_is_accepted() {
    let (status, _, body) = post(Some(&sign(&good_claims()))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["message"]["type"], "clusters");
}

#[tokio::test]
async fn missing_token_is_401_with_challenge() {
    let (status, www, body) = post(None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "missing_token");
    assert!(www.expect("WWW-Authenticate header").starts_with("Bearer"));
}

#[tokio::test]
async fn invalid_tokens_are_401() {
    let good = sign(&good_claims());
    let parts: Vec<&str> = good.split('.').collect();

    // A real signature glued onto a payload that asks for more: must fail the signature check.
    let other_payload = sign(&with(good_claims(), "scope", json!("cluster:write admin")));
    let tampered = format!(
        "{}.{}.{}",
        parts[0],
        other_payload.split('.').nth(1).unwrap(),
        parts[2]
    );

    let cases: Vec<(&str, String)> = vec![
        ("not a JWT", "hello".to_string()),
        (
            "expired",
            sign(&with(good_claims(), "exp", json!(now() - 3600))),
        ),
        (
            "wrong audience",
            sign(&with(good_claims(), "aud", json!("http://elsewhere"))),
        ),
        ("no audience", sign(&without(good_claims(), "aud"))),
        (
            "wrong issuer",
            sign(&with(good_claims(), "iss", json!("http://evil/realms/x"))),
        ),
        ("tampered payload", tampered),
        (
            "unknown kid",
            sign_with(
                &good_claims(),
                Algorithm::RS256,
                "other-key",
                &EncodingKey::from_rsa_pem(PRIV).unwrap(),
            ),
        ),
        (
            "HS256 instead of RS256",
            sign_with(
                &good_claims(),
                Algorithm::HS256,
                KID,
                &EncodingKey::from_secret(b"guessable").unwrap(),
            ),
        ),
    ];

    for (name, token) in cases {
        let (status, www, body) = post(Some(&token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "case '{name}': {body}");
        assert_eq!(body["error"], "invalid_token", "case '{name}'");
        assert!(www.is_some(), "case '{name}': missing WWW-Authenticate");
    }
}

#[tokio::test]
async fn valid_tokens_without_permission_are_403() {
    let cases = [
        (
            "no cluster:write scope",
            with(good_claims(), "scope", json!("profile email")),
            "insufficient_scope",
        ),
        (
            "client with no tenant",
            with(good_claims(), "azp", json!("stranger-client")),
            "unknown_client",
        ),
    ];
    for (name, claims, expected) in cases {
        let (status, _, body) = post(Some(&sign(&claims))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "case '{name}': {body}");
        assert_eq!(body["error"], expected, "case '{name}'");
    }
}
