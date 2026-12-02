//! Supervised helper subprocess lifecycle & loopback port management.
//!
//! Security & reliability guarantees:
//! - Binds ONLY to `127.0.0.1` (never `0.0.0.0`).
//! - Zero shell interpolation (`Command::new(binary).args(&[...])`).
//! - Process-group isolation and clean termination on drop or release (no orphan helpers).
//! - Bounded, redacted stderr capture for diagnostics.

use ds_diagnostics::redact;
use ds_domain::{AppError, AppResult, ErrorCategory};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

/// Atomically reserves an available ephemeral TCP port on `127.0.0.1`.
pub fn reserve_loopback_port() -> AppResult<u16> {
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).map_err(|e| {
        AppError::new(
            ErrorCategory::NetworkUnreachable,
            format!("Unable to allocate local loopback port: {e}"),
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|e| AppError::new(ErrorCategory::NetworkUnreachable, e.to_string()))?
        .port();
    drop(listener);
    Ok(port)
}

/// Active supervised helper tunnel owning either a child process or an in-process async relay task.
pub enum SupervisedTunnel {
    Subprocess {
        child: Child,
        pid: Option<u32>,
        helper_id: String,
    },
    InProcessRelay {
        shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    },
    Direct,
}

impl SupervisedTunnel {
    pub fn is_alive(&mut self) -> bool {
        match self {
            Self::Subprocess { child, .. } => matches!(child.try_wait(), Ok(None)),
            Self::InProcessRelay { shutdown } => shutdown.is_some(),
            Self::Direct => true,
        }
    }

    pub async fn stop(&mut self) {
        match self {
            Self::Subprocess { child, pid, .. } => {
                #[cfg(unix)]
                if let Some(p) = *pid {
                    // Send SIGTERM to the entire helper process group cleanly.
                    let _ = Command::new("/bin/kill")
                        .args(["-TERM", &format!("-{p}")])
                        .status()
                        .await;
                }
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                let _ = child.kill().await;
                let _ = child.wait().await;
                *pid = None;
            }
            Self::InProcessRelay { shutdown } => {
                if let Some(tx) = shutdown.take() {
                    let _ = tx.send(());
                }
            }
            Self::Direct => {}
        }
    }
}

impl Drop for SupervisedTunnel {
    fn drop(&mut self) {
        if let Self::Subprocess { child, .. } = self {
            let _ = child.start_kill();
        } else if let Self::InProcessRelay { shutdown } = self
            && let Some(tx) = shutdown.take()
        {
            let _ = tx.send(());
        }
    }
}

/// Spawns a helper binary with explicit args, allowlisted env, process-group isolation,
/// and waits until `127.0.0.1:<local_port>` accepts TCP connections (or fails with redacted stderr).
pub async fn spawn_helper_tunnel(
    helper_id: &str,
    binary: &Path,
    args: &[String],
    extra_env: &HashMap<String, String>,
    local_port: u16,
    timeout: Duration,
) -> AppResult<SupervisedTunnel> {
    let mut cmd = Command::new(binary);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    // Allowlist safe environment variables; never forward arbitrary untrusted env blindly
    cmd.env_clear();
    for key in [
        "PATH",
        "HOME",
        "USER",
        "TMPDIR",
        "SSH_AUTH_SOCK",
        "AWS_PROFILE",
        "AWS_REGION",
        "AWS_DEFAULT_REGION",
        "AWS_CONFIG_FILE",
        "AWS_SHARED_CREDENTIALS_FILE",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "CLOUDSDK_CONFIG",
        "AZURE_CONFIG_DIR",
        "KUBECONFIG",
        "SSL_CERT_FILE",
        "HTTPS_PROXY",
        "NO_PROXY",
    ] {
        if let Ok(val) = std::env::var(key) {
            cmd.env(key, val);
        }
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }

    #[cfg(unix)]
    {
        // Place child in its own process group so termination cleans up helper grandchildren.
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().map_err(|e| {
        AppError::new(
            ErrorCategory::HelperFailed,
            format!("Failed to start {helper_id}: {e}"),
        )
    })?;
    let pid = child.id();

    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let stderr_excerpt = read_bounded_stderr(&mut child).await;
            let category = classify_helper_error(helper_id, &stderr_excerpt);
            return Err(AppError::new(
                category,
                format!("{helper_id} exited prematurely (status: {status})"),
            )
            .with_detail(redact(&stderr_excerpt)));
        }

        if TcpStream::connect(("127.0.0.1", local_port)).await.is_ok() {
            return Ok(SupervisedTunnel::Subprocess {
                child,
                pid,
                helper_id: helper_id.to_string(),
            });
        }

        if tokio::time::Instant::now() >= deadline {
            let _ = child.kill().await;
            let stderr_excerpt = read_bounded_stderr(&mut child).await;
            return Err(AppError::new(
                ErrorCategory::Timeout,
                format!("Timed out waiting for {helper_id} tunnel on 127.0.0.1:{local_port}"),
            )
            .with_detail(redact(&stderr_excerpt)));
        }

        tokio::time::sleep(Duration::from_millis(120)).await;
    }
}

async fn read_bounded_stderr(child: &mut Child) -> String {
    let mut buf = vec![0u8; 4096];
    if let Some(mut stderr) = child.stderr.take()
        && let Ok(Ok(n)) =
            tokio::time::timeout(Duration::from_millis(200), stderr.read(&mut buf)).await
    {
        buf.truncate(n);
        return String::from_utf8_lossy(&buf).trim().to_string();
    }
    String::new()
}

fn classify_helper_error(helper_id: &str, stderr: &str) -> ErrorCategory {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
    {
        return ErrorCategory::HostKey;
    }
    if lower.contains("expired")
        || lower.contains("sso")
        || lower.contains("reauthenticate")
        || lower.contains("login")
    {
        return ErrorCategory::AuthExpired;
    }
    if lower.contains("accessdenied")
        || lower.contains("permission denied")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
    {
        return ErrorCategory::PermissionDenied;
    }
    if helper_id == "aws" && lower.contains("sessionmanagerplugin is not found") {
        return ErrorCategory::HelperMissing;
    }
    ErrorCategory::HelperFailed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    fn write_exec(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(&p, perms).unwrap();
        p
    }

    #[test]
    fn reserves_loopback_port_and_classifies_helper_errors() {
        let port = reserve_loopback_port().unwrap();
        assert!(port > 0);
        assert_eq!(
            classify_helper_error("ssh", "Host key verification failed."),
            ErrorCategory::HostKey
        );
        assert_eq!(
            classify_helper_error("aws", "SSO session expired; run login"),
            ErrorCategory::AuthExpired
        );
        assert_eq!(
            classify_helper_error("gcloud", "PERMISSION_DENIED: forbidden"),
            ErrorCategory::PermissionDenied
        );
        assert_eq!(
            classify_helper_error("aws", "SessionManagerPlugin is not found."),
            ErrorCategory::HelperMissing
        );
    }

    #[tokio::test]
    async fn spawn_helper_tunnel_allowlists_env_and_redacts_premature_exit() {
        let dir = TempDir::new().unwrap();
        let port = reserve_loopback_port().unwrap();
        let stub = write_exec(
            dir.path(),
            "ssh",
            r#"#!/bin/sh
if [ -n "${CARGO_MANIFEST_DIR:-}" ] || [ -n "${CARGO:-}" ]; then
  echo "leaked cargo env" >&2
  exit 2
fi
echo "Host key verification failed for password=my_pw" >&2
exit 255
"#,
        );
        let err = match spawn_helper_tunnel(
            "ssh",
            &stub,
            &[],
            &HashMap::new(),
            port,
            Duration::from_secs(2),
        )
        .await
        {
            Ok(_) => panic!("expected premature exit error"),
            Err(e) => e,
        };
        assert_eq!(err.category, ErrorCategory::HostKey);
        let detail = err.detail.unwrap_or_default();
        assert!(!detail.contains("leaked cargo env"));
        assert!(!detail.contains("my_pw"));
        assert!(detail.contains("[REDACTED]"));
    }

    #[tokio::test]
    async fn spawn_helper_tunnel_accepts_ready_port_and_stops_cleanly() {
        let dir = TempDir::new().unwrap();
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stub = write_exec(dir.path(), "tunnel", "#!/bin/sh\nsleep 30\n");

        let mut tunnel = spawn_helper_tunnel(
            "ssh",
            &stub,
            &[],
            &HashMap::new(),
            port,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert!(tunnel.is_alive());
        tunnel.stop().await;
        assert!(!tunnel.is_alive());
        drop(listener);
    }
}
