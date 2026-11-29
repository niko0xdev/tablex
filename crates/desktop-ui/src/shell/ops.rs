//! ops view and behaviour for the TableX shell.

use super::*;

impl StudioShell {
    pub(super) fn sync_wizard_from_inputs(&mut self, cx: &Context<Self>) {
        self.vm.wizard.name = self.wiz_name.read(cx).value().to_string();
        self.vm.wizard.host = self.wiz_host.read(cx).value().to_string();
        self.vm.wizard.port = self.wiz_port.read(cx).value().to_string();
        self.vm.wizard.database = self.wiz_db.read(cx).value().to_string();
        self.vm.wizard.username = self.wiz_user.read(cx).value().to_string();
        self.vm.wizard.password = self.wiz_pass.read(cx).value().to_string();
        self.vm.wizard.sqlite_path = self.wiz_sqlite.read(cx).value().to_string();
        let target = self.wiz_transport_target.read(cx).value().to_string();
        match self.vm.wizard.transport_kind {
            TransportKindChoice::Ssh => self.vm.wizard.ssh_host = target,
            TransportKindChoice::Socks5 => self.vm.wizard.socks_host = target,
            TransportKindChoice::Kubernetes => self.vm.wizard.kube_target = target,
            TransportKindChoice::AwsSsm => self.vm.wizard.aws_ssm_target = target,
            TransportKindChoice::GcpCloudSql => self.vm.wizard.gcp_connection_name = target,
            TransportKindChoice::GcpIapSsh => self.vm.wizard.gcp_vm_name = target,
            TransportKindChoice::AzureBastionSsh => self.vm.wizard.azure_bastion = target,
            TransportKindChoice::Direct => {}
        }
    }

    pub(super) fn connect_profile(&mut self, profile: ConnectionProfile, cx: &mut Context<Self>) {
        let pid = profile.id;
        if self.vm.connecting.contains_key(&pid) {
            return;
        }
        self.vm.selected_profile_id = Some(pid);
        self.vm.banner_error = None;
        self.vm.banner_info = Some(format!("Connecting to '{}'...", profile.name));
        self.vm.connecting.insert(pid, None);
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            // Stage reports arrive on this channel while the tokio task connects.
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let task = handle.spawn(async move {
                let stage_tx = tx.clone();
                let report = move |p: ds_domain::ConnectProgress| {
                    let _ = stage_tx.send(p);
                };
                let conn = services
                    .orchestrator
                    .connect_profile_with_progress(&profile, None, &report)
                    .await?;
                // Connected; the schema list is read next. It is not one of the counted stages.
                let _ = tx.send(ds_domain::ConnectProgress {
                    index: 0,
                    total: 0,
                    label: "Reading the schema list".to_string(),
                });
                drop(tx);
                let namespaces = services
                    .metadata
                    .list_namespaces(pid, conn.generation, &conn.session, true)
                    .await?;
                let mut first_objs = Vec::new();
                let first_ns = namespaces
                    .iter()
                    .find(|n| !n.is_system)
                    .or_else(|| namespaces.first())
                    .map(|n| n.name.clone());
                if let Some(ref ns) = first_ns {
                    first_objs = services
                        .metadata
                        .list_objects(pid, conn.generation, ns, &conn.session, true)
                        .await
                        .unwrap_or_default();
                }
                Ok::<_, ds_domain::AppError>((conn, namespaces, first_ns, first_objs))
            });
            while let Some(progress) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(slot) = this.vm.connecting.get_mut(&pid) {
                        *slot = Some(progress);
                        cx.notify();
                    }
                });
            }
            let res = task.await;

            let _ = this.update(cx, |this, cx| {
                this.vm.connecting.remove(&pid);
                match res {
                    Ok(Ok((conn, namespaces, first_ns, first_objs))) => {
                        if !this.vm.active_profile_ids.contains(&pid) {
                            this.vm.active_profile_ids.push(pid);
                        }
                        this.vm.explorer.namespaces.insert(pid, namespaces);
                        if let Some(ns) = first_ns {
                            this.vm.explorer.objects.insert((pid, ns), first_objs);
                        }
                        this.vm.banner_info = Some(format!(
                            "Connected to '{}' ({:?})",
                            conn.profile.name, conn.readonly_enforcement
                        ));
                        this.vm.route = Some(AppRoute::Workspace);
                    }
                    Ok(Err(e)) => {
                        this.vm.banner_info = None;
                        this.vm.banner_error = Some((e.message, e.remediation.or(e.detail)));
                    }
                    Err(e) => {
                        this.vm.banner_info = None;
                        this.vm.banner_error = Some((format!("Connection task failed: {e}"), None));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn disconnect_profile(&mut self, pid: Uuid, cx: &mut Context<Self>) {
        if let Some(trace) = self.vm.trace_by_profile.get_mut(&pid) {
            trace.stop_reads();
        }
        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let _ = handle
                .spawn(async move {
                    let _ = services.orchestrator.disconnect(pid).await;
                    services.metadata.invalidate_profile(pid).await;
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.vm.active_profile_ids.retain(|id| *id != pid);
                this.vm.explorer.namespaces.remove(&pid);
                this.vm.banner_info =
                    Some("Disconnected cleanly; tunnels & sessions released.".to_string());
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes a saved connection with its Keychain secrets. If a secret cannot be removed the
    /// profile is kept and the error is shown, so nothing is orphaned in the Keychain.
    pub(super) fn delete_profile(&mut self, profile: ConnectionProfile, cx: &mut Context<Self>) {
        let pid = profile.id;
        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let name = profile.name.clone();
            let res = handle
                .spawn(async move { services.delete_profile(&profile).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(Ok(())) => {
                        this.vm.active_profile_ids.retain(|id| *id != pid);
                        this.vm.explorer.namespaces.remove(&pid);
                        this.vm.tabs.retain(|t| t.profile_id != pid);
                        if this
                            .vm
                            .active_tab_id
                            .is_some_and(|id| !this.vm.tabs.iter().any(|t| t.id == id))
                        {
                            this.vm.active_tab_id = this.vm.tabs.last().map(|t| t.id);
                        }
                        if this.vm.selected_profile_id == Some(pid) {
                            this.vm.selected_profile_id = None;
                        }
                        this.vm.banner_info = Some(format!("Deleted {name}."));
                    }
                    Ok(Err(e)) => {
                        this.vm.banner_error = Some((
                            format!("{name} was kept: {}", e.message),
                            e.remediation.or(e.detail),
                        ));
                    }
                    Err(e) => {
                        this.vm.banner_error = Some((format!("Delete failed: {e}"), None));
                    }
                }
                this.vm.profiles = this.services.repo.list_profiles().unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_table_tab(
        &mut self,
        profile_id: Uuid,
        namespace: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = self.vm.tabs.iter().find(|t| {
            t.profile_id == profile_id
                && t.namespace.as_deref() == Some(namespace.as_str())
                && t.table.as_deref() == Some(table.as_str())
        }) {
            self.vm.active_tab_id = Some(existing.id);
            self.vm.route = Some(AppRoute::Workspace);
            cx.notify();
            return;
        }
        let tab = OpenWorkspaceTab::new_table(
            profile_id,
            namespace,
            table,
            self.vm.settings.default_page_size,
        );
        let tab_id = tab.id;
        self.vm.tabs.push(tab);
        self.vm.active_tab_id = Some(tab_id);
        self.vm.route = Some(AppRoute::Workspace);
        self.reload_table_tab(tab_id, cx);
    }

    pub(super) fn open_new_sql_tab(
        &mut self,
        pid: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = OpenWorkspaceTab::new_sql(pid, self.vm.tabs.len() + 1);
        let tid = tab.id;
        let draft = tab.sql_text.clone();
        self.vm.tabs.push(tab);
        self.vm.active_tab_id = Some(tid);
        self.vm.selected_profile_id = Some(pid);
        self.vm.route = Some(AppRoute::Workspace);
        self.sql_input.update(cx, |inp, cx| {
            inp.set_value(draft, window, cx);
        });
        cx.notify();
    }

    pub(super) fn select_workspace_tab(
        &mut self,
        tab_id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vm.active_tab_id = tab_id;
        if let Some(tab) = self.active_tab().filter(|tab| tab.kind == TabKind::Sql) {
            let draft = tab.sql_text.clone();
            self.sql_input.update(cx, |input, cx| {
                input.set_value(draft, window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn close_workspace_tab(
        &mut self,
        tab_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vm.tabs.retain(|tab| tab.id != tab_id);
        if self.vm.active_tab_id == Some(tab_id) {
            self.vm.pending_destructive_confirm = None;
            self.select_workspace_tab(self.vm.tabs.last().map(|tab| tab.id), window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn reload_table_tab(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        let Some(tab) = self.vm.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let (Some(ns), Some(table)) = (tab.namespace.clone(), tab.table.clone()) else {
            return;
        };
        let raw_filter = self.filter_input.read(cx).value().to_string();
        let pid = tab.profile_id;
        let services = self.services.clone();
        let handle = self.tokio.clone();

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Connection is disconnected; reconnect to refresh table data.",
                        )
                    })?;
                    let meta = services
                        .metadata
                        .describe_table(pid, conn.generation, &ns, &table, &conn.session, false)
                        .await?;
                    let tie = meta.stable_key_columns().unwrap_or_default();
                    let query = TableBrowseQuery {
                        namespace: ns,
                        table,
                        filters: vec![],
                        raw_where: if raw_filter.trim().is_empty() {
                            None
                        } else {
                            Some(raw_filter)
                        },
                        sort_by: tab.sort_by,
                        tie_breaker_columns: tie,
                        page_size: tab.page_size,
                        page_offset: tab.page_offset,
                        keyset_after: None,
                    };
                    let page = services
                        .grid
                        .fetch_page(&conn.profile, &conn.session, conn.generation, &query)
                        .await?;
                    Ok::<_, ds_domain::AppError>((meta, page))
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok((meta, page))) => {
                    this.vm.last_query_ms = Some(page.elapsed_ms);
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.table_meta = Some(meta);
                        t.browse_page = Some(page);
                        t.status_message = None;
                    }
                    cx.notify();
                }
                Ok(Err(e)) => {
                    this.vm.banner_error = Some((e.message, e.remediation));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_error = Some((format!("Table load failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn execute_active_sql(
        &mut self,
        run_all: bool,
        bypass_confirm: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab().cloned() else {
            return;
        };
        if tab.kind != TabKind::Sql
            || tab.running_query
            || self.vm.route != Some(AppRoute::Workspace)
            || self.vm.modal.is_some()
            || self.vm.show_command_palette
        {
            return;
        }
        let editor = self.sql_input.read(cx);
        let cursor = editor.cursor();
        let sql = editor.value().to_string();
        let engine = self
            .vm
            .profiles
            .iter()
            .find(|p| p.id == tab.profile_id)
            .map(|p| p.engine);
        // MySQL and MariaDB commit DDL implicitly, so DDL there always asks first and says so.
        let ddl_note = engine.and_then(|e| super::schema::ddl_run_note(e, &sql));
        let confirm = match (analyze_destructive_sql(&sql).map(|w| w.reason), ddl_note) {
            (Some(reason), Some(note)) => Some(format!("{reason} {note}")),
            (reason, note) => reason.or(note),
        };
        if !bypass_confirm && let Some(reason) = confirm {
            self.vm.pending_destructive_confirm = Some(reason);
            cx.notify();
            return;
        }
        self.vm.pending_destructive_confirm = None;

        let tab_id = tab.id;
        let pid = tab.profile_id;
        if let Some(t) = self.active_tab_mut() {
            t.running_query = true;
            t.sql_text = sql.clone();
        }
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let row_cap = self.vm.settings.preview_row_cap;
        let byte_cap = self.vm.settings.preview_byte_cap_mb * 1024 * 1024;

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Tab is disconnected; connect profile before executing SQL.",
                        )
                    })?;
                    let opts = ExecuteOptions {
                        preview_row_cap: row_cap,
                        preview_byte_cap: byte_cap,
                        timeout_secs: conn.profile.query_timeout_secs,
                        source: Some(ds_domain::QuerySource::User),
                        ..Default::default()
                    };
                    let result = services
                        .query
                        .execute_sql(
                            &conn.profile,
                            &conn.session,
                            conn.generation,
                            &sql,
                            Some(cursor),
                            run_all,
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
                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                    t.running_query = false;
                    match res {
                        Ok(Ok((result, history))) => {
                            this.vm.last_query_ms = Some(result.metrics.elapsed_ms);
                            t.query_result = Some(result);
                            this.vm.history = history;
                        }
                        Ok(Err(e)) => {
                            this.vm.banner_error = Some((e.message, e.remediation));
                        }
                        Err(e) => {
                            this.vm.banner_error = Some((format!("Query failed: {e}"), None));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_active_sql(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else { return };
        let pid = tab.profile_id;
        let services = self.services.clone();
        let handle = self.tokio.clone();
        self.vm.banner_info = Some("Cancelling active query...".to_string());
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
                this.vm.banner_info = Some("Cancellation request sent to server.".to_string());
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn stage_selected_cell_edit(&mut self, cx: &mut Context<Self>) {
        if self.active_tab_is_read_only() {
            self.vm.banner_error = Some((
                "This connection is read-only, so edits cannot be staged or committed.".to_string(),
                Some("Use a profile with write access if the change is intended.".to_string()),
            ));
            cx.notify();
            return;
        }
        let new_text = self.cell_edit_input.read(cx).value().to_string();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let (Some((row_idx, col_idx)), Some(page), Some(meta)) = (
            tab.selected_cell,
            tab.browse_page.as_ref(),
            tab.table_meta.as_ref(),
        ) else {
            return;
        };
        let Some(key_cols) = meta.stable_key_columns() else {
            self.vm.banner_error = Some((
                "Editing blocked: table has no primary key or non-null unique key.".to_string(),
                Some("Add a primary key or execute an explicit SQL UPDATE.".to_string()),
            ));
            cx.notify();
            return;
        };
        let Some(row) = page.rows.get(row_idx) else {
            return;
        };
        let Some(col) = page.columns.get(col_idx) else {
            return;
        };
        let Some(orig_val) = row.cells.get(col_idx).cloned() else {
            return;
        };
        if !orig_val.is_editable() {
            self.vm.banner_error = Some((
                format!("Column '{}' has opaque type and is read-only.", col.name),
                None,
            ));
            cx.notify();
            return;
        }

        let mut key_pairs = Vec::new();
        for kc in &key_cols {
            if let Some(idx) = page.columns.iter().position(|c| &c.name == kc)
                && let Some(v) = row.cells.get(idx)
            {
                key_pairs.push((kc.clone(), v.clone()));
            }
        }
        if key_pairs.is_empty() {
            self.vm.banner_error = Some((
                "Stable key columns are not present in current projection.".to_string(),
                None,
            ));
            cx.notify();
            return;
        }

        let new_val = if new_text == "NULL" {
            TypedValue::Null
        } else {
            TypedValue::Text(new_text)
        };

        tab.pending_edits.push(PendingEdit {
            id: Uuid::new_v4(),
            namespace: meta.namespace.clone(),
            table: meta.name.clone(),
            op: EditOp::Update {
                key: RowKey { columns: key_pairs },
                original_values: vec![(col.name.clone(), orig_val)],
                new_values: vec![(col.name.clone(), new_val)],
            },
            conflict: None,
        });
        tab.show_pending_panel = true;
        tab.dirty = true;
        cx.notify();
    }

    pub(super) fn commit_active_pending_edits(&mut self, cx: &mut Context<Self>) {
        if self.active_tab_is_read_only() {
            self.vm.banner_error = Some((
                "This connection is read-only, so edits cannot be staged or committed.".to_string(),
                Some("Use a profile with write access if the change is intended.".to_string()),
            ));
            cx.notify();
            return;
        }
        let Some(tab) = self.active_tab().cloned() else {
            return;
        };
        let Some(meta) = tab.table_meta.clone() else {
            return;
        };
        let mut queue = tab.pending_edits.clone();
        let tab_id = tab.id;
        let pid = tab.profile_id;
        let services = self.services.clone();
        let handle = self.tokio.clone();

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = match services.orchestrator.get_active(pid).await {
                        Some(c) => c,
                        None => {
                            return (
                                Err(ds_domain::AppError::new(
                                    ds_domain::ErrorCategory::NetworkUnreachable,
                                    "Cannot commit: connection is offline.",
                                )),
                                queue,
                            );
                        }
                    };
                    let committed = services
                        .grid
                        .commit_pending_edits(&conn.profile, &meta, &conn.session, &mut queue)
                        .await;
                    (committed, queue)
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok((Ok(count), updated_q)) => {
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.pending_edits = updated_q;
                        t.dirty = false;
                        t.show_pending_panel = false;
                    }
                    this.vm.banner_info = Some(format!("Committed {count} change(s) atomically."));
                    this.reload_table_tab(tab_id, cx);
                }
                Ok((Err(e), updated_q)) => {
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.pending_edits = updated_q;
                        t.show_pending_panel = true;
                    }
                    this.vm.banner_error = Some((e.message, e.remediation));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_error = Some((format!("Commit task failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn export_active_table(&mut self, format: ExportFormat, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().cloned() else {
            return;
        };
        let (Some(ns), Some(table)) = (tab.namespace.clone(), tab.table.clone()) else {
            return;
        };
        let ext = match format {
            ExportFormat::Csv => "csv",
            ExportFormat::JsonArray => "json",
            ExportFormat::Ndjson => "ndjson",
        };
        let Some(dest) = rfd::FileDialog::new()
            .set_file_name(format!("{table}.{ext}"))
            .save_file()
        else {
            return;
        };
        let pid = tab.profile_id;
        let guard = self.vm.settings.safe_csv_formula_guard;
        let services = self.services.clone();
        let handle = self.tokio.clone();

        self.vm.banner_info = Some(format!("Streaming export to {}...", dest.display()));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let dest_clone = dest.clone();
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Connection is offline.",
                        )
                    })?;
                    let qtable = ds_db_core::qualify_table(conn.profile.engine, &ns, &table)?;
                    let sql = format!("SELECT * FROM {qtable}");
                    services
                        .io
                        .export_query_streaming(
                            &conn.session,
                            &sql,
                            &[],
                            &dest_clone,
                            ExportOptions {
                                format,
                                safe_csv_formula_guard: guard,
                                ..Default::default()
                            },
                        )
                        .await
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok(rows)) => {
                    this.vm.banner_info = Some(format!(
                        "Exported {rows} rows cleanly to {}",
                        dest.display()
                    ));
                    cx.notify();
                }
                Ok(Err(e)) => {
                    this.vm.banner_error = Some((e.message, e.remediation));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_error = Some((format!("Export failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn run_diagnostics_for_profile(
        &mut self,
        profile: ConnectionProfile,
        secret: Option<SecretString>,
        cx: &mut Context<Self>,
    ) {
        cx.set_global(super::diagnostics::DiagnosticsTarget(Some(profile.clone())));
        self.vm.modal = Some(ModalKind::Diagnostics);
        self.vm.diagnostics.running = true;
        self.vm.diagnostics.report = None;
        self.vm.diagnostics.exported_path = None;
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let cloud_acc = profile
            .cloud_account_id
            .and_then(|cid| self.vm.cloud.accounts.iter().find(|a| a.id == cid).cloned());

        cx.spawn(async move |this, cx| {
            let report = handle
                .spawn(async move {
                    run_staged_diagnostics(
                        &profile,
                        cloud_acc.as_ref(),
                        secret.as_ref(),
                        &services.toolchain,
                        &services.transport,
                        &services.clouds,
                        &services.drivers,
                    )
                    .await
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.vm.diagnostics.running = false;
                if let Ok(rep) = report {
                    this.vm.diagnostics.report = Some(rep);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_wizard_profile(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        self.sync_wizard_from_inputs(cx);
        let mut profile = self.vm.wizard.to_profile();
        if let Err(e) = profile.validate() {
            self.vm.banner_error = Some((e.message, e.remediation));
            cx.notify();
            return;
        }
        if !self.vm.wizard.password.is_empty() {
            let handle_key = profile.secret_handle();
            profile.auth_secret_ref = Some(handle_key.clone());
            let secret = SecretString::new(self.vm.wizard.password.clone());
            let store_res = if profile.remember_secret {
                self.services.secrets.put_persistent(&handle_key, &secret)
            } else {
                self.services.secrets.put_ephemeral(&handle_key, &secret)
            };
            if let Err(e) = store_res {
                self.vm.banner_error = Some((e.message, e.remediation));
                cx.notify();
                return;
            }
        }

        if let Err(e) = self.services.repo.upsert_profile(&profile) {
            self.vm.banner_error = Some((e.message, e.remediation));
            cx.notify();
            return;
        }
        self.vm.profiles = self.services.repo.list_profiles().unwrap_or_default();
        self.vm.selected_profile_id = Some(profile.id);
        self.vm.banner_info = Some(format!("Saved profile '{}'.", profile.name));
        self.vm.modal = None;
        self.vm.route = Some(AppRoute::Workspace);
        if connect_after {
            self.connect_profile(profile, cx);
        } else {
            cx.notify();
        }
    }

    /// True when the active tab's profile is read-only, or production under the strict
    /// production read-only setting. Edits are refused here as well as disabled in the UI.
    pub(super) fn active_tab_is_read_only(&self) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        self.vm.profiles.iter().any(|p| {
            p.id == tab.profile_id
                && (p.readonly
                    || (p.environment.is_production() && self.vm.settings.strict_prod_readonly))
        })
    }
}
