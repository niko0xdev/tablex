//! Detection of agent CLIs installed on the user's Mac.
//!
//! macOS GUI apps do not inherit the login shell `PATH`, so detection searches every `PATH`
//! entry followed by the usual per-user and Homebrew install locations.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ds_domain::AgentKind;

use crate::run::sanitised_command;

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// Result of looking for one agent CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedAgent {
    pub kind: AgentKind,
    /// Absolute path of the executable, or `None` when it was not found.
    pub path: Option<PathBuf>,
    /// First line of `<binary> --version`, when it could be read.
    pub version: Option<String>,
}

impl DetectedAgent {
    pub fn is_available(&self) -> bool {
        self.path.is_some()
    }
}

/// Directories searched for agent binaries, in priority order and without duplicates:
/// every absolute `PATH` entry, then `/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`,
/// `~/.bun/bin`, `~/.npm-global/bin`, `~/.cargo/bin`, and `~/.volta/bin`.
pub fn agent_search_dirs() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin"));
    candidates.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".cargo/bin",
            ".volta/bin",
        ] {
            candidates.push(home.join(rel));
        }
    }
    dedupe_absolute(candidates)
}

pub(crate) fn dedupe_absolute(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::with_capacity(candidates.len());
    for dir in candidates {
        // Relative entries such as `.` would make detection depend on the working directory.
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            continue;
        }
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// Synchronously locates every supported agent in `dirs` (no version probing).
/// Returns one entry per [`AgentKind::ALL`], in that order.
pub fn detect_agents_in(dirs: &[PathBuf]) -> Vec<DetectedAgent> {
    AgentKind::ALL
        .iter()
        .map(|&kind| DetectedAgent {
            kind,
            path: dirs
                .iter()
                .map(|d| d.join(kind.binary_name()))
                .find(|candidate| is_executable_file(candidate)),
            version: None,
        })
        .collect()
}

/// Locates every supported agent in [`agent_search_dirs`] and probes `--version` concurrently.
pub async fn detect_agents() -> Vec<DetectedAgent> {
    let found = detect_agents_in(&agent_search_dirs());
    let mut handles = Vec::with_capacity(found.len());
    for agent in found {
        handles.push(tokio::spawn(async move {
            let version = match &agent.path {
                Some(path) => probe_version(path).await,
                None => None,
            };
            DetectedAgent { version, ..agent }
        }));
    }
    let mut out = Vec::with_capacity(handles.len());
    for (handle, kind) in handles.into_iter().zip(AgentKind::ALL) {
        out.push(handle.await.unwrap_or(DetectedAgent {
            kind,
            path: None,
            version: None,
        }));
    }
    out
}

/// Runs `<binary> --version` with a 5 s timeout and returns the first non-empty line.
pub(crate) async fn probe_version(binary: &Path) -> Option<String> {
    let cwd = std::env::temp_dir();
    let mut cmd = sanitised_command(binary, &cwd);
    cmd.arg("--version").stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(VERSION_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = if output.stdout.is_empty() {
        String::from_utf8_lossy(&output.stderr).into_owned()
    } else {
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let text = crate::run::strip_ansi(&text);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(120).collect())
}

/// True for a regular file (or a symlink resolving to one) with any execute bit set.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_keeps_order_and_drops_relative_entries() {
        let dirs = dedupe_absolute(vec![
            PathBuf::from("/a"),
            PathBuf::from("."),
            PathBuf::from(""),
            PathBuf::from("/b"),
            PathBuf::from("/a"),
            PathBuf::from("rel/bin"),
        ]);
        assert_eq!(dirs, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
    }

    #[test]
    fn search_dirs_include_homebrew_and_user_locations() {
        let dirs = agent_search_dirs();
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(dirs.contains(&PathBuf::from("/usr/local/bin")));
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            assert!(dirs.contains(&home.join(".bun/bin")));
            assert!(dirs.contains(&home.join(".volta/bin")));
        }
        let mut sorted = dirs.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), dirs.len(), "no duplicates");
    }
}
