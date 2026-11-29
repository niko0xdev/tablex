//! Record trace page: paste an ID, email, order number, or UUID from a ticket to locate
//! the starting row, follow foreign-key relations (parents and children), inspect a
//! chronological timeline of timestamps, and copy redacted Markdown evidence.

use super::data::{page_button, tint_pill, tint_pill_icon};
use super::settings::{PageInput, page_input_value, select_pill};
use super::*;
use crate::state::{TraceLookupMatch, TraceLookupPhase, TraceSideTab, TraceState};
use ds_design_system::{ButtonTone, sizes, type_scale};
use ds_domain::{
    AppError, ConnectionProfile, Environment, ErrorCategory, ExecuteOptions, QuerySource,
    QueryStatus, TableMeta,
};
use ds_engine::ReadCancel;
use ds_investigate::{
    Direction, EdgeOutcome, EdgeStatus, EvidenceContext, Limits, LookupCoverage, PlanContext,
    QueryLogEntry, TableKey, Trace, TraceRow, evidence_markdown, is_secret_column,
    lookup_candidates, lookup_query, parse_probe, relations, timeline,
};
use gpui_kit::ClickEvent;
use std::time::Instant;

const PROBE_KEY: &str = "trace-probe";
const MAX_TABLES_TO_DESCRIBE: usize = 200;

fn masked_value(column: &str, value: &TypedValue) -> String {
    if is_secret_column(column) && !value.is_null() {
        "[redacted]".to_string()
    } else {
        value.display_truncated(160)
    }
}

/// Read limits for a profile: its own query timeout, within Record trace's caps (10 s on
/// Production, 30 s elsewhere).
fn trace_limits(profile: &ConnectionProfile) -> Limits {
    Limits::for_environment(profile.environment, profile.query_timeout_secs)
}

fn search_stopped() -> AppError {
    AppError::cancelled("The search was stopped before it finished.")
}

fn format_env_label(env: Environment) -> &'static str {
    match env {
        Environment::Local => "Local",
        Environment::Dev => "Dev",
        Environment::Staging => "Staging",
        Environment::Production => "Production",
    }
}

fn on_probe_enter(this: &mut StudioShell, _window: &mut Window, cx: &mut Context<StudioShell>) {
    this.start_trace_lookup(cx);
}

impl StudioShell {
    fn trace_state(&self, pid: Uuid) -> Option<&TraceState> {
        self.vm.trace_by_profile.get(&pid)
    }

    pub(super) fn start_trace_lookup(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.selected_profile().cloned() else {
            self.vm.banner_error = Some(("Choose a connection first.".to_string(), None));
            cx.notify();
            return;
        };
        let pid = profile.id;
        if !self.vm.active_profile_ids.contains(&pid) {
            self.vm.banner_error = Some((
                format!("Connect to '{}' before running Record trace.", profile.name),
                None,
            ));
            cx.notify();
            return;
        }

        let raw_probe = page_input_value(cx, PROBE_KEY);
        let Some(probe) = parse_probe(&raw_probe) else {
            let state = self.vm.trace_by_profile.entry(pid).or_default();
            state.probe = raw_probe;
            state.phase = TraceLookupPhase::Failed(
                "Enter an ID, email, UUID, or reference (single line, up to 256 characters)."
                    .to_string(),
            );
            cx.notify();
            return;
        };

        let limits = trace_limits(&profile);
        let production = profile.environment.is_production();
        let state = self.vm.trace_by_profile.entry(pid).or_default();
        // A superseded lookup and the old trace's relation reads stop now rather than
        // keep reading on the shared session.
        state.stop_reads();
        let cancel = ReadCancel::new();
        state.lookup_cancel = Some(cancel.clone());
        state.lookup_seq = state.lookup_seq.wrapping_add(1);
        let expected_lookup_seq = state.lookup_seq;
        state.trace_seq = state.trace_seq.wrapping_add(1);
        state.probe = raw_probe.trim().to_string();
        state.phase = TraceLookupPhase::Searching;
        state.matches.clear();
        state.lookup_log.clear();
        state.trace = None;
        state.selected_node = None;
        state.coverage = None;
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let engine = profile.engine;

        cx.spawn(async move |this, cx| {
            let outcome = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Connection is not active.",
                        )
                    })?;

                    let namespaces = services
                        .metadata
                        .list_namespaces(pid, conn.generation, &conn.session, false)
                        .await?;
                    let target_ns: Vec<_> = {
                        let non_sys: Vec<_> = namespaces
                            .iter()
                            .filter(|n| !n.is_system)
                            .map(|n| n.name.clone())
                            .collect();
                        if non_sys.is_empty() {
                            namespaces.into_iter().map(|n| n.name).collect()
                        } else {
                            non_sys
                        }
                    };

                    // Every table listed is counted, so a search cut by the table limit or
                    // by metadata errors is reported as partial, never as empty.
                    let mut coverage = LookupCoverage {
                        table_limit: MAX_TABLES_TO_DESCRIBE,
                        ..LookupCoverage::default()
                    };
                    let mut tables: Vec<TableMeta> = Vec::new();
                    for ns in target_ns {
                        if cancel.is_cancelled() {
                            return Err(search_stopped());
                        }
                        let objs = match services
                            .metadata
                            .list_objects(pid, conn.generation, &ns, &conn.session, false)
                            .await
                        {
                            Ok(objs) => objs,
                            Err(e) => {
                                coverage.namespaces_failed.push((ns.clone(), e.message));
                                continue;
                            }
                        };
                        for obj in objs {
                            if obj.kind != ds_domain::SchemaObjectKind::Table {
                                continue;
                            }
                            coverage.tables_listed += 1;
                            if coverage.tables_described + coverage.tables_failed.len()
                                >= MAX_TABLES_TO_DESCRIBE
                            {
                                coverage.tables_over_limit += 1;
                                continue;
                            }
                            if cancel.is_cancelled() {
                                return Err(search_stopped());
                            }
                            match services
                                .metadata
                                .describe_table(
                                    pid,
                                    conn.generation,
                                    &obj.namespace,
                                    &obj.name,
                                    &conn.session,
                                    false,
                                )
                                .await
                            {
                                Ok(meta) => {
                                    coverage.tables_described += 1;
                                    tables.push(meta);
                                }
                                Err(e) => coverage
                                    .tables_failed
                                    .push((TableKey::new(&obj.namespace, &obj.name), e.message)),
                            }
                        }
                    }

                    let rels = relations(&tables);
                    let search =
                        lookup_candidates(&tables, &probe, production, limits.lookup_columns);
                    coverage.candidate_columns = search.total;
                    coverage.columns_searched = search.candidates.len();

                    let mut matches = Vec::new();
                    let mut log = Vec::new();

                    for cand in search.candidates {
                        if cancel.is_cancelled() {
                            return Err(search_stopped());
                        }
                        let query = match lookup_query(
                            profile.engine,
                            &tables,
                            &cand,
                            &probe,
                            limits.lookup_rows,
                        ) {
                            Ok(q) => q,
                            Err(e) => {
                                coverage.reads_failed += 1;
                                matches.push(TraceLookupMatch {
                                    candidate: cand,
                                    rows: Vec::new(),
                                    more: false,
                                    elapsed_ms: 0,
                                    sql: String::new(),
                                    error: Some(e.message),
                                });
                                continue;
                            }
                        };

                        let started = Instant::now();
                        let opts = ExecuteOptions {
                            generation: conn.generation,
                            preview_row_cap: query.row_limit + 1,
                            timeout_secs: limits.timeout_secs,
                            source: Some(QuerySource::Trace),
                            ..ExecuteOptions::default()
                        };
                        let label = format!("{}.{}", cand.table.display(), cand.column);
                        let display_sql = query.display_sql();
                        match services
                            .query
                            .execute_read(
                                &profile,
                                &conn.session,
                                conn.generation,
                                &query.sql,
                                &query.params,
                                opts,
                                Some(&cancel),
                            )
                            .await
                        {
                            Ok(res)
                                if res.status == QueryStatus::Cancelled
                                    && cancel.is_cancelled() =>
                            {
                                return Err(search_stopped());
                            }
                            Ok(res) => {
                                let elapsed_ms = res
                                    .metrics
                                    .elapsed_ms
                                    .max(started.elapsed().as_millis() as u64);
                                if let Some(err) = res.error {
                                    coverage.reads_failed += 1;
                                    log.push(QueryLogEntry {
                                        label,
                                        sql: display_sql.clone(),
                                        rows: 0,
                                        elapsed_ms,
                                        error: Some(err.message.clone()),
                                    });
                                    matches.push(TraceLookupMatch {
                                        candidate: cand,
                                        rows: Vec::new(),
                                        more: false,
                                        elapsed_ms,
                                        sql: display_sql,
                                        error: Some(err.message),
                                    });
                                    continue;
                                }
                                let mut rows = Vec::new();
                                let mut more = false;
                                if let Some(set) = res.result_sets.into_iter().next() {
                                    let cols: Vec<String> =
                                        set.columns.into_iter().map(|c| c.name).collect();
                                    more = set.rows.len() > query.row_limit;
                                    for r in set.rows.into_iter().take(query.row_limit) {
                                        rows.push(TraceRow::new(
                                            cand.table.clone(),
                                            cols.clone(),
                                            r.cells,
                                            &tables,
                                        ));
                                    }
                                }
                                let count = rows.len();
                                log.push(QueryLogEntry {
                                    label,
                                    sql: display_sql.clone(),
                                    rows: count,
                                    elapsed_ms,
                                    error: None,
                                });
                                if !rows.is_empty() {
                                    matches.push(TraceLookupMatch {
                                        candidate: cand,
                                        rows,
                                        more,
                                        elapsed_ms,
                                        sql: display_sql,
                                        error: None,
                                    });
                                }
                            }
                            Err(e) => {
                                coverage.reads_failed += 1;
                                let elapsed_ms = started.elapsed().as_millis() as u64;
                                log.push(QueryLogEntry {
                                    label,
                                    sql: display_sql.clone(),
                                    rows: 0,
                                    elapsed_ms,
                                    error: Some(e.message.clone()),
                                });
                                matches.push(TraceLookupMatch {
                                    candidate: cand,
                                    rows: Vec::new(),
                                    more: false,
                                    elapsed_ms,
                                    sql: display_sql,
                                    error: Some(e.message),
                                });
                            }
                        }
                    }

                    Ok::<_, ds_domain::AppError>((
                        conn.generation,
                        tables,
                        rels,
                        coverage,
                        matches,
                        log,
                    ))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let state = this.vm.trace_by_profile.entry(pid).or_default();
                if state.lookup_seq != expected_lookup_seq {
                    return;
                }
                state.lookup_cancel = None;
                match outcome {
                    Ok(Ok((generation, tables, rels, coverage, matches, log))) => {
                        state.generation = generation;
                        state.tables = tables;
                        state.relations = rels;
                        state.coverage = Some(coverage);
                        state.lookup_log = log;
                        state.phase = TraceLookupPhase::Done;
                        state.matches = matches;

                        // If there is exactly one matching row across all candidates, open it
                        // straight into the trace graph so the user sees relations immediately.
                        let total_rows: usize = state.matches.iter().map(|m| m.rows.len()).sum();
                        if total_rows == 1
                            && let Some(first_row) =
                                state.matches.iter().find_map(|m| m.rows.first().cloned())
                        {
                            let ctx = PlanContext {
                                tables: &state.tables,
                                relations: &state.relations,
                                engine,
                                production,
                                limits,
                            };
                            let mut trace = Trace::new(first_row, &ctx);
                            for entry in &state.lookup_log {
                                trace.record(entry.clone());
                            }
                            state.trace_seq = state.trace_seq.wrapping_add(1);
                            state.trace = Some(trace);
                            state.selected_node = Some(0);
                        }
                    }
                    Ok(Err(e)) if e.category == ErrorCategory::Cancelled => {
                        state.phase = TraceLookupPhase::Cancelled;
                    }
                    Ok(Err(e)) => {
                        state.phase = TraceLookupPhase::Failed(e.message);
                    }
                    Err(e) => {
                        state.phase = TraceLookupPhase::Failed(format!("Lookup failed: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Stops every Record trace read while the page is not shown. Called on each render
    /// of another page; cheap once nothing is running.
    pub(super) fn stop_trace_reads(&mut self) {
        for state in self.vm.trace_by_profile.values_mut() {
            state.stop_reads();
        }
    }

    fn begin_trace_from_row(&mut self, pid: Uuid, row: TraceRow, cx: &mut Context<Self>) {
        let Some(profile) = self.vm.profiles.iter().find(|p| p.id == pid).cloned() else {
            return;
        };
        let limits = trace_limits(&profile);
        let production = profile.environment.is_production();
        let state = self.vm.trace_by_profile.entry(pid).or_default();
        state.stop_trace_reads();
        let ctx = PlanContext {
            tables: &state.tables,
            relations: &state.relations,
            engine: profile.engine,
            production,
            limits,
        };
        let mut trace = Trace::new(row, &ctx);
        for entry in &state.lookup_log {
            trace.record(entry.clone());
        }
        state.trace_seq = state.trace_seq.wrapping_add(1);
        state.trace = Some(trace);
        state.selected_node = Some(0);
        cx.notify();
    }

    fn expand_trace_edge(
        &mut self,
        pid: Uuid,
        node_id: usize,
        edge_idx: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.vm.profiles.iter().find(|p| p.id == pid).cloned() else {
            return;
        };
        let limits = trace_limits(&profile);
        let production = profile.environment.is_production();
        let Some(state) = self.vm.trace_by_profile.get_mut(&pid) else {
            return;
        };
        let expected_trace_seq = state.trace_seq;
        let planned_generation = state.generation;
        let cancel = state
            .trace_cancel
            .get_or_insert_with(ReadCancel::new)
            .clone();
        let Some(trace) = state.trace.as_mut() else {
            return;
        };
        let Some(edge_label) = trace.edge(node_id, edge_idx).map(|e| e.plan.label()) else {
            return;
        };
        let Some(query) = trace.start_edge(node_id, edge_idx) else {
            return;
        };
        let tables = state.tables.clone();
        let engine = profile.engine;
        let display_sql = query.display_sql();
        let row_limit = query.row_limit;
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Connection is not active.",
                        )
                    })?;
                    // Tables and relations were described under `planned_generation`; after
                    // a reconnect the schema may differ, so the plan is not trusted.
                    if conn.generation != planned_generation {
                        return Err(ds_domain::AppError::new(
                            ds_domain::ErrorCategory::Conflict,
                            "The connection was reopened after this trace was planned. Search again to refresh the schema.",
                        ));
                    }
                    let opts = ExecuteOptions {
                        generation: conn.generation,
                        preview_row_cap: query.row_limit + 1,
                        timeout_secs: limits.timeout_secs,
                        source: Some(QuerySource::Trace),
                        ..ExecuteOptions::default()
                    };
                    let exec = services
                        .query
                        .execute_read(
                            &profile,
                            &conn.session,
                            conn.generation,
                            &query.sql,
                            &query.params,
                            opts,
                            Some(&cancel),
                        )
                        .await?;
                    Ok::<_, ds_domain::AppError>(exec)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.vm.trace_by_profile.get_mut(&pid) else {
                    return;
                };
                if state.trace_seq != expected_trace_seq {
                    return;
                }
                let elapsed_fallback = started.elapsed().as_millis() as u64;
                let Some(trace) = state.trace.as_mut() else {
                    return;
                };
                match res {
                    Ok(Ok(exec)) => {
                        let elapsed_ms = exec.metrics.elapsed_ms.max(elapsed_fallback);
                        if let Some(err) = exec.error {
                            trace.fail_edge(node_id, edge_idx, err.message.clone());
                            trace.record(QueryLogEntry {
                                label: edge_label,
                                sql: display_sql,
                                rows: 0,
                                elapsed_ms,
                                error: Some(err.message),
                            });
                        } else {
                            let target_table = trace
                                .edge(node_id, edge_idx)
                                .map(|e| e.plan.target().clone());
                            let mut rows = Vec::new();
                            if let (Some(table_key), Some(set)) =
                                (target_table, exec.result_sets.into_iter().next())
                            {
                                let cols: Vec<String> =
                                    set.columns.into_iter().map(|c| c.name).collect();
                                for r in set.rows {
                                    rows.push(TraceRow::new(
                                        table_key.clone(),
                                        cols.clone(),
                                        r.cells,
                                        &tables,
                                    ));
                                }
                            }
                            let count = rows.len().min(row_limit);
                            let ctx = PlanContext {
                                tables: &state.tables,
                                relations: &state.relations,
                                engine,
                                production,
                                limits,
                            };
                            trace.finish_edge(node_id, edge_idx, rows, &ctx);
                            trace.record(QueryLogEntry {
                                label: edge_label,
                                sql: display_sql,
                                rows: count,
                                elapsed_ms,
                                error: None,
                            });
                        }
                    }
                    Ok(Err(e)) => {
                        trace.fail_edge(node_id, edge_idx, e.message.clone());
                        trace.record(QueryLogEntry {
                            label: edge_label,
                            sql: display_sql,
                            rows: 0,
                            elapsed_ms: elapsed_fallback,
                            error: Some(e.message),
                        });
                    }
                    Err(e) => {
                        let msg = format!("Trace task failed: {e}");
                        trace.fail_edge(node_id, edge_idx, msg.clone());
                        trace.record(QueryLogEntry {
                            label: edge_label,
                            sql: display_sql,
                            rows: 0,
                            elapsed_ms: elapsed_fallback,
                            error: Some(msg),
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_trace_evidence(&mut self, pid: Uuid, cx: &mut Context<Self>) {
        let Some(profile) = self.vm.profiles.iter().find(|p| p.id == pid) else {
            return;
        };
        let Some(state) = self.trace_state(pid) else {
            return;
        };
        let Some(trace) = &state.trace else {
            return;
        };
        let events = timeline(trace);
        let ctx = EvidenceContext {
            connection: profile.name.clone(),
            engine: profile.engine.display_name().to_string(),
            environment: format_env_label(profile.environment).to_string(),
            readonly: profile.readonly,
            captured_at: Utc::now(),
            probe: (!state.probe.is_empty()).then(|| state.probe.clone()),
            lookup: state.coverage.clone(),
        };
        let md = evidence_markdown(&ctx, trace, &events);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(md));
        self.vm.banner_info = Some("Evidence Markdown copied to clipboard.".to_string());
        cx.notify();
    }

    pub(super) fn render_trace(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(profile) = self.selected_profile().cloned() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(state_banner(
                    t,
                    SemanticTone::Neutral,
                    "No connection selected",
                    "Choose or add a connection in the left rail to trace a record.",
                    None,
                ));
        };

        let pid = profile.id;
        let connected = self.vm.active_profile_ids.contains(&pid);
        let production = profile.environment.is_production();
        let limits = trace_limits(&profile);
        let state = self.trace_state(pid);
        let has_trace = state.and_then(|s| s.trace.as_ref()).is_some();
        let searching = matches!(state.map(|s| &s.phase), Some(TraceLookupPhase::Searching));

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::HEADING_1))
                                    .line_height(px(28.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child("Record trace"),
                            )
                            .when(production, |el| {
                                el.child(tint_pill_icon(
                                    IconName::ShieldAlert,
                                    format!(
                                        "Production · indexed only · {}s timeout",
                                        limits.timeout_secs
                                    ),
                                    t.prod_bg,
                                    t.prod_fg,
                                    type_scale::CAPTION,
                                    22.0,
                                    9.0,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child(format!(
                                "Search {} by ID, email, UUID, or reference and walk foreign-key relations.",
                                profile.name
                            )),
                    ),
            )
            .when(has_trace, |el| {
                el.child(
                    page_button(
                        t,
                        ButtonTone::Secondary,
                        Some(IconName::Copy),
                        "Copy evidence",
                        sizes::ELEMENT_MD,
                        false,
                    )
                    .id("trace-copy-evidence")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.copy_trace_evidence(pid, cx);
                    })),
                )
                .child(
                    page_button(
                        t,
                        ButtonTone::Ghost,
                        None,
                        "Back to matches",
                        sizes::ELEMENT_MD,
                        false,
                    )
                    .id("trace-back-matches")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(s) = this.vm.trace_by_profile.get_mut(&pid) {
                            s.stop_trace_reads();
                            s.trace_seq = s.trace_seq.wrapping_add(1);
                            s.trace = None;
                            s.selected_node = None;
                        }
                        cx.notify();
                    })),
                )
            });

        if !connected {
            let prof_for_connect = profile.clone();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .p(px(24.0))
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .max_w(px(460.0))
                                .w_full()
                                .p(px(20.0))
                                .rounded(px(radii::CONTAINER))
                                .bg(t.surface_raised)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::HEADING_2))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(format!("Connect to {} to trace records", profile.name)),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .text_color(t.text_secondary)
                                        .child("Record trace runs bounded, parameterised read-only queries against the live schema."),
                                )
                                .child(
                                    div().flex().gap(px(8.0)).child(
                                        page_button(
                                            t,
                                            ButtonTone::Primary,
                                            Some(IconName::Plug),
                                            "Connect",
                                            sizes::ELEMENT_MD,
                                            false,
                                        )
                                        .id("trace-connect-btn")
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.connect_profile(prof_for_connect.clone(), cx);
                                        })),
                                    ),
                                ),
                        ),
                );
        }

        let search_bar = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.0))
                    .h(px(sizes::ELEMENT_LG))
                    .px(px(12.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(lucide(IconName::Search, 15.0, t.text_muted))
                    .child(div().flex_1().min_w_0().child(PageInput {
                        key: PROBE_KEY,
                        placeholder: "Paste an ID, email, UUID, or order number…",
                        icon: None,
                        shell: cx.weak_entity(),
                        on_enter: Some(on_probe_enter),
                        plain: true,
                    })),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Primary,
                    Some(if searching {
                        IconName::LoaderCircle
                    } else {
                        IconName::Search
                    }),
                    if searching {
                        "Searching…"
                    } else {
                        "Find record"
                    },
                    sizes::ELEMENT_LG,
                    searching,
                )
                .id("trace-find-btn")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.start_trace_lookup(cx);
                })),
            );

        let body: AnyElement = if let Some(s) = state
            && let Some(trace) = s.trace.as_ref()
        {
            self.render_active_trace(t, pid, s, trace, cx)
        } else {
            self.render_lookup_results(t, pid, state, cx)
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .p(px(24.0))
            .overflow_hidden()
            .child(header)
            .child(search_bar)
            .child(div().flex_1().min_h_0().child(body))
    }

    fn render_lookup_results(
        &self,
        t: &AstryxTokens,
        pid: Uuid,
        state: Option<&TraceState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = state else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(state_banner(
                    t,
                    SemanticTone::Neutral,
                    "Ready to search",
                    "Paste a value from a ticket or log above. Production searches only indexed columns.",
                    None,
                ))
                .into_any_element();
        };

        match &state.phase {
            TraceLookupPhase::Idle => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(state_banner(
                    t,
                    SemanticTone::Neutral,
                    "Ready to search",
                    "Paste a value from a ticket or log above. Production searches only indexed columns.",
                    None,
                ))
                .into_any_element(),
            TraceLookupPhase::Searching => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(state_banner(
                    t,
                    SemanticTone::Accent,
                    "Searching candidate columns…",
                    "Running bounded, parameterised read-only queries across matching key columns.",
                    None,
                ))
                .into_any_element(),
            TraceLookupPhase::Cancelled => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(state_banner(
                    t,
                    SemanticTone::Warning,
                    "Search stopped",
                    "The search was stopped before it finished, so it has no results. Search again to see matches.",
                    None,
                ))
                .into_any_element(),
            TraceLookupPhase::Failed(err) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(state_banner(
                    t,
                    SemanticTone::Danger,
                    "Lookup failed",
                    err.clone(),
                    None,
                ))
                .into_any_element(),
            TraceLookupPhase::Done => {
                let mut list = div()
                    .id("trace-matches-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(12.0));

                let production = self
                    .vm
                    .profiles
                    .iter()
                    .find(|p| p.id == pid)
                    .is_some_and(|p| p.environment.is_production());
                let hit_rows: usize = state.matches.iter().map(|m| m.rows.len()).sum();
                let coverage = state.coverage.clone().unwrap_or_default();
                let gaps = coverage.gaps();
                let summary = format!(
                    "{} for '{}' · {} matching row(s)",
                    coverage.summary(),
                    state.probe,
                    hit_rows
                );
                list = list.child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child(summary),
                );

                // Only a complete search may say nothing matched; a partial one says where
                // the value may still be.
                if !gaps.is_empty() {
                    let (title, lead) = if hit_rows == 0 {
                        (
                            "No match in the columns searched",
                            "The search was partial, so the value may still exist elsewhere: ",
                        )
                    } else {
                        (
                            "Partial search",
                            "Other rows may hold the value: ",
                        )
                    };
                    list = list.child(state_banner(
                        t,
                        SemanticTone::Warning,
                        title,
                        format!("{lead}{}.", gaps.join("; ")),
                        None,
                    ));
                } else if hit_rows == 0 && coverage.candidate_columns == 0 {
                    list = list.child(state_banner(
                        t,
                        SemanticTone::Neutral,
                        "No column can hold this value",
                        if production {
                            "No indexed key or identifier column of a compatible type was found. Production searches only indexed columns."
                        } else {
                            "No key or identifier column of a compatible type was found."
                        },
                        None,
                    ));
                } else if hit_rows == 0 {
                    list = list.child(state_banner(
                        t,
                        SemanticTone::Neutral,
                        "No matching rows found",
                        "Every candidate column was searched. Try another ID, email, or UUID.",
                        None,
                    ));
                }

                for (m_idx, m) in state.matches.iter().enumerate() {
                    if let Some(err) = &m.error {
                        list = list.child(state_banner(
                            t,
                            SemanticTone::Warning,
                            format!("{}.{} failed", m.candidate.table.display(), m.candidate.column),
                            err.clone(),
                            None,
                        ));
                        continue;
                    }
                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(12.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.surface_raised)
                        .border_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(lucide(IconName::Table, 14.0, t.text_secondary))
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(format!(
                                            "{}.{}",
                                            m.candidate.table.display(),
                                            m.candidate.column
                                        )),
                                )
                                .child(tint_pill(
                                    m.candidate.reason.label(),
                                    t.surface,
                                    t.text_secondary,
                                    type_scale::CAPTION,
                                    20.0,
                                    8.0,
                                ))
                                .when(m.more, |el| {
                                    el.child(tint_pill(
                                        "More rows exist",
                                        t.warning_bg,
                                        t.warning,
                                        type_scale::CAPTION,
                                        20.0,
                                        8.0,
                                    ))
                                })
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(t.text_muted)
                                        .child(format!("{} ms", m.elapsed_ms)),
                                ),
                        );

                    let hover = t.surface_hover;
                    for (r_idx, row) in m.rows.iter().enumerate() {
                        let row_clone = row.clone();
                        let preview_cols: String = row
                            .columns
                            .iter()
                            .zip(&row.values)
                            .take(4)
                            .map(|(c, v)| format!("{c}: {}", masked_value(c, v)))
                            .collect::<Vec<_>>()
                            .join("  ·  ");

                        card = card.child(
                            div()
                                .id(SharedString::from(format!("trace-match-{m_idx}-{r_idx}")))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .p(px(8.0))
                                .rounded(px(radii::ELEMENT))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.border)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.begin_trace_from_row(pid, row_clone.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(type_scale::LABEL))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.text_primary)
                                                .child(row.key_label()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(type_scale::CAPTION))
                                                .text_color(t.text_secondary)
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(preview_cols),
                                        ),
                                )
                                .child(tint_pill(
                                    "Trace",
                                    t.info_bg,
                                    t.info,
                                    type_scale::CAPTION,
                                    22.0,
                                    9.0,
                                )),
                        );
                    }
                    list = list.child(card);
                }

                list.into_any_element()
            }
        }
    }

    fn render_active_trace(
        &self,
        t: &AstryxTokens,
        pid: Uuid,
        state: &TraceState,
        trace: &Trace,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_id = state.selected_node.unwrap_or(0);
        let events = timeline(trace);

        let mut tree = div()
            .id("trace-tree-scroll")
            .flex_1()
            .min_w(px(360.0))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .pr(px(4.0));

        for (node_id, indent) in trace.order() {
            let Some(node) = trace.nodes.get(node_id) else {
                continue;
            };
            let is_selected = node_id == selected_id;
            let via_text = match &node.via {
                Some((_, label)) => format!("via {label}"),
                None => "Starting row".to_string(),
            };
            let summary_cells: String = node
                .row
                .columns
                .iter()
                .zip(&node.row.values)
                .take(5)
                .map(|(c, v)| format!("{c}: {}", masked_value(c, v)))
                .collect::<Vec<_>>()
                .join("  ·  ");

            let mut card = div()
                .id(SharedString::from(format!("trace-node-{node_id}")))
                .ml(px((indent.min(6) as f32) * 18.0))
                .p(px(12.0))
                .rounded(px(radii::CONTAINER))
                .bg(if is_selected {
                    t.surface_raised
                } else {
                    t.surface
                })
                .border_1()
                .border_color(if is_selected { t.accent } else { t.border })
                .flex()
                .flex_col()
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(s) = this.vm.trace_by_profile.get_mut(&pid) {
                        s.selected_node = Some(node_id);
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(lucide(IconName::Table, 14.0, t.accent))
                        .child(
                            div()
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(format!(
                                    "{} · {}",
                                    node.row.table.display(),
                                    node.row.key_label()
                                )),
                        )
                        .child(tint_pill(
                            via_text,
                            t.surface_raised,
                            t.text_secondary,
                            type_scale::CAPTION,
                            20.0,
                            8.0,
                        )),
                )
                .child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(summary_cells),
                );

            if !node.edges.is_empty() {
                let mut edges_wrap = div().flex().flex_wrap().gap(px(6.0));
                for (edge_idx, edge) in node.edges.iter().enumerate() {
                    let dir_icon = match edge.plan.direction {
                        Direction::Parent => IconName::ArrowUpRight,
                        Direction::Child => IconName::ArrowDownLeft,
                    };
                    let label = edge.plan.label();
                    match (&edge.plan.outcome, &edge.status) {
                        (EdgeOutcome::Skipped(reason), _) => {
                            edges_wrap = edges_wrap.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(t.surface_raised)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_muted)
                                    .child(lucide(dir_icon, 12.0, t.text_muted))
                                    .child(format!("{label} · {reason}")),
                            );
                        }
                        (EdgeOutcome::Ready(_), EdgeStatus::NotLoaded) => {
                            let hover = t.surface_hover;
                            edges_wrap = edges_wrap.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "trace-edge-{node_id}-{edge_idx}"
                                    )))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .h(px(24.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .bg(t.info_bg)
                                    .text_size(px(type_scale::CAPTION))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.info)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.expand_trace_edge(pid, node_id, edge_idx, cx);
                                    }))
                                    .child(lucide(dir_icon, 12.0, t.info))
                                    .child(label),
                            );
                        }
                        (EdgeOutcome::Ready(_), EdgeStatus::Loading) => {
                            edges_wrap = edges_wrap.child(tint_pill_icon(
                                IconName::LoaderCircle,
                                format!("{label}…"),
                                t.info_bg,
                                t.info,
                                type_scale::CAPTION,
                                24.0,
                                10.0,
                            ));
                        }
                        (EdgeOutcome::Ready(_), EdgeStatus::Loaded { nodes, more }) => {
                            let suffix = if *more {
                                format!("{label} · {}+ rows", nodes.len())
                            } else {
                                format!("{label} · {} row(s)", nodes.len())
                            };
                            edges_wrap = edges_wrap.child(tint_pill_icon(
                                IconName::CircleCheck,
                                suffix,
                                t.success_bg,
                                t.success,
                                type_scale::CAPTION,
                                24.0,
                                10.0,
                            ));
                        }
                        (EdgeOutcome::Ready(_), EdgeStatus::Failed(err)) => {
                            edges_wrap = edges_wrap.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "trace-edge-retry-{node_id}-{edge_idx}"
                                    )))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .h(px(24.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .bg(t.danger_bg)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.danger)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.expand_trace_edge(pid, node_id, edge_idx, cx);
                                    }))
                                    .child(lucide(IconName::CircleX, 12.0, t.danger))
                                    .child(format!("{label} · {err} (retry)")),
                            );
                        }
                    }
                }
                card = card.child(edges_wrap);
            }

            if node.depth_limited {
                card = card.child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_muted)
                        .child("Depth limit reached (max 4 hops)."),
                );
            }

            tree = tree.child(card);
        }

        let side_tabs = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                select_pill(
                    t,
                    format!("Timeline ({})", events.len()),
                    state.side_tab == TraceSideTab::Timeline,
                )
                .id("trace-tab-timeline")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(s) = this.vm.trace_by_profile.get_mut(&pid) {
                        s.side_tab = TraceSideTab::Timeline;
                    }
                    cx.notify();
                })),
            )
            .child(
                select_pill(t, "Row details", state.side_tab == TraceSideTab::RowDetails)
                    .id("trace-tab-row")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(s) = this.vm.trace_by_profile.get_mut(&pid) {
                            s.side_tab = TraceSideTab::RowDetails;
                        }
                        cx.notify();
                    })),
            )
            .child(
                select_pill(
                    t,
                    format!("Reads ({})", trace.log.len()),
                    state.side_tab == TraceSideTab::Reads,
                )
                .id("trace-tab-reads")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(s) = this.vm.trace_by_profile.get_mut(&pid) {
                        s.side_tab = TraceSideTab::Reads;
                    }
                    cx.notify();
                })),
            );

        let side_content: AnyElement = match state.side_tab {
            TraceSideTab::Timeline => {
                let mut col = div()
                    .id("trace-timeline-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.0));
                if events.is_empty() {
                    col = col.child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_muted)
                            .child("No timestamp columns parsed from the traced rows yet."),
                    );
                } else {
                    let hover = t.surface_hover;
                    for (idx, ev) in events.iter().enumerate() {
                        let target_node = ev.node;
                        col = col.child(
                            div()
                                .id(SharedString::from(format!("trace-ev-{idx}")))
                                .p(px(8.0))
                                .rounded(px(radii::ELEMENT))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(s) = this.vm.trace_by_profile.get_mut(&pid) {
                                        s.selected_node = Some(target_node);
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(lucide(IconName::Clock, 12.0, t.text_muted))
                                        .child(
                                            div()
                                                .text_size(px(type_scale::CAPTION))
                                                .font_family(type_scale::MONO_FAMILY)
                                                .text_color(t.text_primary)
                                                .child(ev.display_time()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(t.text_secondary)
                                        .child(format!(
                                            "{} · {} ({})",
                                            ev.table, ev.row_label, ev.column
                                        )),
                                ),
                        );
                    }
                }
                col.into_any_element()
            }
            TraceSideTab::RowDetails => {
                let mut col = div()
                    .id("trace-row-details-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(6.0));
                if let Some(node) = trace.nodes.get(selected_id) {
                    for (c, v) in node.row.columns.iter().zip(&node.row.values) {
                        col = col.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(radii::ELEMENT))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_secondary)
                                        .child(c.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CODE))
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_color(t.text_primary)
                                        .child(masked_value(c, v)),
                                ),
                        );
                    }
                }
                col.into_any_element()
            }
            TraceSideTab::Reads => {
                let mut col = div()
                    .id("trace-reads-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.0));
                for entry in &trace.log {
                    col = col.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(type_scale::CAPTION))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_primary)
                                            .child(entry.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(t.text_muted)
                                            .child(format!(
                                                "{} row(s) · {} ms",
                                                entry.rows, entry.elapsed_ms
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_color(t.text_secondary)
                                    .child(entry.sql.clone()),
                            )
                            .when_some(entry.error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(t.danger)
                                        .child(err),
                                )
                            }),
                    );
                }
                col.into_any_element()
            }
        };

        let side_panel = div()
            .w(px(340.0))
            .flex_shrink_0()
            .h_full()
            .p(px(12.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(side_tabs)
            .child(side_content);

        div()
            .size_full()
            .flex()
            .gap(px(16.0))
            .overflow_hidden()
            .child(tree)
            .child(side_panel)
            .into_any_element()
    }
}
