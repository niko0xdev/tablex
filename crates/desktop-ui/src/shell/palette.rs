//! `⌘K` palette: search or ask. With a query, the first row always offers to ask the agent;
//! the rest are threads, tables from the cached schema, saved SQL drafts, commands, and
//! connections matching the query. ↑↓ move the selection, ↵ opens it, and ⌘↵ asks in Act mode
//! (production connections still force Plan mode).

use super::ask::group_thousands;
use super::*;
use ds_design_system::{engine_badge, type_scale};
use ds_domain::{AgentMode, SchemaObject, WorkspaceTab};

actions!(
    database_studio,
    [
        PaletteSelectPrevious,
        PaletteSelectNext,
        PaletteConfirm,
        PaletteAskInActMode,
    ]
);

/// Key context of the palette; its key bindings apply to the palette's input only.
pub(super) const PALETTE_CONTEXT: &str = "CommandPalette";
const GROUP_LIMIT: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteCommand {
    NewThread,
    NewConnection,
    OpenSqlEditor,
    DataAndSql,
    RecordTrace,
    Connections,
    Activity,
    Settings,
    ToggleTheme,
}

impl PaletteCommand {
    const ALL: [Self; 9] = [
        Self::NewThread,
        Self::NewConnection,
        Self::OpenSqlEditor,
        Self::DataAndSql,
        Self::RecordTrace,
        Self::Connections,
        Self::Activity,
        Self::Settings,
        Self::ToggleTheme,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::NewThread => "New chat",
            Self::NewConnection => "New connection",
            Self::OpenSqlEditor => "Open SQL editor",
            Self::DataAndSql => "Go to Data & SQL",
            Self::RecordTrace => "Open Record trace",
            Self::Connections => "Go to Connections",
            Self::Activity => "Go to Activity",
            Self::Settings => "Open Settings",
            Self::ToggleTheme => "Switch light or dark appearance",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::NewThread => IconName::MessageSquarePlus,
            Self::NewConnection => IconName::Plus,
            Self::OpenSqlEditor => IconName::SquareTerminal,
            Self::DataAndSql => IconName::Table2,
            Self::RecordTrace => IconName::GitBranch,
            Self::Connections => IconName::Database,
            Self::Activity => IconName::Activity,
            Self::Settings => IconName::Settings2,
            Self::ToggleTheme => IconName::SunMoon,
        }
    }

    /// Shown when the query is empty; the rest appear as soon as the user types.
    fn is_featured(self) -> bool {
        matches!(
            self,
            Self::NewThread | Self::NewConnection | Self::OpenSqlEditor | Self::ToggleTheme
        )
    }

    fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::NewThread => Some("⌘N"),
            Self::NewConnection => Some("⌘⇧N"),
            Self::OpenSqlEditor => Some("⌘T"),
            Self::Settings => Some("⌘3"),
            _ => None,
        }
    }
}

/// What a palette row does when opened.
#[derive(Clone)]
enum PaletteAction {
    Ask(String),
    Command(PaletteCommand),
    Connection(Uuid),
    Thread(Uuid),
    Table {
        profile_id: Uuid,
        namespace: String,
        name: String,
    },
    Draft(Box<WorkspaceTab>),
}

#[derive(Clone)]
struct PaletteEntry {
    group: &'static str,
    /// Lucide icon shown in the row's tile; connections show their engine mark instead.
    icon: IconName,
    label: String,
    hint: Option<String>,
    /// Render the hint in the monospace face (table locations, file names).
    mono_hint: bool,
    env: Option<Environment>,
    action: PaletteAction,
}

/// Lower-case words of a palette query, ignoring one-letter words and common joiners.
fn query_words(query: &str) -> Vec<String> {
    const SKIP: &[&str] = &[
        "by", "of", "in", "on", "the", "and", "or", "to", "for", "a", "an",
    ];
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::to_lowercase)
        .filter(|w| w.len() > 1 && !SKIP.contains(&w.as_str()))
        .collect()
}

/// Whether `text` matches the query words: all of them, or (for table names, which are
/// single identifiers) any word that the name contains or that contains the name.
fn matches_words(text: &str, words: &[String], any: bool) -> bool {
    if words.is_empty() {
        return true;
    }
    let text = text.to_lowercase();
    if any {
        words
            .iter()
            .any(|w| text.contains(w.as_str()) || (text.len() > 2 && w.contains(&text)))
    } else {
        words.iter().all(|w| text.contains(w.as_str()))
    }
}

/// "Today, 09:41" for today, otherwise "27/11/2026 09:41" (UTC, as stored).
fn thread_time(at: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> String {
    if at.date_naive() == now.date_naive() {
        at.format("Today, %H:%M").to_string()
    } else {
        at.format("%d/%m/%Y %H:%M").to_string()
    }
}

impl StudioShell {
    /// Opens or closes the palette. Opening clears the query, loads saved drafts (so nothing
    /// is read while rendering), and focuses the input.
    pub(super) fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.show_command_palette = !self.vm.show_command_palette;
        if self.vm.show_command_palette {
            self.palette_input.update(cx, |inp, cx| {
                inp.set_value("", window, cx);
                inp.focus(window, cx);
            });
            self.vm.palette_selected = 0;
            self.vm.palette_selected_query.clear();
            self.vm.palette_drafts = self.services.repo.list_drafts().unwrap_or_default();
        }
        cx.notify();
    }

    fn palette_query(&self, cx: &Context<Self>) -> String {
        self.palette_input.read(cx).value().trim().to_string()
    }

    /// The selected row for `query` (selection resets whenever the query changes).
    fn palette_selection(&self, query: &str) -> usize {
        if self.vm.palette_selected_query == query {
            self.vm.palette_selected
        } else {
            0
        }
    }

    fn palette_entries(&self, raw_query: &str) -> Vec<PaletteEntry> {
        let query = raw_query.trim().to_lowercase();
        let words = query_words(&query);
        let matches = |text: &str| matches_words(text, &words, false);
        let mut out = Vec::new();

        if !query.is_empty() {
            out.push(PaletteEntry {
                group: "",
                icon: IconName::Database,
                label: raw_query.trim().to_string(),
                hint: None,
                mono_hint: false,
                env: None,
                action: PaletteAction::Ask(raw_query.trim().to_string()),
            });
        }

        // Threads (recent ones when the query is empty).
        for th in self
            .vm
            .ask
            .threads
            .iter()
            .filter(|th| matches(&th.title))
            .take(if query.is_empty() { 2 } else { GROUP_LIMIT })
        {
            let hint = if super::ask::waits_on_write(th) {
                "Needs review".to_string()
            } else {
                let now = chrono::Utc::now();
                if query.is_empty() && th.created_at.date_naive() == now.date_naive() {
                    "Today".to_string()
                } else {
                    thread_time(th.created_at, now)
                }
            };
            out.push(PaletteEntry {
                group: if query.is_empty() {
                    "Recent chats"
                } else {
                    "Chats"
                },
                icon: IconName::MessageSquare,
                label: th.title.clone(),
                hint: Some(hint),
                mono_hint: false,
                env: None,
                action: PaletteAction::Thread(th.id),
            });
        }

        if !query.is_empty() {
            // Tables from the cached schema of the selected connection (no I/O).
            if let Some(pid) = self.vm.selected_profile_id {
                let mut tables: Vec<&SchemaObject> = self
                    .vm
                    .explorer
                    .objects
                    .iter()
                    .filter(|((p, _), _)| *p == pid)
                    .flat_map(|(_, objs)| objs.iter())
                    .filter(|o| matches_words(&o.name, &words, true))
                    .collect();
                tables.sort_by(|a, b| a.name.cmp(&b.name).then(a.namespace.cmp(&b.namespace)));
                for o in tables.into_iter().take(GROUP_LIMIT) {
                    let rows = match o.approx_row_count {
                        Some(n) if n >= 0 => format!(" · ≈ {} rows", group_thousands(n as u64)),
                        _ => String::new(),
                    };
                    out.push(PaletteEntry {
                        group: "Tables",
                        icon: IconName::Table2,
                        label: o.name.clone(),
                        hint: Some(format!("{}{rows}", o.namespace)),
                        mono_hint: true,
                        env: None,
                        action: PaletteAction::Table {
                            profile_id: pid,
                            namespace: o.namespace.clone(),
                            name: o.name.clone(),
                        },
                    });
                }
            }

            // Saved SQL drafts.
            for d in self
                .vm
                .palette_drafts
                .iter()
                .filter(|d| d.kind == TabKind::Sql)
                .filter(|d| matches(&d.title) || matches(&d.sql_draft))
                .take(GROUP_LIMIT)
            {
                let conn = self
                    .vm
                    .profiles
                    .iter()
                    .find(|p| p.id == d.profile_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "a removed connection".to_string());
                out.push(PaletteEntry {
                    group: "Saved SQL",
                    icon: IconName::SquareTerminal,
                    label: d.title.clone(),
                    hint: Some(format!("Draft · {conn}")),
                    mono_hint: false,
                    env: None,
                    action: PaletteAction::Draft(Box::new(d.clone())),
                });
            }
        }

        let theme_label = match self.vm.settings.theme {
            ThemeMode::Dark => "Switch to light mode",
            ThemeMode::Light => "Switch to dark mode",
            ThemeMode::System => "Switch light or dark appearance",
        };
        for c in PaletteCommand::ALL
            .into_iter()
            .filter(|c| !query.is_empty() || c.is_featured())
        {
            let label = if c == PaletteCommand::ToggleTheme {
                theme_label
            } else {
                c.label()
            };
            if !matches(label) {
                continue;
            }
            out.push(PaletteEntry {
                group: "Commands",
                icon: c.icon(),
                label: label.to_string(),
                hint: c.shortcut().map(str::to_string),
                mono_hint: false,
                env: None,
                action: PaletteAction::Command(c),
            });
        }

        for p in self
            .vm
            .profiles
            .iter()
            .filter(|p| matches(&p.name))
            .take(GROUP_LIMIT)
        {
            let hint = if self.vm.active_profile_ids.contains(&p.id) {
                "Connected".to_string()
            } else if p.readonly {
                "Read-only".to_string()
            } else {
                p.engine.display_name().to_string()
            };
            out.push(PaletteEntry {
                group: "Connections",
                icon: IconName::Database,
                label: p.name.clone(),
                hint: Some(hint),
                mono_hint: false,
                env: Some(p.environment),
                action: PaletteAction::Connection(p.id),
            });
        }
        out
    }

    fn palette_move(&mut self, delta: isize, cx: &mut Context<Self>) {
        let query = self.palette_query(cx);
        let count = self.palette_entries(&query).len();
        if count == 0 {
            return;
        }
        let current = self.palette_selection(&query) as isize;
        let next = (current + delta).rem_euclid(count as isize) as usize;
        self.vm.palette_selected = next;
        self.vm.palette_selected_query = query;
        cx.notify();
    }

    /// ↵: opens the selected row; with nothing to select, asks the agent.
    fn palette_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.palette_query(cx);
        let entries = self.palette_entries(&query);
        let selected = self.palette_selection(&query);
        match entries.get(selected).or(entries.first()) {
            Some(entry) => {
                let action = entry.action.clone();
                self.run_palette_action(action, None, window, cx);
            }
            None if !query.is_empty() => {
                self.run_palette_action(PaletteAction::Ask(query), None, window, cx)
            }
            None => {}
        }
    }

    /// ⌘↵: asks the agent in Act mode (Plan on production connections).
    fn palette_ask_in_act_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.palette_query(cx);
        if !query.is_empty() {
            self.run_palette_action(PaletteAction::Ask(query), Some(AgentMode::Act), window, cx);
        }
    }

    fn run_palette_action(
        &mut self,
        action: PaletteAction,
        mode: Option<AgentMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vm.show_command_palette = false;
        match action {
            PaletteAction::Ask(q) => {
                // The palette starts a new thread, as its "Ask" row says.
                self.vm.ask.active_thread_id = None;
                self.submit_question_in_mode(Some(q), mode, window, cx);
            }
            PaletteAction::Command(c) => match c {
                PaletteCommand::NewThread => self.start_new_thread(window, cx),
                PaletteCommand::NewConnection => self.open_connection_wizard(None, window, cx),
                PaletteCommand::OpenSqlEditor => {
                    if let Some(pid) = self.vm.selected_profile_id {
                        self.open_new_sql_tab(pid, window, cx);
                    } else {
                        self.vm.banner_error =
                            Some(("Choose a connection first.".to_string(), None));
                        cx.notify();
                    }
                }
                PaletteCommand::DataAndSql => {
                    self.vm.route = Some(AppRoute::Workspace);
                    cx.notify();
                }
                PaletteCommand::RecordTrace => {
                    self.vm.route = Some(AppRoute::Trace);
                    cx.notify();
                }
                PaletteCommand::Connections => {
                    self.vm.route = Some(AppRoute::CloudAccounts);
                    cx.notify();
                }
                PaletteCommand::Activity => {
                    self.vm.route = Some(AppRoute::QueryHistory);
                    cx.notify();
                }
                PaletteCommand::Settings => {
                    self.vm.route = Some(AppRoute::Settings);
                    cx.notify();
                }
                PaletteCommand::ToggleTheme => {
                    let next = if self.tokens(window).is_dark {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    };
                    self.apply_theme(next, window, cx);
                }
            },
            PaletteAction::Connection(pid) => {
                self.vm.selected_profile_id = Some(pid);
                if !self.vm.active_profile_ids.contains(&pid)
                    && let Some(prof) = self.vm.profiles.iter().find(|x| x.id == pid).cloned()
                {
                    self.connect_profile(prof, cx);
                } else {
                    cx.notify();
                }
            }
            PaletteAction::Thread(tid) => {
                self.vm.ask.active_thread_id = Some(tid);
                self.vm.route = Some(AppRoute::Ask);
                cx.notify();
            }
            PaletteAction::Table {
                profile_id,
                namespace,
                name,
            } => {
                self.open_table_tab(profile_id, namespace, name, cx);
            }
            PaletteAction::Draft(draft) => {
                let draft = *draft;
                if let Some(existing) = self.vm.tabs.iter().find(|t| t.id == draft.id) {
                    // Already open: switch to it rather than overwrite unsaved edits.
                    let sql = existing.sql_text.clone();
                    self.vm.active_tab_id = Some(draft.id);
                    self.vm.route = Some(AppRoute::Workspace);
                    self.sql_input
                        .update(cx, |inp, cx| inp.set_value(sql, window, cx));
                    cx.notify();
                    return;
                }
                let mut tab = OpenWorkspaceTab::new_sql(draft.profile_id, self.vm.tabs.len() + 1);
                tab.id = draft.id;
                tab.title = draft.title.clone();
                tab.sql_text = draft.sql_draft.clone();
                let sql = draft.sql_draft;
                self.vm.tabs.push(tab);
                self.vm.active_tab_id = Some(draft.id);
                self.vm.selected_profile_id = Some(draft.profile_id);
                self.vm.route = Some(AppRoute::Workspace);
                self.sql_input
                    .update(cx, |inp, cx| inp.set_value(sql, window, cx));
                cx.notify();
            }
        }
    }

    pub(super) fn render_command_palette(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let raw = self.palette_input.read(cx).value().to_string();
        let query = raw.trim().to_string();
        let entries = self.palette_entries(&raw);
        let selected = self
            .palette_selection(&query)
            .min(entries.len().saturating_sub(1));
        let agent_label = self
            .vm
            .ask
            .resolved_agent()
            .map(|a| a.kind.label())
            .unwrap_or("the agent");
        let profile = self.selected_profile();
        let env = profile.map(|p| p.environment).unwrap_or(Environment::Local);
        let mode = ds_agent::effective_mode(self.vm.ask.mode, env);

        let mut list = div().flex().flex_col().gap(px(1.0));
        let mut last_group = "";
        for (i, entry) in entries.iter().enumerate() {
            if entry.group != last_group && !entry.group.is_empty() {
                list = list.child(
                    div()
                        .pt(px(10.0))
                        .px(px(12.0))
                        .pb(px(4.0))
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_muted)
                        .child(entry.group),
                );
            }
            last_group = entry.group;
            let is_sel = i == selected;
            let action = entry.action.clone();
            let connection_engine = match &entry.action {
                PaletteAction::Connection(pid) => self
                    .vm
                    .profiles
                    .iter()
                    .find(|p| p.id == *pid)
                    .map(|p| p.engine),
                _ => None,
            };
            let row = if let PaletteAction::Ask(_) = &entry.action {
                let place = match profile {
                    Some(p) => format!("New chat on {} · {} mode", p.name, mode.label()),
                    None => format!("New chat · {} mode", mode.label()),
                };
                div()
                    .id(SharedString::from(format!("pal-row-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(radii::CONTAINER))
                    .cursor_pointer()
                    .when(is_sel, |el| el.bg(t.surface_raised))
                    .when(!is_sel, |el| el.hover(|s| s.bg(t.surface_hover)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(30.0))
                            .rounded_full()
                            .bg(t.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(IconName::Sparkle, 15.0, t.on_accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(format!("Ask {agent_label}: “{}”", entry.label)),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
                                    .child(place),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.0))
                            .h(px(20.0))
                            .flex()
                            .items_center()
                            .rounded(px(radii::INNER))
                            .bg(t.surface)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_secondary)
                            .child("↵"),
                    )
            } else {
                div()
                    .id(SharedString::from(format!("pal-row-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .h(px(40.0))
                    .px(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .cursor_pointer()
                    .when(is_sel, |el| el.bg(t.surface_raised))
                    .when(!is_sel, |el| el.hover(|s| s.bg(t.surface_hover)))
                    .child(match connection_engine {
                        Some(engine) => engine_badge(t, engine, 24.0).into_any_element(),
                        None => div()
                            .flex_shrink_0()
                            .size(px(24.0))
                            .rounded_full()
                            .bg(t.surface_raised)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(entry.icon, 14.0, t.text_secondary))
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_primary)
                            .child(entry.label.clone()),
                    )
                    .children(entry.env.map(|e| env_badge(t, e)))
                    .children(entry.hint.clone().map(|h| {
                        div()
                            .flex_shrink_0()
                            .when(entry.mono_hint, |el| {
                                el.font_family(type_scale::MONO_FAMILY)
                            })
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_muted)
                            .child(h)
                    }))
            };
            list = list.child(row.on_click(cx.listener(move |this, _, window, cx| {
                this.run_palette_action(action.clone(), None, window, cx);
            })));
        }
        let only_ask = entries.len() == 1 && matches!(entries[0].action, PaletteAction::Ask(_));
        if only_ask {
            list = list.child(
                div()
                    .pt(px(14.0))
                    .px(px(12.0))
                    .pb(px(10.0))
                    .text_size(px(type_scale::LABEL))
                    .text_color(t.text_muted)
                    .child(
                        "No commands, connections, or chats match. Press ↵ to ask the agent instead.",
                    ),
            );
        }

        let hint = |text: &'static str| div().child(text);

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(96.0))
            .px(px(24.0))
            .child(
                div()
                    .id("palette-scrim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(t.scrim)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.show_command_palette = false;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("palette")
                    .key_context(PALETTE_CONTEXT)
                    .on_action(cx.listener(|this, _: &PaletteSelectPrevious, _, cx| {
                        this.palette_move(-1, cx);
                    }))
                    .on_action(cx.listener(|this, _: &PaletteSelectNext, _, cx| {
                        this.palette_move(1, cx);
                    }))
                    .on_action(cx.listener(|this, _: &PaletteConfirm, window, cx| {
                        this.palette_confirm(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &PaletteAskInActMode, window, cx| {
                        this.palette_ask_in_act_mode(window, cx);
                    }))
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(640.0))
                    .max_w_full()
                    .overflow_hidden()
                    .rounded(px(radii::CHAT))
                    .bg(t.popover)
                    .shadow(t.shadow_high())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .h(px(56.0))
                            .px(px(18.0))
                            .border_b_1()
                            .border_color(t.border_subtle)
                            .child(lucide(IconName::Search, 18.0, t.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(16.0))
                                    .child(Input::new(&self.palette_input).appearance(false)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.0))
                                    .h(px(20.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(radii::INNER))
                                    .bg(t.surface_raised)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_secondary)
                                    .child("esc"),
                            ),
                    )
                    .child(
                        div()
                            .id("palette-list")
                            .max_h(px(520.0))
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .child(list),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(16.0))
                            .px(px(18.0))
                            .py(px(10.0))
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_muted)
                            .child(hint("↑↓ to move"))
                            .child(hint("↵ to open"))
                            .child(hint(if env.is_production() {
                                "⌘↵ asks in Plan mode on production"
                            } else {
                                "⌘↵ to ask in Act mode"
                            }))
                            .child(div().flex_1())
                            .child(format!("Agent: {agent_label}")),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{matches_words, query_words};

    #[test]
    fn query_words_drop_joiners() {
        assert_eq!(query_words("Revenue by region"), vec!["revenue", "region"]);
        assert!(query_words("  ").is_empty());
    }

    #[test]
    fn all_words_must_match_titles_and_any_word_matches_tables() {
        let w = query_words("revenue by region");
        assert!(matches_words("Revenue by region, last 30 days", &w, false));
        assert!(!matches_words("Merge duplicate customers", &w, false));
        assert!(matches_words("regions", &w, true));
        assert!(!matches_words("customers", &w, true));
        assert!(matches_words("anything", &[], false));
    }
}
