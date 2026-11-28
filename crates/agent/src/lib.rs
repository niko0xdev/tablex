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
pub mod fix;
pub mod plan;
pub mod prompt;
pub mod review;
pub mod run;

pub use context::{ColumnContext, SchemaContext, TableContext};
pub use detect::{
    AgentReadiness, DetectedAgent, SignInProbe, SignInState, agent_search_dirs, detect_agents,
    detect_agents_in, sign_in_state, sign_in_state_with,
};
pub use error::AgentError;
pub use fix::{DiffKind, DiffLine, EditorFix, diff_lines, editor_fix_from_plan};
pub use plan::{
    AgentPlan, AgentSummary, PlanStep, StepAccess, StepPolicy, classify_sql_access, effective_mode,
    parse_agent_reply, parse_summary_reply, step_policy,
};
pub use prompt::{
    ConversationTurn, MAX_EDITOR_FIX_CHARS, StepResultForSummary, TurnRole,
    build_editor_fix_prompt, build_fix_prompt, build_plan_prompt, build_summary_prompt,
};
pub use review::{
    WriteFacts, confirmation_matches, describe_write, explain_estimate_sql,
    plan_rows_from_explain_cell, plan_rows_from_explain_json,
};
pub use run::{
    APP_BUNDLE_ID, AgentCancel, AgentInvocation, DEFAULT_TIMEOUT, SANDBOX_DIR_NAME, ask_agent,
    ask_agent_cancellable, ask_agent_cancellable_in, ask_agent_in, default_sandbox_dir,
    default_sandbox_dir_for, invocation_for, invocation_with_model, run_agent,
    run_agent_cancellable, strip_ansi, summarise, summarise_in,
};
