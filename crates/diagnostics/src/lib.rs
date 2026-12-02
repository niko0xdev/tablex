//! Structured local logging, comprehensive secret redaction, and sanitized diagnostic reports.

use ds_domain::{AppError, AppResult, DiagnosticReport};
use regex::Regex;
use std::path::PathBuf;
use std::sync::OnceLock;
use tracing_appender::non_blocking::WorkerGuard;

pub const DEFAULT_BUNDLE_ID: &str = "dev.tablex.app";

struct RedactionRules {
    patterns: Vec<(Regex, &'static str)>,
}

fn rules() -> &'static RedactionRules {
    static RULES: OnceLock<RedactionRules> = OnceLock::new();
    RULES.get_or_init(|| {
        let specs: &[(&str, &str)] = &[
            // PEM private key blocks (multiline)
            (
                r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
                "[REDACTED_PRIVATE_KEY]",
            ),
            // URL / DSN credentials: scheme://user:secret@host
            (r"([a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@]+:)([^@\s]+)(@)", "${1}[REDACTED]${3}"),
            // Bearer / Basic auth headers
            (r"(?i)(authorization\s*[:=]\s*(?:bearer|basic)\s+)([^\s,;]+)", "${1}[REDACTED]"),
            (r"(?i)(bearer\s+)([A-Za-z0-9\-._~+/]+=*)", "${1}[REDACTED]"),
            // JWT tokens (3 base64url segments starting with eyJ)
            (r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b", "[REDACTED_JWT]"),
            // AWS access key IDs (AKIA / ASIA)
            (r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", "[REDACTED_AWS_KEY]"),
            // GitHub personal/OAuth/app tokens and common API key prefixes
            (r"\bgh[pousr]_[A-Za-z0-9_]{20,}\b", "[REDACTED_GITHUB_TOKEN]"),
            (r"\bsk-[A-Za-z0-9_-]{16,}\b", "[REDACTED_API_KEY]"),
            (r"\bAIza[0-9A-Za-z\-_]{30,}\b", "[REDACTED_GOOGLE_API_KEY]"),
            // Key-value secrets in connection strings, query params, JSON, or stderr
            (
                r#"(?i)((?:password|passwd|pwd|passphrase|secret_key|secret|private_key|client_secret|session_token|access_token|refresh_token|id_token|token|api_key|api-key|otp|x-amz-signature|x-amz-security-token|x-amz-credential)["']?\s*[:=]\s*["']?)([^\s&"',;}]+)"#,
                "${1}[REDACTED]",
            ),
        ];

        let patterns = specs
            .iter()
            .map(|(p, r)| (Regex::new(p).expect("valid redaction regex"), *r))
            .collect();
        RedactionRules { patterns }
    })
}

/// Redacts credentials, tokens, DSN passwords, AWS keys, JWTs, and private keys from any string.
pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for (re, replacement) in &rules().patterns {
        out = re.replace_all(&out, *replacement).into_owned();
    }
    out
}

/// Sanitizes an `AppError` in place so nested provider details never leak secrets.
pub fn sanitize_error(mut err: AppError) -> AppError {
    err.message = redact(&err.message);
    if let Some(detail) = err.detail {
        err.detail = Some(redact(&detail));
    }
    err
}

/// Resolves macOS-idiomatic log directory (`~/Library/Logs/<bundle-id>`).
pub fn logs_dir(bundle_id: &str) -> PathBuf {
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        #[cfg(target_os = "macos")]
        {
            return home.join("Library").join("Logs").join(bundle_id);
        }
        #[cfg(not(target_os = "macos"))]
        {
            return home
                .join(".local")
                .join("state")
                .join(bundle_id)
                .join("logs");
        }
    }
    std::env::temp_dir().join(bundle_id).join("logs")
}

/// Guard keeping the non-blocking rotating log writer alive.
pub struct LogGuard {
    _worker_guard: Option<WorkerGuard>,
    pub log_dir: PathBuf,
}

/// Initializes bounded daily-rotating local file logs with user-only permissions (`0700`).
pub fn init_logging(bundle_id: &str) -> AppResult<LogGuard> {
    let dir = logs_dir(bundle_id);
    std::fs::create_dir_all(&dir)
        .map_err(|e| AppError::local_storage(format!("Failed to create log directory: {e}")))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }

    let file_appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("tablex")
        .filename_suffix("log")
        .max_log_files(7)
        .build(&dir)
        .map_err(|e| AppError::local_storage(format!("Failed to initialize log appender: {e}")))?;

    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(non_blocking)
        .try_init();

    Ok(LogGuard {
        _worker_guard: Some(guard),
        log_dir: dir,
    })
}

/// Produces a redacted JSON diagnostic bundle suitable for explicit user export.
pub fn render_sanitized_report(report: &DiagnosticReport) -> AppResult<String> {
    let raw = serde_json::to_string_pretty(report).map_err(|e| {
        AppError::local_storage(format!("Failed to serialize diagnostic report: {e}"))
    })?;
    Ok(redact(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_dsns_tokens_keys_and_pem() {
        let sample = "failed connecting postgres://admin:Sup3rS3cret!@db.prod.internal:5432/app \
            with Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signature123 \
            AKIAIOSFODNN7EXAMPLE password=my_pw X-Amz-Signature=deadbeef1234";
        let clean = redact(sample);
        assert!(!clean.contains("Sup3rS3cret!"));
        assert!(!clean.contains("eyJhbGci"));
        assert!(!clean.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!clean.contains("my_pw"));
        assert!(!clean.contains("deadbeef1234"));
        assert!(clean.contains("postgres://admin:[REDACTED]@db.prod.internal:5432/app"));
    }

    #[test]
    fn redacts_private_key_blocks() {
        let pem = "err:\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc123\ndef456\n-----END OPENSSH PRIVATE KEY-----\ndone";
        let clean = redact(pem);
        assert!(!clean.contains("abc123"));
        assert!(clean.contains("[REDACTED_PRIVATE_KEY]"));
    }

    #[test]
    fn redacts_tokens_api_keys_otp_and_error_reports() {
        use chrono::Utc;
        use ds_domain::{DiagnosticStageKind, DiagnosticStageResult, ErrorCategory, StageOutcome};

        let sample = "ghp_0123456789abcdefghij1234567890 \
            sk-proj-abcdefghijklmnopqrstuvwxyz12 \
            AIzaSyDummyKeyValueForRedactionCheck12345 \
            api-key=\"topsecret\" otp=492817 passphrase='let-me-in' session_token:s3ss";
        let clean = redact(sample);
        assert!(!clean.contains("ghp_012345"));
        assert!(!clean.contains("sk-proj-"));
        assert!(!clean.contains("AIzaSyDummy"));
        assert!(!clean.contains("topsecret"));
        assert!(!clean.contains("492817"));
        assert!(!clean.contains("let-me-in"));
        assert!(!clean.contains("s3ss"));

        let err = sanitize_error(
            AppError::new(
                ErrorCategory::AuthExpired,
                "failed with token=tok123 and ghp_0123456789abcdefghij1234567890",
            )
            .with_detail("postgres://u:pw123@db.internal/app"),
        );
        assert!(!err.message.contains("tok123"));
        assert!(!err.message.contains("ghp_012345"));
        assert!(!err.detail.as_deref().unwrap().contains("pw123"));

        let report = DiagnosticReport {
            generated_at: Utc::now(),
            profile_name: "Prod".to_string(),
            engine: "Postgres".to_string(),
            transport_summary: "Direct".to_string(),
            stages: vec![DiagnosticStageResult {
                stage: DiagnosticStageKind::DatabaseAuth,
                title: "Auth".to_string(),
                outcome: StageOutcome::Failed,
                duration_ms: 5,
                summary: "secret_key=abcxyz123".to_string(),
                remediation: None,
            }],
            redacted_notes: vec![],
        };
        let rendered = render_sanitized_report(&report).unwrap();
        assert!(!rendered.contains("abcxyz123"));
        assert!(rendered.contains("secret_key=[REDACTED]"));
    }
}
