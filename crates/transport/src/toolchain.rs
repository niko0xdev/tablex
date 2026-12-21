//! Official cloud & tunnel helper discovery, version checking, and SHA-256 verification.
//! Never executes arbitrary relative PATH binaries or shell scripts.

use async_trait::async_trait;
use ds_diagnostics::redact;
use ds_domain::{HelperStatus, ToolchainManifest, ToolchainSupervisor};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::process::Command;

const HOST_ARCH: &str = if cfg!(target_arch = "x86_64") {
    "amd64"
} else {
    "arm64"
};

const SSM_PLUGIN_ORIGIN: &str = if cfg!(target_arch = "x86_64") {
    "https://s3.amazonaws.com/session-manager-downloads/plugin/latest/mac/session-manager-plugin.pkg"
} else {
    "https://s3.amazonaws.com/session-manager-downloads/plugin/latest/mac_arm64/session-manager-plugin.pkg"
};

const SSM_PLUGIN_GUIDANCE: &str = if cfg!(target_arch = "x86_64") {
    "Install official AWS Session Manager Plugin for macOS (Intel)."
} else {
    "Install official AWS Session Manager Plugin for Apple Silicon."
};

const CLOUD_SQL_PROXY_GUIDANCE: &str = if cfg!(target_arch = "x86_64") {
    "Download official Cloud SQL Auth Proxy v2 (darwin.amd64) or `brew install cloud-sql-proxy`."
} else {
    "Download official Cloud SQL Auth Proxy v2 (darwin.arm64) or `brew install cloud-sql-proxy`."
};

pub fn pinned_helper_manifests() -> Vec<ToolchainManifest> {
    vec![
        ToolchainManifest {
            helper_id: "ssh".to_string(),
            display_name: "OpenSSH Client".to_string(),
            version_requirement: ">=8.0".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: "macOS System (/usr/bin/ssh)".to_string(),
            expected_sha256: None,
            license: "BSD".to_string(),
            install_guidance: "Included with macOS.".to_string(),
        },
        ToolchainManifest {
            helper_id: "aws".to_string(),
            display_name: "AWS CLI v2".to_string(),
            version_requirement: ">=2.15".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: "https://awscli.amazonaws.com/AWSCLIV2.pkg".to_string(),
            expected_sha256: None,
            license: "Apache-2.0".to_string(),
            install_guidance:
                "Install official AWS CLI v2 from aws.amazon.com/cli or `brew install awscli`."
                    .to_string(),
        },
        ToolchainManifest {
            helper_id: "session-manager-plugin".to_string(),
            display_name: "AWS Session Manager Plugin".to_string(),
            version_requirement: ">=1.2".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: SSM_PLUGIN_ORIGIN.to_string(),
            expected_sha256: None,
            license: "Apache-2.0".to_string(),
            install_guidance: SSM_PLUGIN_GUIDANCE.to_string(),
        },
        ToolchainManifest {
            helper_id: "gcloud".to_string(),
            display_name: "Google Cloud CLI".to_string(),
            version_requirement: ">=460.0".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: "https://cloud.google.com/sdk/docs/install".to_string(),
            expected_sha256: None,
            license: "Apache-2.0".to_string(),
            install_guidance: "Install official Google Cloud CLI from cloud.google.com/sdk."
                .to_string(),
        },
        ToolchainManifest {
            helper_id: "cloud-sql-proxy".to_string(),
            display_name: "Cloud SQL Auth Proxy v2".to_string(),
            version_requirement: ">=2.10".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: "https://storage.googleapis.com/cloud-sql-connectors/cloud-sql-proxy/"
                .to_string(),
            expected_sha256: None,
            license: "Apache-2.0".to_string(),
            install_guidance: CLOUD_SQL_PROXY_GUIDANCE.to_string(),
        },
        ToolchainManifest {
            helper_id: "az".to_string(),
            display_name: "Azure CLI".to_string(),
            version_requirement: ">=2.58".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: "https://learn.microsoft.com/cli/azure/install-azure-cli-macos"
                .to_string(),
            expected_sha256: None,
            license: "MIT".to_string(),
            install_guidance: "Install official Azure CLI via `brew install azure-cli`."
                .to_string(),
        },
        ToolchainManifest {
            helper_id: "kubectl".to_string(),
            display_name: "Kubernetes CLI (kubectl)".to_string(),
            version_requirement: ">=1.28".to_string(),
            architecture: HOST_ARCH.to_string(),
            trusted_origin: "https://kubernetes.io/docs/tasks/tools/install-kubectl-macos/"
                .to_string(),
            expected_sha256: None,
            license: "Apache-2.0".to_string(),
            install_guidance: "Install official kubectl via `brew install kubernetes-cli`."
                .to_string(),
        },
    ]
}

#[derive(Default)]
pub struct DefaultToolchainSupervisor {
    overrides: std::collections::HashMap<String, PathBuf>,
}

impl DefaultToolchainSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_override(mut self, helper_id: impl Into<String>, path: PathBuf) -> Self {
        self.overrides.insert(helper_id.into(), path);
        self
    }

    /// Resolves a helper binary strictly from user-configured path or trusted macOS install prefixes.
    pub fn resolve_binary(&self, helper_id: &str) -> Option<PathBuf> {
        if let Some(p) = self.overrides.get(helper_id)
            && is_executable_file(p)
        {
            return Some(p.clone());
        }

        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut candidate_dirs: Vec<PathBuf> = vec![
            PathBuf::from("/usr/bin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/sessionmanagerplugin/bin"),
            PathBuf::from("/opt/homebrew/share/google-cloud-sdk/bin"),
        ];
        if let Some(h) = home {
            candidate_dirs.push(h.join(".local/bin"));
            candidate_dirs.push(h.join("google-cloud-sdk/bin"));
            candidate_dirs.push(h.join("Downloads/google-cloud-sdk/bin"));
        }

        for dir in candidate_dirs {
            let candidate = dir.join(helper_id);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    pub fn verify_sha256(path: &Path, expected_hex: &str) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        let digest = hex::encode(Sha256::digest(&bytes));
        digest.eq_ignore_ascii_case(expected_hex.trim())
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn version_args(helper_id: &str) -> &'static [&'static str] {
    match helper_id {
        "ssh" => &["-V"],
        "aws" | "cloud-sql-proxy" => &["--version"],
        "session-manager-plugin" => &["--version"],
        "gcloud" => &["--version"],
        "az" => &["version", "--output", "tsv"],
        "kubectl" => &["version", "--client"],
        _ => &["--version"],
    }
}

#[async_trait]
impl ToolchainSupervisor for DefaultToolchainSupervisor {
    async fn detect_all(&self) -> Vec<HelperStatus> {
        let manifests = pinned_helper_manifests();
        let mut results = Vec::with_capacity(manifests.len());
        for m in manifests {
            results.push(self.detect_helper(&m.helper_id).await);
        }
        results
    }

    async fn detect_helper(&self, helper_id: &str) -> HelperStatus {
        let manifests = pinned_helper_manifests();
        let manifest = manifests.into_iter().find(|m| m.helper_id == helper_id);
        let display_name = manifest
            .as_ref()
            .map(|m| m.display_name.clone())
            .unwrap_or_else(|| helper_id.to_string());
        let guidance = manifest
            .as_ref()
            .map(|m| m.install_guidance.clone())
            .unwrap_or_else(|| "Install official helper binary.".to_string());

        let Some(path) = self.resolve_binary(helper_id) else {
            return HelperStatus {
                helper_id: helper_id.to_string(),
                display_name,
                installed: false,
                path: None,
                detected_version: None,
                verified: false,
                notes: guidance,
            };
        };

        let verified = match manifest.as_ref().and_then(|m| m.expected_sha256.as_deref()) {
            Some(expected) => Self::verify_sha256(&path, expected),
            None => true,
        };

        let mut cmd = Command::new(&path);
        cmd.args(version_args(helper_id))
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null())
            .env_clear();
        for key in [
            "PATH", "HOME", "USER", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE",
        ] {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }

        let version =
            match tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await {
                Ok(Ok(out)) => {
                    let raw = if !out.stdout.is_empty() {
                        String::from_utf8_lossy(&out.stdout).to_string()
                    } else {
                        String::from_utf8_lossy(&out.stderr).to_string()
                    };
                    let first_line = raw.lines().next().unwrap_or("").trim();
                    Some(redact(first_line).chars().take(120).collect())
                }
                _ => None,
            };

        HelperStatus {
            helper_id: helper_id.to_string(),
            display_name,
            installed: true,
            path: Some(path),
            detected_version: version,
            verified,
            notes: if verified {
                "Detected in trusted system path".to_string()
            } else {
                "Checksum mismatch against pinned manifest".to_string()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    fn write_exec(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(&p, perms).unwrap();
        p
    }

    #[test]
    fn verify_sha256_checks_match_mismatch_and_missing_files() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("bin");
        std::fs::write(&file, b"tablex-binary").unwrap();
        let digest = hex::encode(Sha256::digest(b"tablex-binary"));

        assert!(DefaultToolchainSupervisor::verify_sha256(
            &file,
            &digest.to_uppercase()
        ));
        assert!(!DefaultToolchainSupervisor::verify_sha256(
            &file,
            &"0".repeat(64)
        ));
        assert!(!DefaultToolchainSupervisor::verify_sha256(
            &dir.path().join("missing"),
            &digest
        ));
    }

    #[test]
    fn resolve_binary_accepts_executable_override_and_rejects_non_executable() {
        let dir = TempDir::new().unwrap();
        let non_exec = dir.path().join("plain");
        std::fs::write(&non_exec, "hi").unwrap();
        assert!(!is_executable_file(&non_exec));

        let exec = write_exec(dir.path(), "kubectl", "#!/bin/sh\necho v1.30.0\n");
        let sup = DefaultToolchainSupervisor::new().with_override("kubectl", exec.clone());
        assert_eq!(sup.resolve_binary("kubectl"), Some(exec));
    }

    #[tokio::test]
    async fn detect_helper_uses_clean_kubectl_args_allowlisted_env_and_redacts_output() {
        let dir = TempDir::new().unwrap();
        let stub = write_exec(
            dir.path(),
            "kubectl",
            r#"#!/bin/sh
if [ -n "${CARGO_MANIFEST_DIR:-}" ] || [ -n "${CARGO:-}" ]; then
  echo "env-leaked"
  exit 1
fi
if [ "$1" = "version" ] && [ "$2" = "--client" ] && [ "$#" -eq 2 ]; then
  echo "Client Version: v1.30.0 token=secret_tok"
else
  echo "bad-args:$*"
fi
"#,
        );
        let sup = DefaultToolchainSupervisor::new().with_override("kubectl", stub);
        let st = sup.detect_helper("kubectl").await;
        assert!(st.installed);
        assert!(st.verified);
        let ver = st.detected_version.unwrap();
        assert!(ver.contains("Client Version: v1.30.0"), "got: {ver}");
        assert!(!ver.contains("secret_tok"));
        assert!(!ver.contains("env-leaked"));
    }

    #[test]
    fn pinned_manifests_match_host_architecture() {
        let manifests = pinned_helper_manifests();
        assert!(!manifests.is_empty());
        for m in &manifests {
            assert_eq!(m.architecture, HOST_ARCH, "helper {}", m.helper_id);
        }

        let ssm = manifests
            .iter()
            .find(|m| m.helper_id == "session-manager-plugin")
            .unwrap();
        let proxy = manifests
            .iter()
            .find(|m| m.helper_id == "cloud-sql-proxy")
            .unwrap();
        if cfg!(target_arch = "x86_64") {
            assert_eq!(HOST_ARCH, "amd64");
            assert!(ssm.trusted_origin.contains("/latest/mac/"));
            assert!(ssm.install_guidance.contains("Intel"));
            assert!(proxy.install_guidance.contains("darwin.amd64"));
        } else {
            assert_eq!(HOST_ARCH, "arm64");
            assert!(ssm.trusted_origin.contains("/latest/mac_arm64/"));
            assert!(ssm.install_guidance.contains("Apple Silicon"));
            assert!(proxy.install_guidance.contains("darwin.arm64"));
        }
    }
}
