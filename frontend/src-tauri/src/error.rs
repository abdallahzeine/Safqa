use serde::Serialize;
use std::{collections::BTreeMap, fmt};

pub type Result<T> = std::result::Result<T, ApiError>;

#[derive(Debug, Clone, Serialize)]
pub struct ApiError {
    pub code: &'static str,
    pub message: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl ApiError {
    pub fn new(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message,
            fields: None,
            details: None,
        }
    }

    pub fn validation(field: &str, message: &str) -> Self {
        let mut error = Self::new("validation", "Check the supplied values.");
        error.fields = Some(BTreeMap::from([(field.into(), vec![message.into()])]));
        error
    }

    pub fn internal() -> Self {
        Self::new("internal", "The operation could not be completed.")
    }

    pub fn not_implemented() -> Self {
        Self::new(
            "not_implemented",
            "This command is not implemented in this build.",
        )
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<rusqlite::Error> for ApiError {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode;
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
                Self::new("database_busy", "Storage is busy. Retry the same request.")
            }
            Some(ErrorCode::DiskFull) => Self::new("storage_full", "Storage is full."),
            _ => Self::new("storage_error", "Storage is unavailable."),
        }
    }
}

impl From<std::io::Error> for ApiError {
    fn from(_: std::io::Error) -> Self {
        Self::new("storage_error", "Storage is unavailable.")
    }
}
