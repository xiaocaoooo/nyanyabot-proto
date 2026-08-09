use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::pb;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    Forbidden,
    NotFound,
    InvalidParams,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Forbidden => "FORBIDDEN",
            Self::NotFound => "NOT_FOUND",
            Self::InvalidParams => "INVALID_PARAMS",
            Self::Internal => "INTERNAL",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "FORBIDDEN" => Self::Forbidden,
            "NOT_FOUND" => Self::NotFound,
            "INVALID_PARAMS" => Self::InvalidParams,
            _ => Self::Internal,
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<ErrorCode> for pb::ErrorCode {
    fn from(value: ErrorCode) -> Self {
        match value {
            ErrorCode::Forbidden => pb::ErrorCode::Forbidden,
            ErrorCode::NotFound => pb::ErrorCode::NotFound,
            ErrorCode::InvalidParams => pb::ErrorCode::InvalidParams,
            ErrorCode::Internal => pb::ErrorCode::Internal,
        }
    }
}

impl From<pb::ErrorCode> for ErrorCode {
    fn from(value: pb::ErrorCode) -> Self {
        match value {
            pb::ErrorCode::Forbidden => ErrorCode::Forbidden,
            pb::ErrorCode::NotFound => ErrorCode::NotFound,
            pb::ErrorCode::InvalidParams => ErrorCode::InvalidParams,
            pb::ErrorCode::Internal | pb::ErrorCode::Unspecified => ErrorCode::Internal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
#[error("{code}: {message}")]
pub struct StructuredError {
    pub code: ErrorCode,
    pub message: String,
}

impl StructuredError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into().trim().to_string(),
        }
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Forbidden, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidParams, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn from_anyhow(err: impl std::fmt::Display, fallback: ErrorCode) -> Self {
        Self::new(fallback, err.to_string())
    }

    pub fn to_pb(&self) -> pb::StructuredError {
        pb::StructuredError {
            code: pb::ErrorCode::from(self.code) as i32,
            message: self.message.clone(),
        }
    }

    pub fn from_pb(err: pb::StructuredError) -> Self {
        let code = pb::ErrorCode::try_from(err.code)
            .map(ErrorCode::from)
            .unwrap_or(ErrorCode::Internal);
        Self::new(code, err.message)
    }
}

impl From<pb::StructuredError> for StructuredError {
    fn from(value: pb::StructuredError) -> Self {
        Self::from_pb(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_code_roundtrip_strings() {
        assert_eq!(ErrorCode::from_str_loose("not_found"), ErrorCode::NotFound);
        assert_eq!(ErrorCode::Forbidden.as_str(), "FORBIDDEN");
        let err = StructuredError::not_found("missing");
        assert_eq!(err.code, ErrorCode::NotFound);
        assert!(err.to_string().contains("NOT_FOUND"));
    }
}
