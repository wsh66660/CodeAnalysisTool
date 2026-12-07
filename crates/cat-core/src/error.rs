//! 统一错误类型。

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CatError {
    #[error("source file not found: {0}")]
    SourceNotFound(String),

    #[error("invalid revision: project {project} has no index for revision {revision}")]
    RevisionMismatch { project: String, revision: String },

    #[error("parse error in {file}: {message}")]
    Parse { file: String, message: String },

    #[error("storage error: {0}")]
    Storage(String),

    #[error("remote source provider error: {0}")]
    Remote(String),

    #[error("source fetch budget exceeded: {0}")]
    BudgetExceeded(String),

    #[error("config error: {0}")]
    Config(String),

    #[error("json error: {0}")]
    Json(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type CatResult<T> = Result<T, CatError>;
