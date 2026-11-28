//! Conversation behaviour: asking the local agent for a plan and running approved steps.
//!
//! The agent only proposes SQL. Every step is executed by Database Studio through the query
//! service, under the policy computed by `ds_agent::step_policy` (Plan mode waits for approval,
//! Act mode auto-runs reads, writes always need review, production blocks writes).

use super::*;
use crate::state::{
    AgentThread, EditorFixState, ReviewState, RowEstimate, StepRun, StepStatus, ThreadTurn,
    TurnStatus, WriteOutcome,
};
use ds_agent::{
    AgentCancel, AgentError, ConversationTurn, MAX_EDITOR_FIX_CHARS, SchemaContext, SkillBundle,
    StepAccess, StepPolicy, StepResultForSummary, TableContext, TurnRole, build_editor_fix_prompt,
    build_fix_prompt, build_plan_prompt, build_summary_prompt, confirmation_matches,
    describe_write, editor_fix_from_plan, effective_mode, explain_estimate_sql,
    plan_rows_from_explain_cell, step_policy,
};
use ds_domain::{AgentKind, AgentMode, Environment, QueryEvent, TransactionState};
use std::time::Duration;

/// How long the review dialog waits for a planner row estimate.
const ESTIMATE_TIMEOUT: Duration = Duration::from_secs(10);

/// Tables described in full (columns) per prompt; the rest are listed by name only.
const DESCRIBED_TABLE_LIMIT: usize = 25;
const SUMMARY_ROW_LIMIT_MAX: usize = 200;

impl StudioShell {
    pub(super) fn detect_local_agents(&mut self, cx: &mut Context<Self>) {
        self.vm.ask.detecting = true;
        cx.notify();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let agents = handle
                .spawn(async move { ds_agent::detect_agents().await })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.vm.ask.agents = agents;
                this.vm.ask.detecting = false;
                if this.vm.ask.selected_agent.is_none() {
                    this.vm.ask.selected_agent = this
                        .vm
                        .settings
                        .ai
                        .default_agent
                        .filter(|k| this.vm.ask.agent(*k).is_some_and(|a| a.is_available()))
                        .or_else(|| this.vm.ask.resolved_agent().map(|a| a.kind));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Environment and read-only flag for a thread's connection.
    pub(super) fn thread_guard(&self, profile_id: Option<Uuid>) -> (Environment, bool) {
        profile_id
            .and_then(|id| self.vm.profiles.iter().find(|p| p.id == id))
            .map(|p| (p.environment, p.readonly))
            .unwrap_or((Environment::Local, false))
    }

    pub(super) fn start_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.ask.active_thread_id = None;
        self.vm.route = Some(AppRoute::Ask);
        self.ask_input
            .update(cx, |inp, cx| inp.set_value("", window, cx));
        cx.notify();
    }

    /// Sends the composer text (or `preset`) as a new turn of the active thread.
    pub(super) fn submit_question(
        &mut self,
        preset: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_question_in_mode(preset, None, window, cx);
    }

    /// Like [`Self::submit_question`], with an optional mode for this question (production
    /// connections still force Plan mode).
    pub(super) fn submit_question_in_mode(
        &mut self,
        preset: Option<String>,
        mode_override: Option<AgentMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = preset
            .unwrap_or_else(|| self.ask_input.read(cx).value().to_string())
            .trim()
            .to_string();
        if question.is_empty() {
            return;
        }
        let Some(agent) = self.vm.ask.resolved_agent().cloned() else {
            self.vm.banner_error = Some((
                "No local agent found on this Mac.".to_string(),
                Some(
                    "Install Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, or Goose, sign in with its own CLI, then re-scan in Settings › AI & agents."
                        .to_string(),
                ),
            ));
            cx.notify();
            return;
        };
        self.ask_input
            .update(cx, |inp, cx| inp.set_value("", window, cx));

        let profile_id = self.vm.selected_profile_id;
        let (env, _) = self.thread_guard(profile_id);
        let mode = effective_mode(mode_override.unwrap_or(self.vm.ask.mode), env);
        let turn = ThreadTurn {
            id: Uuid::new_v4(),
            question: question.clone(),
            asked_at: Utc::now(),
            status: TurnStatus::Planning,
            plan: None,
            steps: Vec::new(),
            summary: None,
            summary_follow_ups: Vec::new(),
            planning_tables: None,
        };
        let turn_id = turn.id;

        let thread_id = match self.vm.ask.active_thread_id {
            Some(id) if self.vm.ask.threads.iter().any(|t| t.id == id) => {
                if let Some(t) = self.vm.ask.thread_mut(id) {
                    t.turns.push(turn);
                    t.mode = mode;
                    t.agent = agent.kind;
                }
                id
            }
            _ => {
                let thread = AgentThread {
                    id: Uuid::new_v4(),
                    title: thread_title(&question),
                    profile_id,
                    agent: agent.kind,
                    model: None,
                    mode,
                    created_at: Utc::now(),
                    turns: vec![turn],
                };
                let id = thread.id;
                self.vm.ask.threads.insert(0, thread);
                id
            }
        };
        self.vm.ask.active_thread_id = Some(thread_id);
        self.vm.ask.show_agent_picker = false;
        self.vm.ask.show_profile_picker = false;
        self.vm.route = Some(AppRoute::Ask);
        cx.notify();
        self.plan_turn(thread_id, turn_id, cx);
    }

    fn history_for(&self, thread_id: Uuid, turn_id: Uuid) -> Vec<ConversationTurn> {
        let Some(thread) = self.vm.ask.threads.iter().find(|t| t.id == thread_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for turn in thread.turns.iter().take_while(|t| t.id != turn_id) {
            out.push(ConversationTurn {
                role: TurnRole::User,
                text: turn.question.clone(),
            });
            if let Some(plan) = &turn.plan {
                let mut text = plan.summary.clone();
                for step in &plan.steps {
                    text.push_str(&format!("\n- {}: {}", step.title, step.sql));
                }
                out.push(ConversationTurn {
                    role: TurnRole::Assistant,
                    text,
                });
            }
        }
        out
    }

    /// Cached schema (no I/O) for the prompt when the profile is not connected.
    fn cached_schema_tables(&self, pid: Uuid) -> Vec<TableContext> {
        let mut tables: Vec<TableContext> = self
            .vm
            .explorer
            .objects
            .iter()
            .filter(|((p, _), _)| *p == pid)
            .flat_map(|(_, objs)| objs.iter().map(TableContext::from_schema_object))
            .collect();
        for tab in self.vm.tabs.iter().filter(|t| t.profile_id == pid) {
            if let Some(meta) = &tab.table_meta {
                let full = TableContext::from_table_meta(meta);
                if let Some(existing) = tables
                    .iter_mut()
                    .find(|t| t.namespace == full.namespace && t.name == full.name)
                {
                    *existing = full;
                } else {
                    tables.push(full);
                }
            }
        }
        tables
    }

    fn plan_turn(&mut self, thread_id: Uuid, turn_id: Uuid, cx: &mut Context<Self>) {
        let Some(thread) = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .cloned()
        else {
            return;
        };
        let Some(turn) = thread.turns.iter().find(|t| t.id == turn_id).cloned() else {
            return;
        };
        let Some(agent) = self.vm.ask.agent(thread.agent).cloned() else {
            return;
        };
        let history = self.history_for(thread_id, turn_id);
        let profile = thread
            .profile_id
            .and_then(|id| self.vm.profiles.iter().find(|p| p.id == id))
            .cloned();
        let cached_tables = thread
            .profile_id
            .map(|pid| self.cached_schema_tables(pid))
            .unwrap_or_default();
        let namespaces: Vec<String> = thread
            .profile_id
            .and_then(|pid| self.vm.explorer.namespaces.get(&pid))
            .map(|ns| {
                ns.iter()
                    .filter(|n| !n.is_system)
                    .map(|n| n.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let timeout = Duration::from_secs(self.vm.settings.ai.timeout_secs.max(30));
        let model = self.vm.settings.ai.model_for(agent.kind).map(str::to_owned);
        if let Some(t) = self.vm.ask.thread_mut(thread_id) {
            t.model = model.clone();
        }
        let services = self.services.clone();
        let handle = self.tokio.clone();
        let cancel = AgentCancel::new();
        if let Some(old) = self.vm.ask.planning_cancels.insert(turn_id, cancel.clone()) {
            old.cancel();
        }

        cx.spawn(async move |this, cx| {
            // Stage 1: the schema context (cached names, enriched live when connected).
            let schema = handle
                .spawn(async move {
                    let mut schema = SchemaContext {
                        profile_name: profile
                            .as_ref()
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| "No connection".to_string()),
                        engine: profile
                            .as_ref()
                            .map(|p| p.engine)
                            .unwrap_or(ds_domain::EngineKind::Postgres),
                        environment: profile
                            .as_ref()
                            .map(|p| p.environment)
                            .unwrap_or(Environment::Local),
                        readonly: profile.as_ref().is_some_and(|p| p.readonly),
                        tables: cached_tables,
                    };
                    if let Some(p) = profile.as_ref()
                        && let Some(conn) = services.orchestrator.get_active(p.id).await
                    {
                        let mut live = Vec::new();
                        for ns in &namespaces {
                            if let Ok(objs) = services
                                .metadata
                                .list_objects(p.id, conn.generation, ns, &conn.session, false)
                                .await
                            {
                                live.extend(objs);
                            }
                        }
                        if !live.is_empty() {
                            let mut tables = Vec::new();
                            for (i, obj) in live.iter().enumerate() {
                                if i < DESCRIBED_TABLE_LIMIT
                                    && let Ok(meta) = services
                                        .metadata
                                        .describe_table(
                                            p.id,
                                            conn.generation,
                                            &obj.namespace,
                                            &obj.name,
                                            &conn.session,
                                            false,
                                        )
                                        .await
                                {
                                    tables.push(TableContext::from_table_meta(&meta));
                                    continue;
                                }
                                tables.push(TableContext::from_schema_object(obj));
                            }
                            schema.tables = tables;
                        }
                    }
                    schema
                })
                .await;

            let schema = match schema {
                Ok(schema) => schema,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.finish_planning(
                            thread_id,
                            turn_id,
                            &cancel,
                            Err(format!("The agent task stopped unexpectedly: {e}")),
                            thread.agent,
                            cx,
                        );
                    });
                    return;
                }
            };
            let still_current = this
                .update(cx, |this, cx| {
                    if !this.is_current_planning(turn_id, &cancel) {
                        return false;
                    }
                    if let Some(t) = this.vm.ask.thread_mut(thread_id)
                        && let Some(x) = t.turns.iter_mut().find(|x| x.id == turn_id)
                    {
                        x.planning_tables = Some(schema.tables.len());
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }

            // Stage 2: the agent run, which Stop kills.
            let run_cancel = cancel.clone();
            let res = handle
                .spawn(async move {
                    let prompt = build_plan_prompt(&turn.question, &schema, &history);
                    let skills = SkillBundle::for_plan(&turn.question, &schema);
                    ds_agent::ask_agent_cancellable(
                        &agent,
                        model.as_deref(),
                        &skills,
                        &prompt,
                        timeout,
                        &run_cancel,
                    )
                    .await
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let res = match res {
                    Ok(r) => Ok(r),
                    Err(e) => Err(format!("The agent task stopped unexpectedly: {e}")),
                };
                this.finish_planning(thread_id, turn_id, &cancel, res, thread.agent, cx);
            });
        })
        .detach();
    }

    /// True while `cancel` is the live stop handle of `turn_id`.
    fn is_current_planning(&self, turn_id: Uuid, cancel: &AgentCancel) -> bool {
        self.vm
            .ask
            .planning_cancels
            .get(&turn_id)
            .is_some_and(|c| c.same_as(cancel))
    }

    fn finish_planning(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        cancel: &AgentCancel,
        res: Result<Result<ds_agent::AgentPlan, AgentError>, String>,
        agent_kind: AgentKind,
        cx: &mut Context<Self>,
    ) {
        // A stopped or superseded run must not overwrite the turn.
        if !self.is_current_planning(turn_id, cancel) {
            return;
        }
        self.vm.ask.planning_cancels.remove(&turn_id);
        let profile_id = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .and_then(|t| t.profile_id);
        let thread_mode = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| t.mode)
            .unwrap_or_default();
        let (env, readonly) = self.thread_guard(profile_id);
        let mode = effective_mode(thread_mode, env);
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
        {
            match res {
                Ok(Ok(plan)) => {
                    turn.steps = plan
                        .steps
                        .iter()
                        .map(|s| StepRun {
                            policy: step_policy(s, mode, env, readonly),
                            status: StepStatus::Proposed,
                            show_sql: s.access == StepAccess::Write,
                        })
                        .collect();
                    turn.plan = Some(plan);
                    turn.status = TurnStatus::Ready;
                }
                Ok(Err(AgentError::Cancelled)) => {
                    turn.status = TurnStatus::Stopped;
                }
                Ok(Err(e)) => {
                    turn.status = TurnStatus::Failed {
                        remediation: e.remediation_for(agent_kind),
                        message: e.to_string(),
                    };
                }
                Err(message) => {
                    turn.status = TurnStatus::Failed {
                        message,
                        remediation: None,
                    };
                }
            }
        }
        cx.notify();
        self.advance_auto_steps(thread_id, turn_id, cx);
    }

    /// Stops a planning turn: kills the agent process and marks the turn Stopped.
    pub(super) fn stop_planning(&mut self, thread_id: Uuid, turn_id: Uuid, cx: &mut Context<Self>) {
        if let Some(cancel) = self.vm.ask.planning_cancels.remove(&turn_id) {
            cancel.cancel();
        }
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
            && matches!(turn.status, TurnStatus::Planning)
        {
            turn.status = TurnStatus::Stopped;
        }
        cx.notify();
    }

    pub(super) fn retry_turn(&mut self, thread_id: Uuid, turn_id: Uuid, cx: &mut Context<Self>) {
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
        {
            turn.status = TurnStatus::Planning;
            turn.plan = None;
            turn.steps.clear();
            turn.summary = None;
            turn.planning_tables = None;
        }
        cx.notify();
        self.plan_turn(thread_id, turn_id, cx);
    }

    /// Re-plans the same question with another agent after the first one failed.
    pub(super) fn retry_turn_with(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        agent: AgentKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.vm.ask.thread_mut(thread_id) {
            t.agent = agent;
        }
        self.retry_turn(thread_id, turn_id, cx);
    }

    /// Runs the next auto-runnable step (Act mode reads) if nothing is running.
    fn advance_auto_steps(&mut self, thread_id: Uuid, turn_id: Uuid, cx: &mut Context<Self>) {
        let next = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .and_then(|t| t.turns.iter().find(|x| x.id == turn_id))
            .and_then(|turn| {
                if turn
                    .steps
                    .iter()
                    .any(|s| matches!(s.status, StepStatus::Running))
                {
                    return None;
                }
                turn.steps.iter().position(|s| {
                    matches!(s.status, StepStatus::Proposed)
                        && matches!(s.policy, StepPolicy::AutoRun)
                })
            });
        match next {
            Some(idx) => self.run_step(thread_id, turn_id, idx, true, cx),
            None => self.maybe_summarise(thread_id, turn_id, cx),
        }
    }

    /// Executes step `idx`. `approved` must be true; writes are additionally re-checked
    /// against the policy so a blocked step can never run, whatever the caller passes.
    pub(super) fn run_step(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        approved: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .cloned()
        else {
            return;
        };
        let Some(turn) = thread.turns.iter().find(|t| t.id == turn_id) else {
            return;
        };
        let (Some(plan), Some(run)) = (turn.plan.as_ref(), turn.steps.get(idx)) else {
            return;
        };
        let Some(step) = plan.steps.get(idx).cloned() else {
            return;
        };
        if !approved || matches!(run.policy, StepPolicy::Blocked { .. }) {
            return;
        }
        if !matches!(run.status, StepStatus::Proposed | StepStatus::Failed(_)) {
            return;
        }
        // Re-evaluate the policy at run time (the connection may have changed).
        let (env, readonly) = self.thread_guard(thread.profile_id);
        if let StepPolicy::Blocked { reason } =
            step_policy(&step, effective_mode(thread.mode, env), env, readonly)
        {
            self.set_step_status(thread_id, turn_id, idx, StepStatus::Failed(reason), cx);
            return;
        }
        let Some(pid) = thread.profile_id else {
            self.set_step_status(
                thread_id,
                turn_id,
                idx,
                StepStatus::Failed(
                    "Choose a connection in the composer before running steps.".to_string(),
                ),
                cx,
            );
            return;
        };
        if step.access == StepAccess::Write {
            // Writes run only from the review dialog, with any typed confirmation satisfied.
            if self.review_allows_run(thread_id, turn_id, idx, &step.sql, cx) {
                self.run_write_step(thread_id, turn_id, idx, pid, step.sql.clone(), cx);
            }
            return;
        }
        self.set_step_status(thread_id, turn_id, idx, StepStatus::Running, cx);

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let row_cap = self.vm.settings.preview_row_cap;
        let byte_cap = self.vm.settings.preview_byte_cap_mb * 1024 * 1024;
        let sql = step.sql.clone();
        let source = Some(ds_domain::QuerySource::Agent(thread.agent));

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "This connection is not open. Connect it from the composer, then run the step again.",
                        )
                    })?;
                    let opts = ExecuteOptions {
                        preview_row_cap: row_cap,
                        preview_byte_cap: byte_cap,
                        timeout_secs: conn.profile.query_timeout_secs,
                        source,
                        ..Default::default()
                    };
                    let result = services
                        .query
                        .execute_sql(
                            &conn.profile,
                            &conn.session,
                            conn.generation,
                            &sql,
                            Some(0),
                            false,
                            opts,
                        )
                        .await?;
                    let history = services
                        .repo
                        .list_history(None, None, 100)
                        .unwrap_or_default();
                    Ok::<_, ds_domain::AppError>((result, history))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let status = match res {
                    Ok(Ok((result, history))) => {
                        this.vm.history = history;
                        this.vm.last_query_ms = Some(result.metrics.elapsed_ms);
                        match result.error.clone() {
                            Some(err) => StepStatus::Failed(
                                err.remediation
                                    .map(|r| format!("{} {r}", err.message))
                                    .unwrap_or(err.message),
                            ),
                            None => StepStatus::Done(Box::new(result)),
                        }
                    }
                    Ok(Err(e)) => StepStatus::Failed(
                        e.remediation
                            .map(|r| format!("{} {r}", e.message))
                            .unwrap_or(e.message),
                    ),
                    Err(e) => StepStatus::Failed(format!("The query task stopped: {e}")),
                };
                this.set_step_status(thread_id, turn_id, idx, status, cx);
                this.advance_auto_steps(thread_id, turn_id, cx);
            });
        })
        .detach();
    }

    pub(super) fn set_step_status(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        status: StepStatus,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
            && let Some(run) = turn.steps.get_mut(idx)
        {
            run.status = status;
        }
        cx.notify();
    }

    pub(super) fn skip_step(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        cx: &mut Context<Self>,
    ) {
        self.set_step_status(thread_id, turn_id, idx, StepStatus::Skipped, cx);
        self.advance_auto_steps(thread_id, turn_id, cx);
    }

    pub(super) fn toggle_step_sql(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
            && let Some(run) = turn.steps.get_mut(idx)
        {
            run.show_sql = !run.show_sql;
        }
        cx.notify();
    }

    /// Opens `sql` in a new SQL canvas tab on the thread's connection.
    pub(super) fn open_sql_in_editor(
        &mut self,
        profile_id: Option<Uuid>,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pid) = profile_id.or(self.vm.selected_profile_id) else {
            self.vm.banner_error = Some((
                "Choose a connection first.".to_string(),
                Some("Pick one from the composer or the Connections page.".to_string()),
            ));
            cx.notify();
            return;
        };
        self.open_new_sql_tab(pid, window, cx);
        if let Some(t) = self.active_tab_mut() {
            t.sql_text = sql.clone();
            t.title = "From agent".to_string();
        }
        self.sql_input
            .update(cx, |inp, cx| inp.set_value(sql, window, cx));
        cx.notify();
    }

    /// When the user opted in to sharing result rows, asks the agent to summarise the
    /// finished reads. Otherwise nothing leaves the app.
    fn maybe_summarise(&mut self, thread_id: Uuid, turn_id: Uuid, cx: &mut Context<Self>) {
        if !self.vm.settings.ai.share_result_rows {
            return;
        }
        let Some(thread) = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .cloned()
        else {
            return;
        };
        let Some(turn) = thread.turns.iter().find(|t| t.id == turn_id).cloned() else {
            return;
        };
        if turn.summary.is_some()
            || matches!(turn.status, TurnStatus::Summarising)
            || turn
                .steps
                .iter()
                .any(|s| matches!(s.status, StepStatus::Running | StepStatus::Proposed))
        {
            return;
        }
        let Some(plan) = turn.plan.clone() else {
            return;
        };
        let limit = self
            .vm
            .settings
            .ai
            .result_row_limit
            .min(SUMMARY_ROW_LIMIT_MAX);
        let results: Vec<StepResultForSummary> = plan
            .steps
            .iter()
            .zip(turn.steps.iter())
            .filter_map(|(step, run)| match &run.status {
                StepStatus::Done(res) => {
                    let set = res.result_sets.first()?;
                    Some(StepResultForSummary {
                        title: step.title.clone(),
                        sql: step.sql.clone(),
                        columns: set.columns.iter().map(|c| c.name.clone()).collect(),
                        rows: set
                            .rows
                            .iter()
                            .take(limit)
                            .map(|r| r.cells.iter().map(|v| v.display_truncated(120)).collect())
                            .collect(),
                        total_rows: set.rows.len(),
                    })
                }
                _ => None,
            })
            .collect();
        if results.is_empty() {
            return;
        }
        let Some(agent) = self.vm.ask.agent(thread.agent).cloned() else {
            return;
        };
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(x) = t.turns.iter_mut().find(|x| x.id == turn_id)
        {
            x.status = TurnStatus::Summarising;
        }
        cx.notify();
        let prompt = build_summary_prompt(&turn.question, &results);
        let timeout = Duration::from_secs(self.vm.settings.ai.timeout_secs.max(30));
        let model = self.vm.settings.ai.model_for(agent.kind).map(str::to_owned);
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let skills = SkillBundle::for_summary();
                    ds_agent::summarise(&agent, model.as_deref(), &skills, &prompt, timeout).await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(t) = this.vm.ask.thread_mut(thread_id)
                    && let Some(x) = t.turns.iter_mut().find(|x| x.id == turn_id)
                {
                    x.status = TurnStatus::Ready;
                    match res {
                        Ok(Ok(summary)) => {
                            x.summary = Some(summary.answer);
                            x.summary_follow_ups = summary.follow_ups;
                        }
                        Ok(Err(e)) => {
                            x.summary = Some(format!("Could not summarise the results: {e}"));
                        }
                        Err(_) => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Continues a failed editor query in a new thread: the agent's proposal lands there so the
    /// user reviews it like any other plan.
    pub(super) fn continue_fix_in_thread(
        &mut self,
        sql: String,
        error_message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(agent) = self.vm.ask.resolved_agent().cloned() else {
            self.vm.banner_error = Some((
                "No local agent found on this Mac.".to_string(),
                Some("Install a supported agent CLI, then re-scan in Settings.".to_string()),
            ));
            cx.notify();
            return;
        };
        let pid = self
            .active_tab()
            .map(|t| t.profile_id)
            .or(self.vm.selected_profile_id);
        if let Some(tab_id) = self.vm.active_tab_id
            && let Some(EditorFixState::Asking { cancel, .. }) =
                self.vm.ask.editor_fixes.remove(&tab_id)
        {
            cancel.cancel();
        }
        let schema = self.fix_schema(pid);
        let prompt = build_fix_prompt(&sql, &error_message, &schema);
        let skills = SkillBundle::for_fix(&schema);
        let (env, _) = self.thread_guard(pid);
        let mode = effective_mode(self.vm.ask.mode, env);
        let turn = ThreadTurn {
            id: Uuid::new_v4(),
            question: format!("Fix this query – it failed with: {error_message}"),
            asked_at: Utc::now(),
            status: TurnStatus::Planning,
            plan: None,
            steps: Vec::new(),
            summary: None,
            summary_follow_ups: Vec::new(),
            planning_tables: Some(schema.tables.len()),
        };
        let turn_id = turn.id;
        let thread = AgentThread {
            id: Uuid::new_v4(),
            title: "Fix a failing query".to_string(),
            profile_id: pid,
            agent: agent.kind,
            model: self.vm.settings.ai.model_for(agent.kind).map(str::to_owned),
            mode,
            created_at: Utc::now(),
            turns: vec![turn],
        };
        let thread_id = thread.id;
        self.vm.ask.threads.insert(0, thread);
        self.vm.ask.active_thread_id = Some(thread_id);
        self.vm.route = Some(AppRoute::Ask);
        let _ = window;
        let cancel = AgentCancel::new();
        self.vm.ask.planning_cancels.insert(turn_id, cancel.clone());
        cx.notify();

        let timeout = Duration::from_secs(self.vm.settings.ai.timeout_secs.max(30));
        let model = self.vm.settings.ai.model_for(agent.kind).map(str::to_owned);
        let handle = self.tokio.clone();
        let run_cancel = cancel.clone();
        let kind = agent.kind;
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    ds_agent::ask_agent_cancellable(
                        &agent,
                        model.as_deref(),
                        &skills,
                        &prompt,
                        timeout,
                        &run_cancel,
                    )
                    .await
                })
                .await
                .map_err(|e| format!("The agent task stopped unexpectedly: {e}"));
            let _ = this.update(cx, |this, cx| {
                // Fix proposals are reviewed step by step: force Plan mode for their policy.
                if let Some(t) = this.vm.ask.thread_mut(thread_id) {
                    t.mode = AgentMode::Plan;
                }
                this.finish_planning(thread_id, turn_id, &cancel, res, kind, cx);
                if let Some(t) = this.vm.ask.thread_mut(thread_id) {
                    t.mode = mode;
                    for run in t.turns.iter_mut().flat_map(|x| x.steps.iter_mut()) {
                        run.show_sql = true;
                    }
                }
            });
        })
        .detach();
    }

    /// Schema-only context (cached, no I/O) for fix prompts.
    fn fix_schema(&self, pid: Option<Uuid>) -> SchemaContext {
        let profile = pid.and_then(|id| self.vm.profiles.iter().find(|p| p.id == id).cloned());
        let tables = pid
            .map(|p| self.cached_schema_tables(p))
            .unwrap_or_default();
        SchemaContext {
            profile_name: profile.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
            engine: profile
                .as_ref()
                .map(|p| p.engine)
                .unwrap_or(ds_domain::EngineKind::Postgres),
            environment: profile
                .as_ref()
                .map(|p| p.environment)
                .unwrap_or(Environment::Local),
            readonly: profile.as_ref().is_some_and(|p| p.readonly),
            tables,
        }
    }

    /// Asks the agent for an inline fix of the active editor tab's text. The suggestion appears
    /// under the error; applying it only replaces the editor text and never runs anything.
    pub(super) fn ask_agent_to_fix(
        &mut self,
        sql: String,
        error_message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_id) = self.vm.active_tab_id else {
            return;
        };
        let Some(agent) = self.vm.ask.resolved_agent().cloned() else {
            self.vm.banner_error = Some((
                "No local agent found on this Mac.".to_string(),
                Some("Install a supported agent CLI, then re-scan in Settings.".to_string()),
            ));
            cx.notify();
            return;
        };
        if sql.chars().count() > MAX_EDITOR_FIX_CHARS {
            self.vm.ask.editor_fixes.insert(
                tab_id,
                EditorFixState::Failed {
                    agent: agent.kind,
                    message: format!(
                        "The editor text is longer than {MAX_EDITOR_FIX_CHARS} characters, so an inline fix could drop part of it."
                    ),
                    remediation: Some(
                        "Continue in a chat instead, or keep only the failing statement in this tab."
                            .to_string(),
                    ),
                },
            );
            cx.notify();
            return;
        }
        let pid = self.active_tab().map(|t| t.profile_id);
        let fix_schema = self.fix_schema(pid);
        let prompt = build_editor_fix_prompt(&sql, &error_message, &fix_schema);
        let skills = SkillBundle::for_editor_fix(&fix_schema);
        let cancel = AgentCancel::new();
        if let Some(EditorFixState::Asking { cancel: old, .. }) = self.vm.ask.editor_fixes.insert(
            tab_id,
            EditorFixState::Asking {
                agent: agent.kind,
                cancel: cancel.clone(),
            },
        ) {
            old.cancel();
        }
        cx.notify();

        let timeout = Duration::from_secs(self.vm.settings.ai.timeout_secs.max(30));
        let model = self.vm.settings.ai.model_for(agent.kind).map(str::to_owned);
        let handle = self.tokio.clone();
        let kind = agent.kind;
        let run_cancel = cancel.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    ds_agent::ask_agent_cancellable(
                        &agent,
                        model.as_deref(),
                        &skills,
                        &prompt,
                        timeout,
                        &run_cancel,
                    )
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Ignore a reply that was dismissed or superseded.
                let current = matches!(
                    this.vm.ask.editor_fixes.get(&tab_id),
                    Some(EditorFixState::Asking { cancel: c, .. }) if c.same_as(&cancel)
                );
                if !current {
                    return;
                }
                let state = match res {
                    Ok(Ok(plan)) => match editor_fix_from_plan(&plan, &sql) {
                        Ok(fix) => EditorFixState::Ready {
                            agent: kind,
                            original: sql.clone(),
                            fix,
                            asked_at: Utc::now(),
                        },
                        Err(message) => EditorFixState::Failed {
                            agent: kind,
                            message,
                            remediation: Some(
                                "Edit the SQL yourself, or continue in a chat to ask follow-up questions."
                                    .to_string(),
                            ),
                        },
                    },
                    Ok(Err(e)) => EditorFixState::Failed {
                        agent: kind,
                        remediation: e.remediation_for(kind),
                        message: e.to_string(),
                    },
                    Err(e) => EditorFixState::Failed {
                        agent: kind,
                        message: format!("The agent task stopped unexpectedly: {e}"),
                        remediation: None,
                    },
                };
                this.vm.ask.editor_fixes.insert(tab_id, state);
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the editor text with the suggested fix. Never executes anything.
    pub(super) fn apply_editor_fix(
        &mut self,
        tab_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(EditorFixState::Ready { original, fix, .. }) =
            self.vm.ask.editor_fixes.get(&tab_id).cloned()
        else {
            return;
        };
        if self.vm.active_tab_id != Some(tab_id) {
            return;
        }
        let current = self.sql_input.read(cx).value().to_string();
        if current != original {
            self.vm.banner_error = Some((
                "The editor text changed after the fix was suggested.".to_string(),
                Some(
                    "Run the query again and ask for a fresh fix, so nothing you typed is lost."
                        .to_string(),
                ),
            ));
            cx.notify();
            return;
        }
        self.vm.ask.editor_fixes.remove(&tab_id);
        let new_sql = fix.new_sql.clone();
        if let Some(t) = self.active_tab_mut() {
            t.sql_text = new_sql.clone();
            t.dirty = true;
        }
        self.sql_input
            .update(cx, |inp, cx| inp.set_value(new_sql, window, cx));
        self.vm.banner_info = Some(
            "Fix applied to the editor. Nothing ran; press Run when you are ready.".to_string(),
        );
        cx.notify();
    }

    /// Dismisses (and, while asking, stops) the inline fix for `tab_id`.
    pub(super) fn dismiss_editor_fix(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        if let Some(EditorFixState::Asking { cancel, .. }) =
            self.vm.ask.editor_fixes.remove(&tab_id)
        {
            cancel.cancel();
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------------------------
    // Write review
    // -----------------------------------------------------------------------------------------

    /// Opens the review dialog for a write step and asks the planner for a row estimate where
    /// that is safe (see `ds_agent::explain_estimate_sql`).
    pub(super) fn open_review(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.vm.ask.threads.iter().find(|t| t.id == thread_id) else {
            return;
        };
        let profile_id = thread.profile_id;
        let Some(sql) = thread
            .turns
            .iter()
            .find(|t| t.id == turn_id)
            .and_then(|t| t.plan.as_ref())
            .and_then(|p| p.steps.get(idx))
            .map(|s| s.sql.clone())
        else {
            return;
        };
        let facts = describe_write(&sql);
        let (confirm_input, subscription) = if let Some(word) = facts.confirm_word() {
            let input = cx.new(|cx| {
                InputState::new(window, cx).placeholder(format!("Type {word} to confirm"))
            });
            let sub = cx.subscribe(&input, |_this, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            (Some(input), Some(sub))
        } else {
            (None, None)
        };
        let profile = profile_id.and_then(|id| self.vm.profiles.iter().find(|p| p.id == id));
        let estimate_sql = profile.and_then(|p| explain_estimate_sql(p.engine, &sql));
        let estimate = match (profile, &estimate_sql) {
            (None, _) => RowEstimate::NotEstimated("no connection is chosen".to_string()),
            (Some(p), None) if p.engine != EngineKind::Postgres => {
                RowEstimate::NotEstimated(format!(
                    "{} has no estimate that is safe to ask for without running the change",
                    p.engine.display_name()
                ))
            }
            (Some(_), None) => RowEstimate::NotEstimated(
                "the planner only estimates single UPDATE, DELETE, INSERT, or MERGE statements"
                    .to_string(),
            ),
            (Some(p), Some(_)) if !self.vm.active_profile_ids.contains(&p.id) => {
                RowEstimate::NotEstimated("the connection is not open".to_string())
            }
            (Some(_), Some(_)) => RowEstimate::Pending,
        };
        self.vm.ask.review = Some(ReviewState {
            thread_id,
            turn_id,
            step: idx,
            estimate: estimate.clone(),
            confirm_input,
            failure_acknowledged: false,
            _confirm_subscription: subscription,
        });
        self.vm.modal = Some(ModalKind::ReviewStep {
            thread_id,
            turn_id,
            step: idx,
        });
        cx.notify();

        let (Some(explain), Some(pid), RowEstimate::Pending) = (estimate_sql, profile_id, estimate)
        else {
            return;
        };
        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services
                        .orchestrator
                        .get_active(pid)
                        .await
                        .ok_or_else(|| "the connection is not open".to_string())?;
                    // Plain EXPLAIN plans the statement without executing it. It is sent
                    // straight to the session so it never lands in query history.
                    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
                    let opts = ExecuteOptions {
                        preview_row_cap: 4,
                        timeout_secs: ESTIMATE_TIMEOUT.as_secs(),
                        ..Default::default()
                    };
                    let session = conn.session.clone();
                    let run = tokio::spawn(async move {
                        tokio::time::timeout(
                            ESTIMATE_TIMEOUT,
                            session.execute_stream(&explain, &[], opts, tx),
                        )
                        .await
                    });
                    let mut first_cell = None;
                    while let Some(ev) = rx.recv().await {
                        if let QueryEvent::Batch { batch, .. } = ev
                            && first_cell.is_none()
                        {
                            first_cell = batch.rows.first().and_then(|r| r.cells.first()).cloned();
                        }
                    }
                    match run.await {
                        Ok(Ok(Ok(_))) => {}
                        Ok(Ok(Err(e))) => {
                            return Err(format!(
                                "the planner could not estimate it ({})",
                                e.message
                            ));
                        }
                        Ok(Err(_)) => return Err("the planner did not answer in time".to_string()),
                        Err(e) => return Err(format!("the estimate task stopped ({e})")),
                    }
                    first_cell
                        .as_ref()
                        .and_then(plan_rows_from_explain_cell)
                        .ok_or_else(|| "the planner output had no row estimate".to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(review) = this.vm.ask.review.as_mut()
                    && review.is_for(thread_id, turn_id, idx)
                {
                    review.estimate = match res {
                        Ok(Ok(rows)) => RowEstimate::Rows(rows),
                        Ok(Err(why)) => RowEstimate::NotEstimated(why),
                        Err(e) => {
                            RowEstimate::NotEstimated(format!("the estimate task stopped ({e})"))
                        }
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The text typed into the review dialog's confirmation field.
    pub(super) fn review_confirm_text(&self, cx: &Context<Self>) -> String {
        self.vm
            .ask
            .review
            .as_ref()
            .and_then(|r| r.confirm_input.as_ref())
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// A write may run only from its open review dialog, and a destructive one only once the
    /// target has been typed.
    fn review_allows_run(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        sql: &str,
        cx: &Context<Self>,
    ) -> bool {
        let Some(review) = self.vm.ask.review.as_ref() else {
            return false;
        };
        let dialog_open = self.vm.modal
            == Some(ModalKind::ReviewStep {
                thread_id,
                turn_id,
                step: idx,
            });
        if !dialog_open || !review.is_for(thread_id, turn_id, idx) {
            return false;
        }
        match describe_write(sql).confirm_word() {
            Some(word) => confirmation_matches(&self.review_confirm_text(cx), &word),
            None => true,
        }
    }

    /// "Review again" after a failure: back to the review state (confirmation cleared).
    pub(super) fn review_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = self.vm.ask.review.as_mut() {
            review.failure_acknowledged = true;
            if let Some(input) = review.confirm_input.clone() {
                input.update(cx, |inp, cx| inp.set_value("", window, cx));
            }
        }
        cx.notify();
    }

    /// Runs a reviewed write. When the engine supports it (always for PostgreSQL and SQLite;
    /// for MySQL and MariaDB only data changes, because their DDL commits implicitly) the step
    /// runs inside one transaction that is rolled back if any statement fails.
    fn run_write_step(
        &mut self,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        pid: Uuid,
        sql: String,
        cx: &mut Context<Self>,
    ) {
        self.vm.ask.write_outcomes.remove(&(turn_id, idx));
        if let Some(review) = self.vm.ask.review.as_mut() {
            review.failure_acknowledged = false;
        }
        self.set_step_status(thread_id, turn_id, idx, StepStatus::Running, cx);
        let facts = describe_write(&sql);
        let target = facts
            .target
            .clone()
            .unwrap_or_else(|| "the affected tables".to_string());
        let data_change = matches!(
            facts.verb.as_str(),
            "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "REPLACE"
        );
        let services = self.services.clone();
        let handle = self.tokio.clone();
        let row_cap = self.vm.settings.preview_row_cap;
        let byte_cap = self.vm.settings.preview_byte_cap_mb * 1024 * 1024;
        let source = self
            .vm
            .ask
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| ds_domain::QuerySource::Agent(t.agent));

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let Some(conn) = services.orchestrator.get_active(pid).await else {
                        return (
                            Err(WriteOutcome::NotStarted {
                                error: "This connection is not open. Connect it from the composer, then review the change again.".to_string(),
                            }),
                            Vec::new(),
                        );
                    };
                    let session = conn.session.clone();
                    if matches!(
                        session.transaction_state(),
                        TransactionState::Active | TransactionState::Committing
                    ) {
                        return (
                            Err(WriteOutcome::NotStarted {
                                error: "Another transaction is open on this connection, so the change was not started.".to_string(),
                            }),
                            Vec::new(),
                        );
                    }
                    let caps = session.capabilities();
                    let use_tx = caps.transactions && (data_change || caps.transactional_ddl);
                    let no_tx_reason = if !caps.transactions {
                        "this engine does not support transactions".to_string()
                    } else {
                        format!(
                            "{} commits schema changes immediately",
                            conn.profile.engine.display_name()
                        )
                    };
                    if use_tx && let Err(e) = session.begin_transaction(false).await {
                        return (
                            Err(WriteOutcome::NotStarted {
                                error: format!("Could not start a transaction: {}", e.message),
                            }),
                            Vec::new(),
                        );
                    }
                    let opts = ExecuteOptions {
                        preview_row_cap: row_cap,
                        preview_byte_cap: byte_cap,
                        timeout_secs: conn.profile.query_timeout_secs,
                        source,
                        ..Default::default()
                    };
                    let executed = services
                        .query
                        .execute_sql(
                            &conn.profile,
                            &session,
                            conn.generation,
                            &sql,
                            None,
                            true,
                            opts,
                        )
                        .await;
                    let failure = match &executed {
                        Ok(r) => r
                            .error
                            .as_ref()
                            .map(app_error_text)
                            .or_else(|| {
                                (r.status == ds_domain::QueryStatus::Cancelled)
                                    .then(|| "The statement was cancelled.".to_string())
                            }),
                        Err(e) => Some(app_error_text(e)),
                    };
                    let outcome = match (failure, use_tx) {
                        (Some(error), true) => match session.rollback_transaction().await {
                            Ok(()) => Err(WriteOutcome::RolledBack { error }),
                            Err(rb) => Err(WriteOutcome::RollbackFailed {
                                error,
                                rollback_error: rb.message,
                            }),
                        },
                        (Some(error), false) => Err(WriteOutcome::FailedWithoutTransaction {
                            error,
                            reason: no_tx_reason,
                        }),
                        (None, true) => match session.commit_transaction().await {
                            Ok(()) => executed.map_err(|e| WriteOutcome::CommitUnknown {
                                error: e.message,
                            }),
                            Err(e) if e.category == ds_domain::ErrorCategory::TransactionUnknown => {
                                Err(WriteOutcome::CommitUnknown { error: app_error_text(&e) })
                            }
                            Err(e) => Err(WriteOutcome::CommitFailed { error: app_error_text(&e) }),
                        },
                        (None, false) => executed.map_err(|e| WriteOutcome::FailedWithoutTransaction {
                            error: e.message,
                            reason: no_tx_reason,
                        }),
                    };
                    let history = services
                        .repo
                        .list_history(None, None, 100)
                        .unwrap_or_default();
                    (outcome, history)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let outcome = match res {
                    Ok((outcome, history)) => {
                        if !history.is_empty() {
                            this.vm.history = history;
                        }
                        outcome
                    }
                    Err(e) => Err(WriteOutcome::CommitUnknown {
                        error: format!("The write task stopped unexpectedly: {e}"),
                    }),
                };
                let reviewing = matches!(
                    this.vm.modal,
                    Some(ModalKind::ReviewStep { thread_id: t, turn_id: u, step: s })
                        if t == thread_id && u == turn_id && s == idx
                );
                let status = match outcome {
                    Ok(result) => {
                        this.vm.last_query_ms = Some(result.metrics.elapsed_ms);
                        if reviewing {
                            this.vm.modal = None;
                            this.vm.ask.review = None;
                        }
                        StepStatus::Done(Box::new(result))
                    }
                    Err(outcome) => {
                        let summary = outcome.summary(&target);
                        this.vm.ask.write_outcomes.insert((turn_id, idx), outcome);
                        StepStatus::Failed(summary)
                    }
                };
                this.set_step_status(thread_id, turn_id, idx, status, cx);
                this.advance_auto_steps(thread_id, turn_id, cx);
            });
        })
        .detach();
    }

    /// Asks the database to cancel the running write; its transaction then rolls back.
    pub(super) fn cancel_running_write(
        &mut self,
        profile_id: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let Some(pid) = profile_id else {
            return;
        };
        let services = self.services.clone();
        let handle = self.tokio.clone();
        self.vm.banner_info = Some("Cancelling the change…".to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _ = handle
                .spawn(async move {
                    if let Some(conn) = services.orchestrator.get_active(pid).await {
                        let _ = conn.session.cancel_active().await;
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.vm.banner_info = Some(
                    "Cancellation sent to the database. The dialog shows what happened."
                        .to_string(),
                );
                cx.notify();
            });
        })
        .detach();
    }
}

fn app_error_text(e: &ds_domain::AppError) -> String {
    match &e.error_code {
        Some(code) => format!("{} (SQLSTATE {code})", e.message),
        None => e.message.clone(),
    }
}

/// A short sidebar title from the first question.
fn thread_title(question: &str) -> String {
    let first_line = question.lines().next().unwrap_or(question).trim();
    let mut title: String = first_line.chars().take(48).collect();
    if first_line.chars().count() > 48 {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::thread_title;

    #[test]
    fn thread_titles_are_short_single_lines() {
        assert_eq!(thread_title("Revenue by region"), "Revenue by region");
        let long =
            "Show me every order placed in the last ninety days grouped by region and channel";
        let t = thread_title(long);
        assert!(t.ends_with('…'));
        assert_eq!(t.chars().count(), 49);
        assert_eq!(thread_title("First line\nsecond"), "First line");
    }
}
