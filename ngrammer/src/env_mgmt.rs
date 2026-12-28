use std::env;
use std::error::Error;

pub struct SimilarityConfig {
    pub port: u32,
    pub data_limit: u8, //in MBs
    pub max_docs: u32,
    pub threshold: f32,
    pub loglevel: u8,
}

impl SimilarityConfig {
    pub fn get_similarity_env() -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            port: env::var("SIMILARITY_DETECTOR_PORT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8087_u32),
            // setting a hard and default limit of 10MB of data
            // for now.
            data_limit: env::var("SIMILARITY_DATA_LIMIT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(2_u8),
            max_docs: env::var("SIMILARITY_DOC_LIMIT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(100_u32),
            threshold: env::var("SIMILARITY_THRESHOLD")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.80_f32),
            // We will probably have an enum in the future, but for now:
            // 0 is INFO, 1 is WARNING and, 2 is ERROR. Defaults to INFO.
            loglevel: env::var("SIMILARITY_LOGLEVEL")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0_u8),
        })
    }
}
