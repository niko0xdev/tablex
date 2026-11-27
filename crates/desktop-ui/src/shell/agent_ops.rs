//! Conversation behaviour: asking the local agent for a plan and running approved steps.
//!
//! The agent only proposes SQL. Every step is executed by Database Studio through the query
//! service, under the policy computed by `ds_agent::step_policy` (Plan mode waits for approval,
//! Act mode auto-runs reads, writes always need review, production blocks writes).

use super::*;
use crate::state::{AgentThread, StepRun, StepStatus, ThreadTurn, TurnStatus};
use ds_agent::{
    ConversationTurn, SchemaContext, StepAccess, StepPolicy, StepResultForSummary, TableContext,
    TurnRole, build_fix_prompt, build_plan_prompt, build_summary_prompt, effective_mode,
    step_policy,
};
use ds_domain::{AgentMode, Environment};
use std::time::Duration;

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
                    "Install Claude Code, Codex CLI, OpenCode, or Gemini CLI, sign in with its own CLI, then re-scan in Settings › AI & agents."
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
        let mode = effective_mode(self.vm.ask.mode, env);
        let turn = ThreadTurn {
            id: Uuid::new_v4(),
            question: question.clone(),
            asked_at: Utc::now(),
            status: TurnStatus::Planning,
            plan: None,
            steps: Vec::new(),
            summary: None,
            summary_follow_ups: Vec::new(),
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
        let services = self.services.clone();
        let handle = self.tokio.clone();

        cx.spawn(async move |this, cx| {
            let res = handle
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
                    // Enrich with live column metadata when the profile is connected.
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
                    let prompt = build_plan_prompt(&turn.question, &schema, &history);
                    ds_agent::ask_agent(&agent, &prompt, timeout).await
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let (env, readonly) = this.thread_guard(thread.profile_id);
                let mode = effective_mode(thread.mode, env);
                if let Some(t) = this.vm.ask.thread_mut(thread_id)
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
                        Ok(Err(e)) => {
                            turn.status = TurnStatus::Failed {
                                remediation: e.remediation_for(agent_kind_of(&thread)),
                                message: e.to_string(),
                            };
                        }
                        Err(e) => {
                            turn.status = TurnStatus::Failed {
                                message: format!("The agent task stopped unexpectedly: {e}"),
                                remediation: None,
                            };
                        }
                    }
                }
                cx.notify();
                this.advance_auto_steps(thread_id, turn_id, cx);
            });
        })
        .detach();
    }

    pub(super) fn retry_turn(&mut self, thread_id: Uuid, turn_id: Uuid, cx: &mut Context<Self>) {
        if let Some(t) = self.vm.ask.thread_mut(thread_id)
            && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
        {
            turn.status = TurnStatus::Planning;
            turn.plan = None;
            turn.steps.clear();
            turn.summary = None;
        }
        cx.notify();
        self.plan_turn(thread_id, turn_id, cx);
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
        self.set_step_status(thread_id, turn_id, idx, StepStatus::Running, cx);

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let row_cap = self.vm.settings.preview_row_cap;
        let byte_cap = self.vm.settings.preview_byte_cap_mb * 1024 * 1024;
        let sql = step.sql.clone();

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
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move { ds_agent::summarise(&agent, &prompt, timeout).await })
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

    /// Asks the agent to fix the SQL in the active editor tab after an error; the
    /// proposal lands in a new thread so the user reviews it like any other plan.
    pub(super) fn ask_agent_to_fix(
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
        let profile = pid.and_then(|id| self.vm.profiles.iter().find(|p| p.id == id).cloned());
        let tables = pid
            .map(|p| self.cached_schema_tables(p))
            .unwrap_or_default();
        let schema = SchemaContext {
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
        };
        let prompt = build_fix_prompt(&sql, &error_message, &schema);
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
        };
        let turn_id = turn.id;
        let thread = AgentThread {
            id: Uuid::new_v4(),
            title: "Fix a failing query".to_string(),
            profile_id: pid,
            agent: agent.kind,
            mode,
            created_at: Utc::now(),
            turns: vec![turn],
        };
        let thread_id = thread.id;
        self.vm.ask.threads.insert(0, thread);
        self.vm.ask.active_thread_id = Some(thread_id);
        self.vm.route = Some(AppRoute::Ask);
        let _ = window;
        cx.notify();

        let timeout = Duration::from_secs(self.vm.settings.ai.timeout_secs.max(30));
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move { ds_agent::ask_agent(&agent, &prompt, timeout).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (env, readonly) = this.thread_guard(pid);
                if let Some(t) = this.vm.ask.thread_mut(thread_id)
                    && let Some(turn) = t.turns.iter_mut().find(|x| x.id == turn_id)
                {
                    match res {
                        Ok(Ok(plan)) => {
                            turn.steps = plan
                                .steps
                                .iter()
                                .map(|s| StepRun {
                                    policy: step_policy(s, AgentMode::Plan, env, readonly),
                                    status: StepStatus::Proposed,
                                    show_sql: true,
                                })
                                .collect();
                            turn.plan = Some(plan);
                            turn.status = TurnStatus::Ready;
                        }
                        Ok(Err(e)) => {
                            turn.status = TurnStatus::Failed {
                                remediation: e.remediation(),
                                message: e.to_string(),
                            };
                        }
                        Err(e) => {
                            turn.status = TurnStatus::Failed {
                                message: format!("The agent task stopped unexpectedly: {e}"),
                                remediation: None,
                            };
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn agent_kind_of(thread: &AgentThread) -> ds_domain::AgentKind {
    thread.agent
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
