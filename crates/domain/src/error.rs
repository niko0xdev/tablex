use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Standardized error taxonomy required across all drivers, transports, cloud providers, and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    AuthExpired,
    PermissionDenied,
    NetworkUnreachable,
    Dns,
    Tls,
    HostKey,
    HelperMissing,
    HelperFailed,
    Unsupported,
    Timeout,
    Cancelled,
    Conflict,
    DbError,
    TransactionUnknown,
    LocalStorage,
}

/// Safe, actionable application error suitable for UI display and structured logs.
#[derive(Debug, Clone, Error, Serialize, Deserialize)]
#[error("[{category:?}] {message} (correlation={correlation_id})")]
pub struct AppError {
    pub category: ErrorCategory,
    pub message: String,
    pub retryable: bool,
    pub correlation_id: Uuid,
    pub remediation: Option<String>,
    /// Sanitized provider/driver detail (never raw secrets or unredacted DSNs).
    pub detail: Option<String>,
    /// Optional engine SQLSTATE / numeric error code.
    pub error_code: Option<String>,
}

impl AppError {
    pub fn new(category: ErrorCategory, message: impl Into<String>) -> Self {
        let retryable = matches!(
            category,
            ErrorCategory::Timeout
                | ErrorCategory::NetworkUnreachable
                | ErrorCategory::Dns
                | ErrorCategory::AuthExpired
        );
        Self {
            category,
            message: message.into(),
            retryable,
            correlation_id: Uuid::new_v4(),
            remediation: None,
            detail: None,
            error_code: None,
        }
    }

    pub fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = Some(remediation.into());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn with_error_code(mut self, code: impl Into<String>) -> Self {
        self.error_code = Some(code.into());
        self
    }

    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCategory::Unsupported, message).with_retryable(false)
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::new(ErrorCategory::Cancelled, message).with_retryable(false)
    }

    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(ErrorCategory::PermissionDenied, message).with_retryable(false)
    }

    pub fn local_storage(message: impl Into<String>) -> Self {
        Self::new(ErrorCategory::LocalStorage, message).with_retryable(false)
    }
}

pub type AppResult<T> = Result<T, AppError>;
