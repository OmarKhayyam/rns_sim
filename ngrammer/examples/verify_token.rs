use ngrammer::auth::{KeySource, Verifier};
use ngrammer::config::AuthConfig;

#[tokio::main]
async fn main() {
    let cfg = AuthConfig::from_env().expect("auth settings");
    let verifier = Verifier::new(KeySource::remote(&cfg.jwks_url), &cfg.issuer, &cfg.audience);
    let token = std::env::var("TOKEN").expect("set TOKEN to an access token");

    match verifier.verify(&token).await {
        Ok(c) => println!(
            "VALID  client={:?} sub={} cluster:write={}",
            c.azp,
            c.sub,
            c.has_scope("cluster:write")
        ),
        Err(e) => println!("REJECTED  {e}"),
    }
}
