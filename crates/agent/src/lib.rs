//! Local agent CLI integration for the AI-first conversation surface.
//!
//! The flow is: detect an agent CLI the user already installed (`detect`), build a schema-only
//! prompt (`context`, `prompt`), run the agent in an empty sandbox directory with a cleared,
//! allowlisted environment (`run`), parse its reply into a plan of SQL steps (`plan`), and decide
//! per step whether it may auto-run, needs approval, or is blocked (`plan::step_policy`).
//!
//! Security invariants:
//! - The agent never receives database credentials; prompts contain schema and the question only.
//!   Result rows are included only when the caller opts in (`AiSettings::share_result_rows`).
//! - Agents are spawned with explicit argument arrays, never via a shell.
//! - Prompts and environment values are never logged.
//! - The agent proposes; Database Studio executes, and only steps the policy allows.

pub mod context;
pub mod detect;
pub mod error;
pub mod plan;
pub mod prompt;
pub mod run;

pub use context::{ColumnContext, SchemaContext, TableContext};
pub use detect::{DetectedAgent, agent_search_dirs, detect_agents, detect_agents_in};
pub use error::AgentError;
pub use plan::{
    AgentPlan, AgentSummary, PlanStep, StepAccess, StepPolicy, classify_sql_access, effective_mode,
    parse_agent_reply, parse_summary_reply, step_policy,
};
pub use prompt::{
    ConversationTurn, StepResultForSummary, TurnRole, build_fix_prompt, build_plan_prompt,
    build_summary_prompt,
};
pub use run::{
    APP_BUNDLE_ID, AgentInvocation, DEFAULT_TIMEOUT, SANDBOX_DIR_NAME, ask_agent, ask_agent_in,
    default_sandbox_dir, default_sandbox_dir_for, invocation_for, run_agent, strip_ansi, summarise,
    summarise_in,
};
