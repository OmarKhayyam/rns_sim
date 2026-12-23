// src/error.rs
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SketchError {
    #[error("no documents were given")]
    EmptyInput,

    #[error("duplicate document id: {0}")]
    DuplicateId(String),

    #[error("too many documents: {got} (limit {max})")]
    TooManyDocs { got: usize, max: usize },

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error(transparent)]
    Io(#[from] std::io::Error),    // lets `?` convert file-reading errors automatically
}
