//! Ask: the AI-first home (new thread) and the conversation thread view.
//!
//! Layout follows the Astryx "soft" direction: a centred greeting, a large rounded composer
//! bound to a connection and a local agent, quiet suggestion cards, and plan cards whose
//! steps the user approves one by one.

use super::*;
use crate::state::{AgentThread, RowEstimate, StepStatus, ThreadTurn, TurnStatus};
use ds_agent::{StepAccess, StepPolicy, effective_mode};
use ds_design_system::{
    ButtonSize, ButtonTone, chip, icon_button_base, monogram, popover_surface, soft_button,
    type_scale,
};
use ds_domain::{AgentMode, Environment};
use gpui_kit::{Animation, AnimationExt as _, ElementId, Transformation, percentage};

const RESULT_PREVIEW_ROWS: usize = 8;
const RESULT_PREVIEW_COLS: usize = 6;

impl StudioShell {
    pub(super) fn render_ask(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> AnyElement {
        match self.vm.ask.active_thread() {
            Some(thread) => self.render_thread(tokens, thread, cx).into_any_element(),
            None => self.render_ask_home(tokens, cx).into_any_element(),
        }
    }

    // ---------------------------------------------------------------------
    // Home (new thread)
    // ---------------------------------------------------------------------

    fn render_ask_home(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = self.selected_profile().cloned();
        let connected = profile
            .as_ref()
            .is_some_and(|p| self.vm.active_profile_ids.contains(&p.id));
        let agent_label = self
            .vm
            .ask
            .resolved_agent()
            .map(|a| a.kind.label())
            .unwrap_or("Your agent");
        let no_profiles = self.vm.profiles.is_empty();

        let (headline, sub) = if no_profiles {
            (
                "Let’s connect your first database".to_string(),
                "Add a PostgreSQL, MySQL, or SQLite connection. Then ask questions in plain words – the agent plans, you approve, Database Studio runs.".to_string(),
            )
        } else if let Some(p) = profile.as_ref() {
            (
                "What do you want to know?".to_string(),
                format!(
                    "Ask in plain words. {agent_label} plans first, then Database Studio runs the steps you approve on {}.",
                    p.name
                ),
            )
        } else {
            (
                "What do you want to know?".to_string(),
                "Pick a connection in the composer, then ask in plain words.".to_string(),
            )
        };

        let prod = profile
            .as_ref()
            .is_some_and(|p| p.environment.is_production());

        div()
            .id("ask-home")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(32.0))
            .py(px(40.0))
            .gap(px(26.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .max_w(px(620.0))
                    .child(
                        div()
                            .size(px(44.0))
                            .rounded_full()
                            .bg(t.surface_raised)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(IconName::Sparkles, 22.0, t.text_primary)),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::DISPLAY))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.text_primary)
                            .text_center()
                            .child(headline),
                    )
                    .child(
                        div()
                            .text_size(px(14.5))
                            .line_height(px(22.0))
                            .text_color(t.text_secondary)
                            .text_center()
                            .child(sub),
                    ),
            )
            .when(prod, |el| {
                el.child(
                    div()
                        .w_full()
                        .max_w(px(layout::COMPOSER_MAX_WIDTH_PT))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.prod_bg)
                        .child(lucide(IconName::Lock, 15.0, t.prod_fg))
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .text_color(t.prod_fg)
                                .child(
                                    "Production connection: the session is read-only and the agent stays in Plan mode – every step waits for you.",
                                ),
                        ),
                )
            })
            .when(!no_profiles, |el| el.child(self.render_composer(t, cx)))
            .child(self.render_home_suggestions(t, connected, no_profiles, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(lucide(IconName::ShieldCheck, 14.0, t.text_secondary))
                    .child(if self.vm.settings.ai.share_result_rows {
                        "Agents run on your Mac through their own CLI. They see the schema, plus result rows you have chosen to share."
                    } else {
                        "Agents run on your Mac through their own CLI. They see the schema only – result rows stay here."
                    }),
            )
    }

    fn render_home_suggestions(
        &self,
        t: &AstryxTokens,
        connected: bool,
        no_profiles: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let grid = div()
            .w_full()
            .max_w(px(layout::COMPOSER_MAX_WIDTH_PT))
            .grid()
            .grid_cols(if no_profiles { 3 } else { 2 })
            .gap(px(10.0));

        if no_profiles {
            return grid
                .child(
                    suggestion_card(
                        t,
                        "home-new-network",
                        IconName::Database,
                        "PostgreSQL or MySQL",
                        "Host, SSH tunnel, or cloud proxy",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_connection_wizard(None, window, cx);
                    })),
                )
                .child(
                    suggestion_card(
                        t,
                        "home-new-sqlite",
                        IconName::File,
                        "Open a SQLite file",
                        "Local file, read and write",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_connection_wizard(Some(EngineKind::Sqlite), window, cx);
                    })),
                )
                .child(
                    suggestion_card(
                        t,
                        "home-cloud",
                        IconName::Cloud,
                        "Find it in the cloud",
                        "AWS, Google Cloud, or Azure",
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.route = Some(AppRoute::CloudAccounts);
                        cx.notify();
                    })),
                );
        }

        if !connected {
            // Offer the most recent profiles; production ones say so before connecting.
            let mut g = grid;
            for p in self.vm.profiles.iter().take(4) {
                let pid = p.id;
                let profile = p.clone();
                let title = if p.environment.is_production() {
                    format!("Review & connect {}", p.name)
                } else {
                    format!("Connect to {}", p.name)
                };
                g = g.child(
                    suggestion_card(
                        t,
                        SharedString::from(format!("home-connect-{pid}")),
                        IconName::Plug,
                        title,
                        format!(
                            "{} {} · {}",
                            env_symbol(p.environment),
                            p.environment.label(),
                            p.engine.display_name()
                        ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.selected_profile_id = Some(pid);
                        this.connect_profile(profile.clone(), cx);
                    })),
                );
            }
            return g;
        }

        let tables: Vec<String> = self
            .vm
            .selected_profile_id
            .map(|pid| {
                self.vm
                    .explorer
                    .objects
                    .iter()
                    .filter(|((p, _), _)| *p == pid)
                    .flat_map(|(_, objs)| objs.iter().map(|o| o.name.clone()))
                    .take(2)
                    .collect()
            })
            .unwrap_or_default();
        let first = tables
            .first()
            .cloned()
            .unwrap_or_else(|| "this database".to_string());
        let second = tables.get(1).cloned().unwrap_or_else(|| first.clone());
        let ideas: Vec<(IconName, String, &'static str)> = vec![
            (
                IconName::TrendingUp,
                format!("Show the 20 most recent rows in {first}"),
                "Read-only, uses ORDER BY and LIMIT",
            ),
            (
                IconName::BookOpen,
                format!("Explain the {first} table"),
                "Columns, keys, and what references it",
            ),
            (
                IconName::ScanSearch,
                format!("Find rows with missing values in {second}"),
                "Data-quality check, read-only",
            ),
            (
                IconName::Gauge,
                format!("Which indexes would speed up queries on {second}?"),
                "EXPLAIN only, nothing is changed",
            ),
        ];
        let mut g = grid;
        for (i, (icon, title, sub)) in ideas.into_iter().enumerate() {
            let q = title.clone();
            g = g.child(
                suggestion_card(t, SharedString::from(format!("idea-{i}")), icon, title, sub)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.submit_question(Some(q.clone()), window, cx);
                    })),
            );
        }
        let connection = self
            .selected_profile()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        // Only claim the schema as the source when table names were actually read from it.
        let label = if tables.is_empty() {
            format!("Suggestions for {connection} (its schema is not cached yet)")
        } else {
            format!("Suggested from the {connection} schema")
        };
        div()
            .w_full()
            .max_w(px(layout::COMPOSER_MAX_WIDTH_PT))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_secondary)
                    .child(label),
            )
            .child(g)
    }

    // ---------------------------------------------------------------------
    // Composer
    // ---------------------------------------------------------------------

    pub(super) fn render_composer(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let profile = self.selected_profile().cloned();
        let env = profile
            .as_ref()
            .map(|p| p.environment)
            .unwrap_or(Environment::Local);
        let is_prod = env.is_production();
        let mode = effective_mode(self.vm.ask.mode, env);
        let agent = self.vm.ask.resolved_agent().cloned();
        let busy = self
            .vm
            .ask
            .active_thread()
            .is_some_and(AgentThread::is_busy);

        let connected = profile
            .as_ref()
            .is_some_and(|p| self.vm.active_profile_ids.contains(&p.id));

        let conn_chip = div()
            .id("composer-conn")
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(32.0))
            .pl(px(10.0))
            .pr(px(6.0))
            .rounded_full()
            .border_1()
            .border_color(if self.vm.ask.show_profile_picker {
                t.border_strong
            } else {
                t.border
            })
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .child(lucide(IconName::Database, 14.0, t.text_secondary))
            .child(
                div()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_primary)
                    .child(
                        profile
                            .as_ref()
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| "Choose a connection".to_string()),
                    ),
            )
            .when_some(profile.as_ref(), |el, p| {
                el.child(env_badge(t, p.environment))
                    .when(!connected, |el| {
                        el.child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_secondary)
                                .child("offline"),
                        )
                    })
            })
            .child(lucide(IconName::ChevronDown, 13.0, t.text_secondary))
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.ask.show_profile_picker = !this.vm.ask.show_profile_picker;
                this.vm.ask.show_agent_picker = false;
                cx.notify();
            }));

        let agent_chip = div()
            .id("composer-agent")
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(32.0))
            .pl(px(10.0))
            .pr(px(6.0))
            .rounded_full()
            .border_1()
            .border_color(if self.vm.ask.show_agent_picker {
                t.border_strong
            } else {
                t.border
            })
            .when(self.vm.ask.show_agent_picker, |el| el.bg(t.surface_raised))
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .child(lucide(IconName::Bot, 14.0, t.text_secondary))
            .child(
                div()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if agent.is_some() {
                        t.text_primary
                    } else {
                        t.danger
                    })
                    .child(
                        agent
                            .as_ref()
                            .map(|a| a.kind.label().to_string())
                            .unwrap_or_else(|| {
                                if self.vm.ask.detecting {
                                    "Looking for agents…".to_string()
                                } else {
                                    "No agent found".to_string()
                                }
                            }),
                    ),
            )
            .child(lucide(IconName::ChevronDown, 13.0, t.text_secondary))
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.ask.show_agent_picker = !this.vm.ask.show_agent_picker;
                this.vm.ask.show_profile_picker = false;
                cx.notify();
            }));

        let segment =
            |id: &'static str, label: &'static str, icon: IconName, on: bool, disabled: bool| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded_full()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .when(on, |el| {
                        el.bg(if t.is_dark { t.popover } else { t.surface })
                            .shadow(t.shadow_low())
                            .text_color(t.text_primary)
                    })
                    .when(!on, |el| {
                        el.text_color(if disabled {
                            t.text_disabled
                        } else {
                            t.text_secondary
                        })
                    })
                    .when(!disabled, |el| el.cursor_pointer())
                    .child(lucide(
                        icon,
                        13.0,
                        if disabled {
                            t.text_disabled
                        } else if on {
                            t.text_primary
                        } else {
                            t.text_secondary
                        },
                    ))
                    .child(label)
            };

        let mode_toggle = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .h(px(32.0))
            .p(px(2.0))
            .rounded_full()
            .bg(t.surface_raised)
            .child(
                segment(
                    "mode-plan",
                    "Plan",
                    IconName::ListChecks,
                    mode == AgentMode::Plan,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.ask.mode = AgentMode::Plan;
                    cx.notify();
                })),
            )
            .child(
                segment(
                    "mode-act",
                    "Act",
                    if is_prod {
                        IconName::Lock
                    } else {
                        IconName::Zap
                    },
                    mode == AgentMode::Act,
                    is_prod,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !is_prod {
                        this.vm.ask.mode = AgentMode::Act;
                        cx.notify();
                    }
                })),
            );

        let send = div()
            .id("composer-send")
            .size(px(34.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if busy { t.surface_raised } else { t.accent })
            .when(!busy, |el| el.cursor_pointer())
            .child(lucide(
                if busy {
                    IconName::LoaderCircle
                } else {
                    IconName::ArrowUp
                },
                17.0,
                if busy { t.text_secondary } else { t.on_accent },
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                if !busy {
                    this.submit_question(None, window, cx);
                }
            }));

        let composer = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .pt(px(14.0))
            .pb(px(10.0))
            .pl(px(18.0))
            .pr(px(10.0))
            .rounded(px(radii::CHAT))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_med())
            .child(
                div()
                    .text_size(px(15.0))
                    .child(Input::new(&self.ask_input).appearance(false)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(conn_chip)
                    .child(agent_chip)
                    .child(mode_toggle)
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(match mode {
                                AgentMode::Plan => "Every step waits for you",
                                AgentMode::Act => "Reads run, writes ask",
                            }),
                    )
                    .child(send),
            );

        let mut wrap = div()
            .relative()
            .w_full()
            .max_w(px(layout::COMPOSER_MAX_WIDTH_PT))
            .child(composer);

        if self.vm.ask.show_agent_picker {
            wrap = wrap.child(self.render_agent_picker(t, cx));
        }
        if self.vm.ask.show_profile_picker {
            wrap = wrap.child(self.render_profile_picker(t, cx));
        }
        wrap
    }

    fn render_agent_picker(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.vm.ask.resolved_agent().map(|a| a.kind);
        let mut list = popover_surface(t)
            .absolute()
            .bottom(px(64.0))
            .left(px(150.0))
            .w(px(380.0))
            .p(px(6.0))
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(10.0))
                    .pt(px(6.0))
                    .pb(px(4.0))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_secondary)
                            .child("Found on this Mac"),
                    )
                    .child(
                        soft_button(t, ButtonTone::Ghost, ButtonSize::Small, "Re-scan", false)
                            .id("agent-rescan-top")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.detect_local_agents(cx);
                            })),
                    ),
            );
        let mut notes: Vec<String> = Vec::new();
        for a in &self.vm.ask.agents {
            let kind = a.kind;
            let readiness = a.readiness();
            let selectable = a.is_ready();
            let is_sel = selected == Some(kind);
            let detail = match &a.path {
                Some(p) => p.display().to_string(),
                None => "Not found in PATH".to_string(),
            };
            let (pill, tone) = match readiness {
                _ if is_sel => ("Selected", SemanticTone::Neutral),
                ds_agent::AgentReadiness::Ready => ("Ready", SemanticTone::Success),
                ds_agent::AgentReadiness::NotInstalled => ("Not installed", SemanticTone::Neutral),
                ds_agent::AgentReadiness::NotSignedIn => ("Not signed in", SemanticTone::Warning),
                ds_agent::AgentReadiness::UnknownSignIn => {
                    ("Sign-in unknown", SemanticTone::Neutral)
                }
            };
            if matches!(
                readiness,
                ds_agent::AgentReadiness::NotSignedIn | ds_agent::AgentReadiness::UnknownSignIn
            ) && let Some(fix) = a.remediation()
            {
                let lead = match readiness {
                    ds_agent::AgentReadiness::NotSignedIn => {
                        format!("{} needs a sign-in first.", kind.label())
                    }
                    _ => format!("{}:", kind.label()),
                };
                notes.push(format!("{lead} {fix}"));
            }
            list = list.child(
                div()
                    .id(SharedString::from(format!("agent-{}", kind.binary_name())))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .when(is_sel, |el| el.bg(t.surface_raised))
                    .when(selectable, |el| {
                        el.cursor_pointer().hover(|s| s.bg(t.surface_hover))
                    })
                    .when(!selectable, |el| el.opacity(0.8))
                    .child(monogram(t, kind.monogram(), 30.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(type_scale::LABEL))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if selectable {
                                                t.text_primary
                                            } else {
                                                t.text_secondary
                                            })
                                            .child(kind.label()),
                                    )
                                    .children(a.version.clone().map(|v| {
                                        div()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(t.text_secondary)
                                            .child(v)
                                    })),
                            )
                            .child(
                                div()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(detail),
                            ),
                    )
                    .child(if is_sel {
                        div()
                            .flex_shrink_0()
                            .h(px(20.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .bg(t.accent)
                            .text_size(px(type_scale::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.on_accent)
                            .child("✓ Selected")
                    } else {
                        status_pill(
                            t,
                            match readiness {
                                ds_agent::AgentReadiness::NotSignedIn => "△ Not signed in",
                                _ => pill,
                            },
                            tone,
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if selectable {
                            this.vm.ask.selected_agent = Some(kind);
                            this.vm.ask.show_agent_picker = false;
                            cx.notify();
                        }
                    })),
            );
        }
        if self.vm.ask.agents.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(if self.vm.ask.detecting {
                        "Scanning PATH…"
                    } else {
                        "No supported agent CLI was found."
                    }),
            );
        }
        if !notes.is_empty() {
            list = list
                .child(div().h(px(1.0)).mx(px(6.0)).my(px(4.0)).bg(t.border))
                .children(notes.into_iter().map(|n| {
                    div()
                        .px(px(10.0))
                        .py(px(4.0))
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(18.0))
                        .text_color(t.text_secondary)
                        .child(n)
                }));
        }
        list
    }

    fn render_profile_picker(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = popover_surface(t)
            .absolute()
            .bottom(px(64.0))
            .left(px(0.0))
            .w(px(360.0))
            .p(px(6.0))
            .gap(px(2.0))
            .child(
                div()
                    .px(px(10.0))
                    .pt(px(8.0))
                    .pb(px(6.0))
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_secondary)
                    .child("Connections"),
            );
        for p in self.vm.profiles.iter().take(10) {
            let pid = p.id;
            let profile = p.clone();
            let connected = self.vm.active_profile_ids.contains(&pid);
            let selected = self.vm.selected_profile_id == Some(pid);
            list = list.child(
                div()
                    .id(SharedString::from(format!("pick-{pid}")))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .when(selected, |el| el.bg(t.surface_raised))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(
                        div()
                            .size(px(8.0))
                            .rounded_full()
                            .when(connected, |el| el.bg(t.success))
                            .when(!connected, |el| {
                                el.border_1().border_color(t.text_secondary)
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(p.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child(format!(
                                        "{} · {}",
                                        p.engine.display_name(),
                                        if connected {
                                            "Connected"
                                        } else {
                                            "Not connected"
                                        }
                                    )),
                            ),
                    )
                    .child(env_badge(t, p.environment))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.selected_profile_id = Some(pid);
                        this.vm.ask.show_profile_picker = false;
                        if !this.vm.active_profile_ids.contains(&pid) {
                            this.connect_profile(profile.clone(), cx);
                        } else {
                            cx.notify();
                        }
                    })),
            );
        }
        list.child(div().h(px(1.0)).mx(px(6.0)).my(px(4.0)).bg(t.border))
            .child(
                div()
                    .id("pick-new")
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .text_size(px(type_scale::LABEL))
                    .text_color(t.text_primary)
                    .child(lucide(IconName::Plus, 14.0, t.text_secondary))
                    .child("Add a connection…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.vm.ask.show_profile_picker = false;
                        this.open_connection_wizard(None, window, cx);
                    })),
            )
    }

    // ---------------------------------------------------------------------
    // Thread
    // ---------------------------------------------------------------------

    fn render_thread(
        &self,
        t: &AstryxTokens,
        thread: &AgentThread,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let profile = thread
            .profile_id
            .and_then(|id| self.vm.profiles.iter().find(|p| p.id == id));
        let mut col = div()
            .w_full()
            .max_w(px(layout::THREAD_MAX_WIDTH_PT))
            .flex()
            .flex_col()
            .gap(px(28.0))
            .pt(px(8.0))
            .pb(px(24.0));
        for turn in &thread.turns {
            col = col.child(self.render_turn(t, thread, turn, cx));
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(52.0))
                    .px(px(20.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(type_scale::HEADING_3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(thread.title.clone()),
                    )
                    .when_some(profile, |el, p| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(lucide(IconName::Database, 13.0, t.text_secondary))
                                .child(p.name.clone())
                                .child(env_badge(t, p.environment)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(lucide(IconName::Bot, 13.0, t.text_secondary))
                            .child(format!(
                                "{} · {}",
                                thread.agent.label(),
                                thread.mode.label()
                            )),
                    )
                    .child(
                        soft_button(
                            t,
                            ButtonTone::Secondary,
                            ButtonSize::Small,
                            "New thread",
                            false,
                        )
                        .id("thread-new")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_new_thread(window, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("thread-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(28.0))
                    .child(col),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .px(px(28.0))
                    .pb(px(18.0))
                    .pt(px(6.0))
                    .child(self.render_composer(t, cx)),
            )
    }

    fn render_turn(
        &self,
        t: &AstryxTokens,
        thread: &AgentThread,
        turn: &ThreadTurn,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let thread_id = thread.id;
        let turn_id = turn.id;

        let question = div().flex().justify_end().child(
            div()
                .max_w(px(560.0))
                .px(px(16.0))
                .py(px(10.0))
                .rounded(px(20.0))
                .bg(t.surface_raised)
                .text_size(px(type_scale::BODY + 0.5))
                .line_height(px(21.0))
                .text_color(t.text_primary)
                .child(turn.question.clone()),
        );

        let agent_head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(monogram(t, thread.agent.monogram(), 26.0))
            .child(
                div()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(thread.agent.label()),
            )
            .child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(format!(
                        "{} mode · {}",
                        thread.mode.label(),
                        turn.asked_at.format("%d/%m/%Y %H:%M UTC")
                    )),
            );

        let mut body = div().flex().flex_col().gap(px(14.0)).child(agent_head);

        match &turn.status {
            TurnStatus::Planning => {
                let label = match turn.planning_tables {
                    None => "Reading the schema…".to_string(),
                    Some(0) => "Planning without any schema details…".to_string(),
                    Some(1) => "Planning from the schema of 1 table…".to_string(),
                    Some(n) => format!("Planning from the schema of {n} tables…"),
                };
                let bar = |w: f32| {
                    div()
                        .h(px(10.0))
                        .w(px(w))
                        .rounded_full()
                        .bg(t.surface_raised)
                };
                let skeleton = |id: &'static str| {
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(14.0))
                        .py(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .border_1()
                        .border_color(t.border_subtle)
                        .child(div().size(px(22.0)).rounded_full().bg(t.surface_raised))
                        .child(bar(220.0))
                        .child(div().flex_1())
                        .child(bar(56.0))
                };
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .pl(px(14.0))
                            .pr(px(8.0))
                            .py(px(8.0))
                            .rounded(px(radii::CONTAINER))
                            .bg(t.sunken)
                            .child(spinner(
                                SharedString::from(format!("plan-spin-{turn_id}")),
                                15.0,
                                t.text_secondary,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(type_scale::LABEL))
                                    .text_color(t.text_secondary)
                                    .child(label),
                            )
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Secondary,
                                    ButtonSize::Small,
                                    "Stop",
                                    false,
                                )
                                .id(SharedString::from(format!("stop-{turn_id}")))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.stop_planning(thread_id, turn_id, cx);
                                    },
                                )),
                            ),
                    )
                    .child(skeleton("plan-skeleton-1"))
                    .child(skeleton("plan-skeleton-2"));
            }
            TurnStatus::Stopped => {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(state_banner(
                            t,
                            SemanticTone::Neutral,
                            "Stopped",
                            format!(
                                "You stopped {} before it made a plan. Nothing ran on the database.",
                                thread.agent.label()
                            ),
                            None,
                        ))
                        .child(
                            div().flex().child(
                                soft_button(
                                    t,
                                    ButtonTone::Secondary,
                                    ButtonSize::Small,
                                    "Try again",
                                    false,
                                )
                                .id(SharedString::from(format!("retry-{turn_id}")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.retry_turn(thread_id, turn_id, cx);
                                })),
                            ),
                        ),
                );
            }
            TurnStatus::Failed {
                message,
                remediation,
            } => {
                let other = self
                    .vm
                    .ask
                    .agents
                    .iter()
                    .filter(|a| a.kind != thread.agent && a.is_ready())
                    .min_by_key(|a| a.readiness() != ds_agent::AgentReadiness::Ready)
                    .map(|a| a.kind);
                let mut actions = div().flex().flex_wrap().gap(px(6.0)).child(
                    soft_button(
                        t,
                        ButtonTone::Secondary,
                        ButtonSize::Small,
                        "Try again",
                        false,
                    )
                    .id(SharedString::from(format!("retry-{turn_id}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.retry_turn(thread_id, turn_id, cx);
                    })),
                );
                if let Some(kind) = other {
                    actions = actions.child(
                        soft_button(
                            t,
                            ButtonTone::Ghost,
                            ButtonSize::Small,
                            format!("Use {} instead", kind.label()),
                            false,
                        )
                        .id(SharedString::from(format!("retry-other-{turn_id}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.retry_turn_with(thread_id, turn_id, kind, cx);
                        })),
                    );
                }
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.danger_bg)
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.danger)
                                .child(format!(
                                    "✕ {} stopped before it made a plan",
                                    thread.agent.label()
                                )),
                        )
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(radii::ELEMENT))
                                .bg(t.surface)
                                .font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::CODE))
                                .line_height(px(18.0))
                                .text_color(t.text_primary)
                                .child(message.clone()),
                        )
                        .children(remediation.clone().map(|r| {
                            div()
                                .text_size(px(type_scale::SMALL))
                                .line_height(px(18.0))
                                .text_color(t.danger)
                                .child(format!(
                                    "What to do: {r} Database Studio never stores agent keys."
                                ))
                        }))
                        .child(actions),
                );
            }
            TurnStatus::Ready | TurnStatus::Summarising => {
                if let Some(plan) = &turn.plan {
                    if !plan.summary.trim().is_empty() {
                        body = body.child(
                            div()
                                .text_size(px(type_scale::BODY + 0.5))
                                .line_height(px(22.0))
                                .text_color(t.text_primary)
                                .child(plan.summary.clone()),
                        );
                    }
                    if !plan.steps.is_empty() {
                        let mut steps = div().flex().flex_col().gap(px(8.0)).child(section_header(
                            t,
                            format!(
                                "Plan · {} step{}",
                                plan.steps.len(),
                                if plan.steps.len() == 1 { "" } else { "s" }
                            ),
                        ));
                        for (idx, step) in plan.steps.iter().enumerate() {
                            if let Some(run) = turn.steps.get(idx) {
                                steps = steps.child(
                                    self.render_step(t, thread, turn_id, idx, step, run, cx),
                                );
                            }
                        }
                        body = body.child(steps);
                    }
                    if let Some(answer) = plan.answer.as_ref().filter(|a| !a.trim().is_empty()) {
                        body = body.child(
                            div()
                                .text_size(px(type_scale::BODY + 0.5))
                                .line_height(px(22.0))
                                .text_color(t.text_primary)
                                .child(answer.clone()),
                        );
                    }
                    if matches!(turn.status, TurnStatus::Summarising) {
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(lucide(IconName::LoaderCircle, 14.0, t.text_secondary))
                                .child("Summarising the shared result rows…"),
                        );
                    }
                    if let Some(summary) = &turn.summary {
                        body = body.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .px(px(14.0))
                                .py(px(12.0))
                                .rounded(px(radii::CONTAINER))
                                .bg(t.sunken)
                                .child(section_header(t, "What the results say"))
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .line_height(px(21.0))
                                        .text_color(t.text_primary)
                                        .child(summary.clone()),
                                ),
                        );
                    }
                    let follow_ups: Vec<String> = turn
                        .summary_follow_ups
                        .iter()
                        .chain(plan.follow_ups.iter())
                        .take(4)
                        .cloned()
                        .collect();
                    if !follow_ups.is_empty() {
                        let mut row = div().flex().flex_wrap().gap(px(6.0));
                        for (i, f) in follow_ups.into_iter().enumerate() {
                            let q = f.clone();
                            row = row.child(
                                chip(t, f, false)
                                    .id(SharedString::from(format!("fu-{turn_id}-{i}")))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.submit_question(Some(q.clone()), window, cx);
                                    })),
                            );
                        }
                        body = body.child(row);
                    }
                }
            }
        }

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(question)
            .child(body)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_step(
        &self,
        t: &AstryxTokens,
        thread: &AgentThread,
        turn_id: Uuid,
        idx: usize,
        step: &ds_agent::PlanStep,
        run: &crate::state::StepRun,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let thread_id = thread.id;
        let profile_id = thread.profile_id;
        let sql = step.sql.clone();
        let is_write = step.access == StepAccess::Write;
        let blocked = matches!(run.policy, StepPolicy::Blocked { .. });

        let (access_label, access_tone) = match (step.access, blocked) {
            (_, true) => ("Blocked", SemanticTone::Danger),
            (StepAccess::Write, false) => ("Write", SemanticTone::Warning),
            (StepAccess::Read, false) => ("Read", SemanticTone::Neutral),
        };
        let status_pill_el = match &run.status {
            StepStatus::Proposed => match &run.policy {
                StepPolicy::AutoRun => Some(status_pill(t, "Queued", SemanticTone::Accent)),
                StepPolicy::NeedsApproval => {
                    Some(status_pill(t, "Waiting for you", SemanticTone::Neutral))
                }
                StepPolicy::Blocked { .. } => None,
            },
            StepStatus::Running => Some(status_pill(t, "Running…", SemanticTone::Accent)),
            StepStatus::Done(_) => Some(status_pill(t, "✓ Done", SemanticTone::Success)),
            StepStatus::Failed(_) => Some(status_pill(t, "✕ Failed", SemanticTone::Danger)),
            StepStatus::Skipped => Some(status_pill(t, "Skipped", SemanticTone::Neutral)),
        };

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(22.0))
                    .rounded_full()
                    .bg(t.surface_raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(type_scale::CAPTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(format!("{}", idx + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::LABEL + 0.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(step.title.clone()),
            )
            .child(status_pill(t, access_label, access_tone))
            .children(status_pill_el);

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(if is_write && !blocked {
                t.warning
            } else {
                t.border
            })
            .child(header);

        if let Some(r) = step.rationale.as_ref().filter(|r| !r.trim().is_empty()) {
            card = card.child(
                div()
                    .text_size(px(type_scale::SMALL + 0.5))
                    .line_height(px(19.0))
                    .text_color(t.text_secondary)
                    .child(r.clone()),
            );
        }

        if run.show_sql {
            card = card.child(sql_block(t, &step.sql));
        }
        if let Some(reason) = &step.destructive_reason {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.danger_bg)
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.danger)
                    .child(lucide(IconName::TriangleAlert, 14.0, t.danger))
                    .child(reason.clone()),
            );
        }
        if let StepPolicy::Blocked { reason } = &run.policy {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.prod_bg)
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.prod_fg)
                    .child(lucide(IconName::Lock, 14.0, t.prod_fg))
                    .child(reason.clone()),
            );
        }
        match &run.status {
            StepStatus::Done(res) => {
                card = card.child(result_preview(t, res));
            }
            StepStatus::Failed(msg) => {
                card = card.child(
                    div()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.danger_bg)
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.danger)
                        .child(msg.clone()),
                );
            }
            _ => {}
        }

        // Actions
        let mut actions = div().flex().flex_wrap().items_center().gap(px(6.0));
        let can_run =
            matches!(run.status, StepStatus::Proposed | StepStatus::Failed(_)) && !blocked;
        if can_run && is_write {
            actions = actions.child(
                soft_button(
                    t,
                    ButtonTone::Primary,
                    ButtonSize::Small,
                    "Review change…",
                    false,
                )
                .id(SharedString::from(format!("review-{turn_id}-{idx}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_review(thread_id, turn_id, idx, window, cx);
                })),
            );
        } else if can_run {
            actions = actions.child(
                soft_button(
                    t,
                    ButtonTone::Primary,
                    ButtonSize::Small,
                    if matches!(run.status, StepStatus::Failed(_)) {
                        "Run again"
                    } else {
                        "Run"
                    },
                    false,
                )
                .id(SharedString::from(format!("run-{turn_id}-{idx}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_step(thread_id, turn_id, idx, true, cx);
                })),
            );
        }
        if matches!(run.status, StepStatus::Proposed) {
            actions = actions.child(
                soft_button(t, ButtonTone::Ghost, ButtonSize::Small, "Skip", false)
                    .id(SharedString::from(format!("skip-{turn_id}-{idx}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.skip_step(thread_id, turn_id, idx, cx);
                    })),
            );
        }
        actions = actions
            .child(
                soft_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Small,
                    if run.show_sql { "Hide SQL" } else { "Show SQL" },
                    false,
                )
                .id(SharedString::from(format!("sql-{turn_id}-{idx}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_step_sql(thread_id, turn_id, idx, cx);
                })),
            )
            .child(
                soft_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Small,
                    "Open in editor",
                    false,
                )
                .id(SharedString::from(format!("edit-{turn_id}-{idx}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_sql_in_editor(profile_id, sql.clone(), window, cx);
                })),
            );
        card.child(actions)
    }

    // ---------------------------------------------------------------------
    // Review dialog for write steps
    // ---------------------------------------------------------------------

    pub(super) fn render_review_dialog(
        &self,
        t: &AstryxTokens,
        thread_id: Uuid,
        turn_id: Uuid,
        idx: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(thread) = self.vm.ask.threads.iter().find(|x| x.id == thread_id) else {
            return div().into_any_element();
        };
        let Some(turn) = thread.turns.iter().find(|x| x.id == turn_id) else {
            return div().into_any_element();
        };
        let (Some(plan), Some(run)) = (turn.plan.as_ref(), turn.steps.get(idx)) else {
            return div().into_any_element();
        };
        let Some(step) = plan.steps.get(idx) else {
            return div().into_any_element();
        };
        let profile = thread
            .profile_id
            .and_then(|id| self.vm.profiles.iter().find(|p| p.id == id));
        let blocked = matches!(run.policy, StepPolicy::Blocked { .. });
        let running = matches!(run.status, StepStatus::Running);
        let review = self
            .vm
            .ask
            .review
            .as_ref()
            .filter(|r| r.is_for(thread_id, turn_id, idx));
        let outcome = self
            .vm
            .ask
            .write_outcomes
            .get(&(turn_id, idx))
            .filter(|_| matches!(run.status, StepStatus::Failed(_)))
            .filter(|_| !review.is_some_and(|r| r.failure_acknowledged));
        let facts = ds_agent::describe_write(&step.sql);
        let destructive = facts.destructive.is_some() && !blocked;
        let confirm_word = facts.confirm_word();
        let typed = self.review_confirm_text(cx);
        let confirmed = confirm_word
            .as_deref()
            .is_none_or(|w| ds_agent::confirmation_matches(&typed, w));
        let target_table = facts
            .target_table()
            .map(str::to_string)
            .unwrap_or_else(|| "the table".to_string());

        // Facts row: kind, estimate, and mode or policy.
        let estimate_value = match review.map(|r| &r.estimate) {
            Some(RowEstimate::Rows(n)) => format!("≈ {} in {target_table}", group_thousands(*n)),
            Some(RowEstimate::Pending) => "Estimating…".to_string(),
            Some(RowEstimate::NotEstimated(_)) | None => "Not estimated".to_string(),
        };
        let estimate_note = match review.map(|r| &r.estimate) {
            Some(RowEstimate::Rows(_)) => Some(
                "The estimate comes from the database planner (EXPLAIN); nothing ran to get it."
                    .to_string(),
            ),
            Some(RowEstimate::NotEstimated(why)) => Some(format!("Not estimated: {why}.")),
            _ => None,
        };
        let (third_key, third_value) = if let StepPolicy::Blocked { .. } = &run.policy {
            (
                "Policy",
                match profile {
                    Some(p) if p.environment.is_production() => "Production, read-only",
                    _ => "Read-only profile",
                }
                .to_string(),
            )
        } else if destructive {
            ("Undo", "Not possible".to_string())
        } else {
            ("Mode", format!("{} · reviewed", thread.mode.label()))
        };
        let fact = |k: &'static str, v: String| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(12.0))
                .py(px(10.0))
                .child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child(k),
                )
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(v),
                )
        };
        let facts_row = div()
            .flex()
            .rounded(px(radii::CONTAINER))
            .border_1()
            .border_color(t.border)
            .child(fact("Kind", facts.kind_label()))
            .child(div().w(px(1.0)).bg(t.border_subtle))
            .child(fact("Estimated rows", estimate_value))
            .child(div().w(px(1.0)).bg(t.border_subtle))
            .child(fact(third_key, third_value));

        let data_change = matches!(
            facts.verb.as_str(),
            "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "REPLACE"
        );
        let implicit_commit = profile.is_some_and(|p| {
            matches!(p.engine, EngineKind::Mysql | EngineKind::MariaDb) && !data_change
        });

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(format!(
                        "Step {} of “{}”, planned by {}",
                        idx + 1,
                        thread.title,
                        thread.agent.label()
                    )),
            )
            .when_some(profile, |el, p| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.sunken)
                        .child(lucide(IconName::Database, 14.0, t.text_secondary))
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(p.name.clone()),
                        )
                        .child(env_badge(t, p.environment))
                        .child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(format!(
                                    "{} · {}",
                                    p.engine.display_name(),
                                    if p.readonly {
                                        "read-only"
                                    } else {
                                        "read-write"
                                    }
                                )),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_header(t, "The exact SQL that will run"))
                    .child(sql_block(t, &step.sql)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(facts_row)
                    .children(estimate_note.map(|n| {
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(n)
                    })),
            );

        if let Some(outcome) = outcome {
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.danger)
                            .child(format!("✕ {}", outcome.title())),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.surface)
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_primary)
                            .child(outcome.error().to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.danger)
                            .child(outcome.consequence(&target_table)),
                    ),
            );
        } else if destructive {
            let word = confirm_word.clone().unwrap_or_default();
            let mut danger = div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(radii::CONTAINER))
                .bg(t.danger_bg)
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.danger)
                        .child(format!(
                            "✕ {}",
                            facts.destructive.clone().unwrap_or_default()
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.0))
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.danger)
                        .child("There is no undo once it commits. Type")
                        .child(
                            div()
                                .font_family(type_scale::MONO_FAMILY)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(word.clone()),
                        )
                        .child("to confirm."),
                );
            if let Some(input) = review.and_then(|r| r.confirm_input.as_ref()) {
                danger = danger.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.danger)
                                .child(if facts.target.is_some() {
                                    "Table name"
                                } else {
                                    "Statement keyword"
                                }),
                        )
                        .child(
                            div()
                                .px(px(10.0))
                                .h(px(34.0))
                                .flex()
                                .items_center()
                                .rounded(px(radii::ELEMENT))
                                .bg(t.surface)
                                .border_1()
                                .border_color(if confirmed {
                                    t.success
                                } else {
                                    t.border_strong
                                })
                                .font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::LABEL))
                                .child(Input::new(input).appearance(false)),
                        )
                        .when(confirmed, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.success)
                                    .child(lucide(IconName::Check, 12.0, t.success))
                                    .child("Name matches"),
                            )
                        }),
                );
            }
            content = content.child(danger);
        }
        if let StepPolicy::Blocked { reason } = &run.policy {
            content = content.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.prod_bg)
                    .child(lucide(IconName::Lock, 15.0, t.prod_fg))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.prod_fg)
                            .child(format!("■ Blocked. {reason}")),
                    ),
            );
        }
        content = content.when(!blocked, |el| el.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child(lucide(IconName::ShieldCheck, 14.0, t.text_secondary))
                .child(if implicit_commit {
                    "MySQL and MariaDB commit schema changes immediately, so this runs without a transaction. Writes are never retried automatically."
                } else {
                    "Runs in one transaction. If anything fails it rolls back, and writes are never retried automatically."
                }),
        ));

        let sql_for_copy = step.sql.clone();
        let mut footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                soft_button(t, ButtonTone::Ghost, ButtonSize::Medium, "Copy SQL", false)
                    .id("review-copy")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                            sql_for_copy.clone(),
                        ));
                        this.vm.banner_info = Some("SQL copied.".to_string());
                        cx.notify();
                    })),
            )
            .child(
                soft_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Medium,
                    "Open in editor",
                    false,
                )
                .id("review-open-editor")
                .on_click({
                    let sql = step.sql.clone();
                    let pid = thread.profile_id;
                    cx.listener(move |this, _, window, cx| {
                        this.vm.modal = None;
                        this.open_sql_in_editor(pid, sql.clone(), window, cx);
                    })
                }),
            )
            .child(div().flex_1());

        let profile_id = thread.profile_id;
        footer = footer.child(if running {
            soft_button(
                t,
                ButtonTone::Secondary,
                ButtonSize::Medium,
                "Cancel",
                false,
            )
            .id("review-cancel")
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cancel_running_write(profile_id, cx);
            }))
        } else {
            soft_button(
                t,
                ButtonTone::Secondary,
                ButtonSize::Medium,
                "Back to thread",
                false,
            )
            .id("review-cancel")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.modal = None;
                cx.notify();
            }))
        });

        let run_button = if running {
            div()
                .id("review-run")
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(ds_design_system::sizes::ELEMENT_MD))
                .px(px(12.0))
                .rounded(px(radii::ELEMENT))
                .bg(t.accent)
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.on_accent)
                .child(spinner("review-run-spin", 14.0, t.on_accent))
                .child("Running…")
        } else if outcome.is_some() {
            soft_button(
                t,
                ButtonTone::Primary,
                ButtonSize::Medium,
                "Review again",
                false,
            )
            .id("review-run")
            .on_click(cx.listener(|this, _, window, cx| {
                this.review_again(window, cx);
            }))
        } else {
            let disabled = blocked || (destructive && !confirmed);
            soft_button(
                t,
                if destructive {
                    ButtonTone::Destructive
                } else {
                    ButtonTone::Primary
                },
                ButtonSize::Medium,
                facts.action_label(),
                disabled,
            )
            .id("review-run")
            .on_click(cx.listener(move |this, _, _, cx| {
                if !disabled {
                    this.run_step(thread_id, turn_id, idx, true, cx);
                }
            }))
        };
        footer = footer.child(run_button);

        let title = if destructive {
            "Review destructive change"
        } else {
            "Review change"
        };
        dialog_frame(t, title, 640.0, content, footer, cx).into_any_element()
    }
}

/// `12480` → `12,480`.
pub(super) fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Centred dialog on a scrim. Clicking the scrim closes it.
pub(super) fn dialog_frame(
    t: &AstryxTokens,
    title: impl Into<String>,
    width: f32,
    content: impl IntoElement,
    footer: impl IntoElement,
    cx: &mut Context<StudioShell>,
) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .child(
            div()
                .id("dialog-scrim")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(t.scrim)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.modal = None;
                    cx.notify();
                })),
        )
        .child(
            div()
                .id("dialog")
                .relative()
                .w(px(width))
                .max_w_full()
                .max_h_full()
                .flex()
                .flex_col()
                .rounded(px(radii::PAGE))
                .bg(t.popover)
                .shadow(t.shadow_high())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(24.0))
                        .pt(px(20.0))
                        .pb(px(12.0))
                        .child(
                            div()
                                .text_size(px(type_scale::HEADING_2))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(title.into()),
                        )
                        .child(
                            icon_button_base(t, false)
                                .id("dialog-close")
                                .child(lucide(IconName::X, 16.0, t.text_secondary))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.modal = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .id("dialog-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(24.0))
                        .pb(px(8.0))
                        .child(content),
                )
                .child(div().px(px(24.0)).pt(px(12.0)).pb(px(20.0)).child(footer)),
        )
}

fn suggestion_card(
    t: &AstryxTokens,
    id: impl Into<SharedString>,
    icon: IconName,
    title: impl Into<String>,
    sub: impl Into<String>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.surface_hover;
    div()
        .id(id.into())
        .flex()
        .items_start()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(14.0))
        .rounded(px(radii::CONTAINER))
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(lucide(icon, 17.0, t.text_secondary))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(type_scale::LABEL + 0.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_primary)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child(sub.into()),
                ),
        )
}

pub(super) fn sql_block(t: &AstryxTokens, sql: &str) -> impl IntoElement {
    div()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(radii::ELEMENT))
        .bg(t.sunken)
        .border_1()
        .border_color(t.border_subtle)
        .font_family(type_scale::MONO_FAMILY)
        .text_size(px(type_scale::CODE))
        .line_height(px(19.0))
        .text_color(t.text_primary)
        .child(sql.trim().to_string())
}

fn result_preview(t: &AstryxTokens, res: &ds_engine::QueryExecutionResult) -> impl IntoElement {
    let Some(set) = res.result_sets.first() else {
        let affected = res
            .metrics
            .affected_rows
            .map(|n| format!("{n} row(s) affected"))
            .unwrap_or_else(|| "Statement completed".to_string());
        return div()
            .text_size(px(type_scale::SMALL))
            .text_color(t.text_secondary)
            .child(format!("{affected} · {} ms", res.metrics.elapsed_ms))
            .into_any_element();
    };
    let cols: Vec<String> = set
        .columns
        .iter()
        .take(RESULT_PREVIEW_COLS)
        .map(|c| c.name.clone())
        .collect();

    let mut grid = div()
        .flex()
        .flex_col()
        .rounded(px(radii::ELEMENT))
        .border_1()
        .border_color(t.border)
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .flex()
                .bg(t.sunken)
                .children(cols.iter().map(|c| {
                    div()
                        .flex_1()
                        .flex_basis(px(0.0))
                        .min_w_0()
                        .px(px(10.0))
                        .py(px(6.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(type_scale::CAPTION))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_secondary)
                        .child(c.clone())
                })),
        );
    for row in set.rows.iter().take(RESULT_PREVIEW_ROWS) {
        grid = grid.child(
            div()
                .w_full()
                .flex()
                .border_t_1()
                .border_color(t.border_subtle)
                .children(row.cells.iter().take(RESULT_PREVIEW_COLS).map(|v| {
                    div()
                        .flex_1()
                        .flex_basis(px(0.0))
                        .min_w_0()
                        .px(px(10.0))
                        .py(px(6.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::SMALL))
                        .text_color(if v.is_null() {
                            t.text_muted
                        } else {
                            t.text_primary
                        })
                        .child(v.display_truncated(60))
                })),
        );
    }
    let more_cols = set.columns.len().saturating_sub(RESULT_PREVIEW_COLS);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(grid)
        .child(
            div()
                .text_size(px(type_scale::CAPTION))
                .text_color(t.text_secondary)
                .child(format!(
                    "{} row{}{}{} · {} ms{}",
                    set.rows.len(),
                    if set.rows.len() == 1 { "" } else { "s" },
                    if set.rows.len() > RESULT_PREVIEW_ROWS {
                        format!(", showing {RESULT_PREVIEW_ROWS}")
                    } else {
                        String::new()
                    },
                    if more_cols > 0 {
                        format!(" · {more_cols} more column(s)")
                    } else {
                        String::new()
                    },
                    res.metrics.elapsed_ms,
                    if res.metrics.preview_capped {
                        " · preview cap reached"
                    } else {
                        ""
                    }
                )),
        )
        .into_any_element()
}

/// A rotating loader icon (static in offscreen previews).
pub(super) fn spinner(
    id: impl Into<SharedString>,
    size: f32,
    color: gpui_kit::Hsla,
) -> impl IntoElement {
    svg()
        .path(IconName::LoaderCircle.path())
        .size(px(size))
        .flex_shrink_0()
        .text_color(color)
        .with_animation(
            ElementId::Name(id.into()),
            Animation::new(std::time::Duration::from_millis(900)).repeat(),
            |icon, delta| icon.with_transformation(Transformation::rotate(percentage(delta))),
        )
}

#[cfg(test)]
mod tests {
    use super::group_thousands;

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(12_480), "12,480");
        assert_eq!(group_thousands(1_234_567), "1,234,567");
    }
}
