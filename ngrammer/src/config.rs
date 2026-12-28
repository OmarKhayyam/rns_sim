use crate::error::SketchError;

#[derive(Clone, Debug)]
pub struct AuthConfig {
    pub issuer: String,
    pub jwks_url: String,
    pub audience: String,
}

impl AuthConfig {
    pub fn from_env() -> Result<Self, SketchError> {
        let req = |k: &str| {
            std::env::var(k).map_err(|_| SketchError::InvalidConfig(format!("{k} is not set")))
        };
        Ok(Self {
            issuer: req("AUTH_ISSUER")?,
            jwks_url: req("AUTH_JWKS_URL")?,
            audience: req("AUTH_AUDIENCE")?,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Config {
    window: u8,
    // For now, seeds, bands and slots will not be hardcoded
    similarity_threshold: f32,
}

impl Config {
    pub fn new(w: u8, st: f32) -> Self {
        Self {
            window: w,
            similarity_threshold: st,
        }
    }

    pub fn validate(&self) -> Result<(), SketchError> {
        if !(0.0..1.0).contains(&self.similarity_threshold) {
            return Err(SketchError::InvalidConfig(
                "threshold must be in [0, 1)".into(),
            ));
        }
        Ok(())
    }
    pub fn get_window(&self) -> u8 {
        self.window
    }

    pub fn get_threshold(&self) -> f32 {
        self.similarity_threshold
    }
}
