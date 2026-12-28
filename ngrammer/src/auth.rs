use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    jwk::{Jwk, JwkSet},
};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};

/// The claims your API uses. Anything else in the token is ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub azp: Option<String>, // the client id, e.g. "pilot-client"
    #[serde(default)]
    pub scope: String, // space-separated, e.g. "cluster:write profile"
    pub exp: u64,
}

impl Claims {
    pub fn has_scope(&self, wanted: &str) -> bool {
        self.scope.split_whitespace().any(|s| s == wanted)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("token header is malformed or has no kid")]
    BadHeader,
    #[error("no signing key with kid {0}")]
    UnknownKey(String),
    #[error("could not fetch signing keys: {0}")]
    KeyFetch(String),
    #[error("token rejected: {0}")]
    Invalid(#[from] jsonwebtoken::errors::Error),
}

/// Where the public keys come from: fixed keys in tests, Keycloak's JWKS URL otherwise.
pub enum KeySource {
    Static(HashMap<String, DecodingKey>),
    Remote {
        url: String,
        http: reqwest::Client,
        cache: RwLock<JwkSet>,
        last_fetch: Mutex<Option<Instant>>,
    },
}

const MIN_REFETCH: Duration = Duration::from_secs(20);

impl KeySource {
    pub fn remote(url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none()) // never follow redirects for key fetches
            .timeout(Duration::from_secs(5))
            .build()
            .expect("build HTTP client");
        KeySource::Remote {
            url: url.into(),
            http,
            cache: RwLock::new(JwkSet { keys: vec![] }),
            last_fetch: Mutex::new(None),
        }
    }

    async fn key_for(&self, kid: &str) -> Result<DecodingKey, AuthError> {
        match self {
            KeySource::Static(keys) => keys
                .get(kid)
                .cloned()
                .ok_or_else(|| AuthError::UnknownKey(kid.to_string())),
            KeySource::Remote {
                url,
                http,
                cache,
                last_fetch,
            } => {
                if let Some(jwk) = cache.read().await.find(kid) {
                    return to_key(Some(jwk), kid);
                }
                // Unknown kid: the keys may have rotated. Refetch, but at most once per 30 s,
                // so tokens with made-up kids can't make us fetch on every request.
                {
                    let mut last = last_fetch.lock().await;
                    if last.is_some_and(|t| t.elapsed() < MIN_REFETCH) {
                        return Err(AuthError::UnknownKey(kid.to_string()));
                    }
                    *last = Some(Instant::now());
                }
                let fresh = fetch_jwks(http, url).await?;
                *cache.write().await = fresh;
                to_key(cache.read().await.find(kid), kid)
            }
        }
    }
}

fn to_key(jwk: Option<&Jwk>, kid: &str) -> Result<DecodingKey, AuthError> {
    let jwk = jwk.ok_or_else(|| AuthError::UnknownKey(kid.to_string()))?;
    Ok(DecodingKey::from_jwk(jwk)?)
}

/// Fetches the JWKS, keeping each key that parses. Keycloak also publishes
/// encryption keys; skipping keys one at a time stops one odd key from breaking the whole set.
async fn fetch_jwks(http: &reqwest::Client, url: &str) -> Result<JwkSet, AuthError> {
    let body: serde_json::Value = http
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| AuthError::KeyFetch(e.to_string()))?
        .json()
        .await
        .map_err(|e| AuthError::KeyFetch(e.to_string()))?;
    let keys = body["keys"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|k| serde_json::from_value::<Jwk>(k).ok())
        .collect();
    Ok(JwkSet { keys })
}

pub struct Verifier {
    keys: KeySource,
    validation: Validation,
}

impl Verifier {
    pub fn new(keys: KeySource, issuer: &str, audience: &str) -> Self {
        let mut v = Validation::new(Algorithm::RS256); // only RS256; anything else is rejected
        v.set_issuer(&[issuer]);
        v.set_audience(&[audience]);
        v.set_required_spec_claims(&["exp", "iss", "aud"]);
        Self {
            keys,
            validation: v,
        }
    }

    pub async fn verify(&self, token: &str) -> Result<Claims, AuthError> {
        let kid = decode_header(token)
            .map_err(|_| AuthError::BadHeader)?
            .kid
            .ok_or(AuthError::BadHeader)?;
        let key = self.keys.key_for(&kid).await?;
        Ok(decode::<Claims>(token, &key, &self.validation)?.claims)
    }
}
