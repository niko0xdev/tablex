//! `⌘K` palette: search or ask. The first row always offers to ask the agent; the rest are
//! commands, connections, and threads matching the query.

use super::*;
use ds_design_system::{popover_surface, type_scale};

#[derive(Clone, Copy)]
enum PaletteCommand {
    NewThread,
    NewConnection,
    OpenSqlEditor,
    DataAndSql,
    Connections,
    Activity,
    Settings,
    ToggleTheme,
}

impl PaletteCommand {
    const ALL: [Self; 8] = [
        Self::NewThread,
        Self::NewConnection,
        Self::OpenSqlEditor,
        Self::DataAndSql,
        Self::Connections,
        Self::Activity,
        Self::Settings,
        Self::ToggleTheme,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::NewThread => "New thread",
            Self::NewConnection => "New connection…",
            Self::OpenSqlEditor => "Open a SQL editor",
            Self::DataAndSql => "Go to Data & SQL",
            Self::Connections => "Go to Connections",
            Self::Activity => "Go to Activity",
            Self::Settings => "Open Settings",
            Self::ToggleTheme => "Switch light or dark appearance",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::NewThread => IconName::SquarePen,
            Self::NewConnection => IconName::Plus,
            Self::OpenSqlEditor => IconName::SquareTerminal,
            Self::DataAndSql => IconName::Table2,
            Self::Connections => IconName::Database,
            Self::Activity => IconName::Clock,
            Self::Settings => IconName::Settings2,
            Self::ToggleTheme => IconName::Moon,
        }
    }

    fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::NewThread => Some("⌘N"),
            Self::NewConnection => Some("⇧⌘N"),
            Self::OpenSqlEditor => Some("⌘T"),
            Self::Settings => Some("⌘3"),
            _ => None,
        }
    }
}

impl StudioShell {
    pub(super) fn render_command_palette(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let raw = self.palette_input.read(cx).value().to_string();
        let query = raw.trim().to_lowercase();
        let agent_label = self
            .vm
            .ask
            .resolved_agent()
            .map(|a| a.kind.label())
            .unwrap_or("the agent");

        let row = |id: SharedString, icon: IconName, label: String, hint: Option<String>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(radii::ELEMENT))
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(lucide(icon, 15.0, t.text_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(type_scale::LABEL + 0.5))
                        .text_color(t.text_primary)
                        .child(label),
                )
                .when_some(hint, |el, h| el.child(keycap(t, h)))
        };

        let mut list = div().flex().flex_col().gap(px(1.0));

        if !query.is_empty() {
            let q = raw.trim().to_string();
            list = list.child(
                row(
                    "pal-ask".into(),
                    IconName::Sparkles,
                    format!("Ask {agent_label}: “{q}”"),
                    Some("↩".to_string()),
                )
                .bg(t.surface_raised)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.vm.show_command_palette = false;
                    this.submit_question(Some(q.clone()), window, cx);
                })),
            );
        }

        let commands: Vec<PaletteCommand> = PaletteCommand::ALL
            .into_iter()
            .filter(|c| query.is_empty() || c.label().to_lowercase().contains(&query))
            .collect();
        if !commands.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .pt(px(8.0))
                    .pb(px(2.0))
                    .child(section_header(t, "Commands")),
            );
            for c in commands {
                list = list.child(
                    row(
                        SharedString::from(format!("pal-cmd-{}", c.label())),
                        c.icon(),
                        c.label().to_string(),
                        c.shortcut().map(str::to_string),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.vm.show_command_palette = false;
                        match c {
                            PaletteCommand::NewThread => this.start_new_thread(window, cx),
                            PaletteCommand::NewConnection => {
                                this.open_connection_wizard(None, window, cx)
                            }
                            PaletteCommand::OpenSqlEditor => {
                                if let Some(pid) = this.vm.selected_profile_id {
                                    this.open_new_sql_tab(pid, window, cx);
                                } else {
                                    this.vm.banner_error =
                                        Some(("Choose a connection first.".to_string(), None));
                                    cx.notify();
                                }
                            }
                            PaletteCommand::DataAndSql => {
                                this.vm.route = Some(AppRoute::Workspace);
                                cx.notify();
                            }
                            PaletteCommand::Connections => {
                                this.vm.route = Some(AppRoute::CloudAccounts);
                                cx.notify();
                            }
                            PaletteCommand::Activity => {
                                this.vm.route = Some(AppRoute::QueryHistory);
                                cx.notify();
                            }
                            PaletteCommand::Settings => {
                                this.vm.route = Some(AppRoute::Settings);
                                cx.notify();
                            }
                            PaletteCommand::ToggleTheme => {
                                let next = if this.tokens(window).is_dark {
                                    ThemeMode::Light
                                } else {
                                    ThemeMode::Dark
                                };
                                this.apply_theme(next, window, cx);
                            }
                        }
                    })),
                );
            }
        }

        let profiles: Vec<ConnectionProfile> = self
            .vm
            .profiles
            .iter()
            .filter(|p| query.is_empty() || p.name.to_lowercase().contains(&query))
            .take(6)
            .cloned()
            .collect();
        if !profiles.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .pt(px(8.0))
                    .pb(px(2.0))
                    .child(section_header(t, "Connections")),
            );
            for p in profiles {
                let pid = p.id;
                let env = p.environment;
                list = list.child(
                    row(
                        SharedString::from(format!("pal-prof-{pid}")),
                        IconName::Database,
                        p.name.clone(),
                        None,
                    )
                    .child(env_badge(t, env))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.show_command_palette = false;
                        this.vm.selected_profile_id = Some(pid);
                        if !this.vm.active_profile_ids.contains(&pid)
                            && let Some(prof) =
                                this.vm.profiles.iter().find(|x| x.id == pid).cloned()
                        {
                            this.connect_profile(prof, cx);
                        } else {
                            cx.notify();
                        }
                    })),
                );
            }
        }

        let threads: Vec<(Uuid, String)> = self
            .vm
            .ask
            .threads
            .iter()
            .filter(|th| query.is_empty() || th.title.to_lowercase().contains(&query))
            .take(6)
            .map(|th| (th.id, th.title.clone()))
            .collect();
        if !threads.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .pt(px(8.0))
                    .pb(px(2.0))
                    .child(section_header(t, "Threads")),
            );
            for (tid, title) in threads {
                list = list.child(
                    row(
                        SharedString::from(format!("pal-thread-{tid}")),
                        IconName::MessageSquare,
                        title,
                        None,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.show_command_palette = false;
                        this.vm.ask.active_thread_id = Some(tid);
                        this.vm.route = Some(AppRoute::Ask);
                        cx.notify();
                    })),
                );
            }
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(90.0))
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
                popover_surface(t)
                    .id("palette")
                    .relative()
                    .w(px(620.0))
                    .max_h(px(520.0))
                    .rounded(px(radii::CHAT))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(16.0))
                            .py(px(12.0))
                            .border_b_1()
                            .border_color(t.border)
                            .child(lucide(IconName::Search, 16.0, t.text_secondary))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(15.0))
                                    .child(Input::new(&self.palette_input).appearance(false)),
                            )
                            .child(keycap(t, "esc")),
                    )
                    .child(
                        div()
                            .id("palette-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(6.0))
                            .child(list),
                    ),
            )
    }
}
