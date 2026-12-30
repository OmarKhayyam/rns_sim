use serde::Deserialize;

// Shape of the incoming request
#[derive(Deserialize, Debug)]
pub struct InDocument {
    pub id: String,
    pub payload: String,
}

pub fn default_threshold() -> f32 {
    0.8
}
pub fn default_window() -> u8 {
    3
}

#[derive(Deserialize, Debug)]
pub struct ClusterRequest {
    #[serde(default = "default_threshold")]
    pub threshold: f32,
    #[serde(default = "default_window")]
    pub window: u8,
    #[serde(flatten)]
    pub source: DocSource,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum DocSource {
    Inline { docs: Vec<InlineDoc> },
    Paths { docs: Vec<PathDoc> },
}

#[derive(Deserialize, Debug)]
pub struct InlineDoc {
    pub id: String,
    pub payload: String,
}

#[derive(Deserialize, Debug)]
pub struct PathDoc {
    pub id: Option<String>,
    pub path: String,
}

impl PathDoc {
    pub fn effective_id(&self) -> String {
        self.id.clone().unwrap_or_else(|| id_from_key(&self.path))
    }
}

pub fn id_from_key(path: &str) -> String {
    match path
        .strip_prefix("s3://")
        .and_then(|rest| rest.split_once('/'))
    {
        Some((_bucket, key)) => key.to_string(),
        None => path.to_string(),
    }
}
