use ds_domain::AgentKind;
use thiserror::Error;

/// Failure while detecting, running, or parsing a local agent.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AgentError {
    #[error("{} is not installed or could not be found", .0.label())]
    NotInstalled(AgentKind),
    #[error("the agent did not reply within {secs} s")]
    Timeout { secs: u64 },
    #[error("the agent exited with {}: {stderr_tail}", exit_label(*.code))]
    ExitFailure {
        code: Option<i32>,
        stderr_tail: String,
    },
    #[error("the agent reply could not be understood: {detail}")]
    InvalidReply { detail: String },
    #[error("agent process I/O error: {0}")]
    Io(String),
    #[error("the agent run was stopped before it replied")]
    Cancelled,
}

fn exit_label(code: Option<i32>) -> String {
    match code {
        Some(c) => format!("status {c}"),
        None => "no status (terminated by a signal)".to_string(),
    }
}

impl AgentError {
    /// A short, actionable next step for the user, when one is known.
    pub fn remediation(&self) -> Option<String> {
        self.remediation_inner(None)
    }

    /// Like [`AgentError::remediation`], but names the agent's binary in sign-in hints.
    pub fn remediation_for(&self, kind: AgentKind) -> Option<String> {
        self.remediation_inner(Some(kind))
    }

    fn remediation_inner(&self, kind: Option<AgentKind>) -> Option<String> {
        match self {
            Self::NotInstalled(k) => Some(format!(
                "Install {} and sign in with its own CLI, then press Re-scan in Settings › AI & agents.",
                k.label()
            )),
            Self::Timeout { secs } => Some(format!(
                "The agent took longer than {secs} s. Try a narrower question, or raise the timeout in Settings › AI & agents."
            )),
            Self::ExitFailure { stderr_tail, .. } => {
                let lower = stderr_tail.to_ascii_lowercase();
                let auth_hint = ["login", "log in", "auth", "sign in", "api key", "unauthori"]
                    .iter()
                    .any(|needle| lower.contains(needle));
                if auth_hint {
                    Some(match kind {
                        Some(k) => format!(
                            "Sign in with `{}` in Terminal first, then try again.",
                            k.binary_name()
                        ),
                        None => "Sign in with the agent's own CLI in Terminal first, then try again."
                            .to_string(),
                    })
                } else {
                    Some(match kind {
                        Some(k) => format!(
                            "Run `{}` once in Terminal to check that it works, then try again.",
                            k.binary_name()
                        ),
                        None => "Run the agent once in Terminal to check that it works, then try again."
                            .to_string(),
                    })
                }
            }
            Self::InvalidReply { .. } => Some(
                "The agent did not return a usable plan. Ask again, rephrase the question, or pick another agent."
                    .to_string(),
            ),
            Self::Cancelled => None,
            Self::Io(_) => Some(
                "Check that the agent sandbox folder in Application Support is writable, then try again."
                    .to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remediation_texts_are_specific() {
        let e = AgentError::NotInstalled(AgentKind::OpenCode);
        assert!(e.remediation().unwrap().contains("Install OpenCode"));
        assert!(e.remediation().unwrap().contains("Re-scan"));

        let auth = AgentError::ExitFailure {
            code: Some(1),
            stderr_tail: "Invalid API key · Please run /login".to_string(),
        };
        assert_eq!(
            auth.remediation_for(AgentKind::ClaudeCode).unwrap(),
            "Sign in with `claude` in Terminal first, then try again."
        );

        let other = AgentError::ExitFailure {
            code: None,
            stderr_tail: "segfault".to_string(),
        };
        assert!(other.to_string().contains("terminated by a signal"));
        assert!(
            other
                .remediation_for(AgentKind::GeminiCli)
                .unwrap()
                .contains("`gemini`")
        );
        assert!(
            AgentError::Timeout { secs: 5 }
                .remediation()
                .unwrap()
                .contains("5 s")
        );
    }
}
