//! Ask: the AI-first home (new thread) and the conversation thread view.
//!
//! Layout follows the Astryx "soft" direction: a centred greeting, a large rounded composer
//! bound to a connection and a local agent, quiet suggestion cards, and plan cards whose
//! steps the user approves one by one.

use super::*;
use crate::state::{AgentThread, RowEstimate, StepStatus, ThreadTurn, TurnStatus};
use ds_agent::{StepAccess, StepPolicy, effective_mode};
use ds_design_system::{
    engine_badge, engine_glyph, env_badge, icon_button_sized, monogram_tinted, type_scale,
};
use ds_domain::{AgentMode, Environment};
use gpui_kit::{Animation, AnimationExt as _, ElementId, Transformation, percentage};

const RESULT_PREVIEW_ROWS: usize = 8;
const RESULT_PREVIEW_COLS: usize = 6;
/// A reader this close to the bottom of a chat keeps following new messages.
const FOLLOW_SLACK_PT: f32 = 96.0;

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
                "Paste a connection string and the form fills itself. Nothing is saved until you choose Save.".to_string(),
            )
        } else if let Some(p) = profile.as_ref() {
            (
                "What do you want to know?".to_string(),
                format!(
                    "Ask in plain words. {agent_label} plans the SQL; you approve what runs on {}.",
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
            .filter(|p| p.environment.is_production())
            .map(|p| p.name.clone());

        div()
            .id("ask-home")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .pt(px(24.0))
            .px(px(32.0))
            .pb(px(32.0))
            .gap(px(26.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .max_w(px(620.0))
                    .child(
                        div()
                            .text_size(px(type_scale::DISPLAY))
                            .line_height(px(38.0))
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
            .when_some(prod, |el, name| {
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
                        .child(lucide(IconName::Lock, 16.0, t.prod_fg))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(type_scale::BODY))
                                .line_height(px(20.0))
                                .text_color(t.prod_fg)
                                .child(
                                    gpui_kit::StyledText::new(format!(
                                        "{name} is production. The session is read-only and the agent stays in Plan mode, so every step waits for you."
                                    ))
                                    .with_highlights([(
                                        0..name.len() + " is production.".len(),
                                        gpui_kit::HighlightStyle {
                                            font_weight: Some(FontWeight::SEMIBOLD),
                                            ..Default::default()
                                        },
                                    )]),
                                ),
                        ),
                )
            })
            .child(self.render_composer(t, cx))
            .child(self.render_home_suggestions(t, connected, no_profiles, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_muted)
                    .child(lucide(IconName::ShieldCheck, 14.0, t.text_muted))
                    .child(if self.vm.settings.ai.share_result_rows {
                        "Agents run on your Mac through their own CLI and see the schema, plus the result rows you share. Sharing result rows is on."
                    } else {
                        "Agents run on your Mac through their own CLI and see the schema only. Sharing result rows is off."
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
        if no_profiles {
            let card = |id: &'static str,
                        icon: IconName,
                        tint: (gpui_kit::Hsla, gpui_kit::Hsla),
                        title: &'static str,
                        sub: &'static str| {
                let hover = t.surface_hover;
                div()
                    .id(id)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(16.0))
                    .rounded(px(radii::CONTAINER))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(
                        div()
                            .size(px(32.0))
                            .rounded_full()
                            .bg(tint.0)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(icon, 16.0, tint.1)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
                                    .child(sub),
                            ),
                    )
            };
            return div()
                .w_full()
                .max_w(px(layout::COMPOSER_MAX_WIDTH_PT))
                .grid()
                .grid_cols(3)
                .gap(px(10.0))
                .child(
                    card(
                        "home-new-network",
                        IconName::Database,
                        (t.info_bg, t.info),
                        "PostgreSQL or MySQL",
                        "Host, SSH tunnel, or cloud proxy",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_connection_wizard(None, window, cx);
                    })),
                )
                .child(
                    card(
                        "home-new-sqlite",
                        IconName::File,
                        (t.accent_secondary_bg, t.accent_secondary),
                        "Open a SQLite file",
                        "A local database file",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_connection_wizard(Some(EngineKind::Sqlite), window, cx);
                    })),
                )
                .child(
                    card(
                        "home-cloud",
                        IconName::Cloud,
                        (t.success_bg, t.success),
                        "Find it in the cloud",
                        "AWS, Google Cloud, or Azure",
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_cloud_picker(cx);
                    })),
                )
                .into_any_element();
        }

        let grid = div().w_full().grid().grid_cols(2).gap(px(8.0));

        let section = |label: String, grid: gpui_kit::Div| {
            div()
                .w_full()
                .max_w(px(layout::COMPOSER_MAX_WIDTH_PT))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .pl(px(4.0))
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_muted)
                        .child(label),
                )
                .child(grid)
        };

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
            return section("Connect to start asking".to_string(), g).into_any_element();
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
        let read_only = self
            .selected_profile()
            .is_some_and(|p| p.readonly || p.environment.is_production());
        let ideas: Vec<(String, String)> = vec![
            (
                format!("Show the 20 most recent rows in {first}"),
                format!("{first} · read-only"),
            ),
            (
                format!("Find rows with missing values in {second}"),
                "Data-quality check, read-only".to_string(),
            ),
            (
                format!("Explain the {first} table"),
                "Columns, keys, and references".to_string(),
            ),
            (
                format!("Which indexes would help {second}?"),
                if read_only {
                    "EXPLAIN only, read-only session".to_string()
                } else {
                    "EXPLAIN only, nothing changes".to_string()
                },
            ),
        ];
        let mut g = grid;
        for (i, (title, sub)) in ideas.into_iter().enumerate() {
            let q = title.clone();
            g = g.child(
                suggestion_card(t, SharedString::from(format!("idea-{i}")), title, sub).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.submit_question(Some(q.clone()), window, cx);
                    }),
                ),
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
        section(label, g).into_any_element()
    }

    // ---------------------------------------------------------------------
    // Composer
    // ---------------------------------------------------------------------

    /// The Plan | Act segmented control shared by the home composer and the follow-up pill.
    fn render_mode_toggle(
        &self,
        t: &AstryxTokens,
        id_prefix: &'static str,
        locked_label: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let env = self
            .selected_profile()
            .map(|p| p.environment)
            .unwrap_or(Environment::Local);
        let is_prod = env.is_production();
        let mode = effective_mode(self.vm.ask.mode, env);
        let segment = |id: SharedString, label: &'static str, on: bool, disabled: bool| {
            let fg = if on {
                t.text_primary
            } else if disabled {
                t.text_disabled
            } else {
                t.text_secondary
            };
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(28.0))
                .px(px(12.0))
                .rounded_full()
                .text_size(px(type_scale::LABEL))
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(fg)
                .when(on, |el| el.bg(t.surface).shadow(t.shadow_low()))
                .when(!disabled && !on, |el| el.cursor_pointer())
                .child(label)
        };
        let act_label = if is_prod && locked_label {
            "Act · locked"
        } else {
            "Act"
        };
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.0))
            .h(px(32.0))
            .p(px(2.0))
            .rounded_full()
            .bg(t.surface_raised)
            .child(
                segment(
                    SharedString::from(format!("{id_prefix}-plan")),
                    "Plan",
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
                    SharedString::from(format!("{id_prefix}-act")),
                    act_label,
                    mode == AgentMode::Act,
                    is_prod,
                )
                .when(is_prod && !locked_label, |el| {
                    el.child(lucide(IconName::Lock, 12.0, t.text_disabled))
                        .flex_row_reverse()
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !is_prod {
                        this.vm.ask.mode = AgentMode::Act;
                        cx.notify();
                    }
                })),
            )
    }

    fn render_send_button(
        &self,
        t: &AstryxTokens,
        size: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let busy = self
            .vm
            .ask
            .active_thread()
            .is_some_and(AgentThread::is_busy);
        let first_run = self.vm.profiles.is_empty();
        div()
            .id("composer-send")
            .flex_shrink_0()
            .size(px(size))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if busy { t.surface_raised } else { t.accent })
            .when(!busy, |el| el.cursor_pointer())
            .child(if busy {
                spinner("composer-send-spin", 16.0, t.text_secondary).into_any_element()
            } else {
                lucide(IconName::ArrowUp, 17.0, t.on_accent).into_any_element()
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if busy {
                    return;
                }
                if first_run {
                    this.paste_into_connection_wizard(window, cx);
                } else {
                    this.submit_question(None, window, cx);
                }
            }))
    }

    /// First run: the composer takes a connection string, so sending opens the connection
    /// dialog with the text in its paste field (nothing is parsed or saved here).
    pub(super) fn paste_into_connection_wizard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.ask_input.read(cx).value().trim().to_string();
        self.ask_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.open_connection_wizard(None, window, cx);
        if text.is_empty() {
            return;
        }
        // The paste field is created when the dialog first lays out, so fill it afterwards.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |_, window, cx| {
                if let Some(input) = super::settings::page_input(cx, "wizard-paste") {
                    input.update(cx, |i, cx| i.set_value(text.clone(), window, cx));
                }
            });
        });
    }

    /// The placeholder the shared composer input should show in the current context.
    pub(super) fn composer_placeholder(&self) -> String {
        if self.vm.ask.active_thread().is_some() {
            return "Ask a follow-up…".to_string();
        }
        if self.vm.profiles.is_empty() {
            return "postgres://app@db.example.com:5432/orders".to_string();
        }
        match self.selected_profile() {
            Some(p) if p.environment.is_production() => {
                format!("Ask about {}. Plans only, nothing runs without you", p.name)
            }
            Some(p) => format!("Ask about {}, or describe a change…", p.name),
            None => "Ask about your data, or describe a change…".to_string(),
        }
    }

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
        let first_run = self.vm.profiles.is_empty();

        let connected = profile
            .as_ref()
            .is_some_and(|p| self.vm.active_profile_ids.contains(&p.id));

        let attach = div()
            .flex_shrink_0()
            .size(px(34.0))
            .rounded_full()
            .bg(t.surface_raised)
            .flex()
            .items_center()
            .justify_center()
            .child(lucide(IconName::Plus, 16.0, t.text_disabled));

        let conn_chip = if first_run {
            div()
                .id("composer-conn")
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(32.0))
                .px(px(12.0))
                .rounded_full()
                .border_1()
                .border_dashed()
                .border_color(t.border_strong)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .child(lucide(IconName::Database, 14.0, t.text_secondary))
                .child("No database · offline")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_connection_wizard(None, window, cx);
                }))
        } else {
            div()
                .id("composer-conn")
                .flex_shrink(1.0)
                .min_w_0()
                .max_w(px(280.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(32.0))
                .pl(px(10.0))
                .pr(px(5.0))
                .rounded_full()
                .bg(if self.vm.ask.show_profile_picker {
                    t.active
                } else {
                    t.surface_raised
                })
                .cursor_pointer()
                .hover(|s| s.bg(t.active))
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_primary)
                .child(match profile.as_ref() {
                    Some(p) => engine_glyph(t, p.engine, 15.0).into_any_element(),
                    None => lucide(IconName::Database, 14.0, t.text_primary).into_any_element(),
                })
                .child(
                    // A long connection name ellipsises so the send button stays inside the
                    // composer; the environment pill keeps its full width.
                    div()
                        .min_w(px(56.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(
                            profile
                                .as_ref()
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| "Choose a connection".to_string()),
                        ),
                )
                .when_some(profile.as_ref(), |el, p| {
                    el.when(!connected, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(type_scale::SMALL))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(t.text_muted)
                                .child("offline"),
                        )
                    })
                    .child(env_pill(t, p.environment, None, 22.0))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.ask.show_profile_picker = !this.vm.ask.show_profile_picker;
                    this.vm.ask.show_agent_picker = false;
                    cx.notify();
                }))
        };

        let agent_chip = div()
            .id("composer-agent")
            .flex_shrink(1.0)
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(32.0))
            .pl(px(10.0))
            .pr(px(8.0))
            .rounded_full()
            .bg(if self.vm.ask.show_agent_picker {
                t.active
            } else {
                t.surface_raised
            })
            .cursor_pointer()
            .hover(|s| s.bg(t.active))
            .text_size(px(type_scale::LABEL))
            .font_weight(FontWeight::MEDIUM)
            .child(monogram_tinted(
                agent.as_ref().map(|a| a.kind.monogram()).unwrap_or("?"),
                18.0,
                9.5,
                t.surface,
                t.text_primary,
            ))
            .child(
                div()
                    .min_w(px(40.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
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
            .child(lucide(IconName::ChevronDown, 14.0, t.text_secondary))
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.ask.show_agent_picker = !this.vm.ask.show_agent_picker;
                this.vm.ask.show_profile_picker = false;
                cx.notify();
            }));

        let hint = if is_prod {
            "Production: plan only"
        } else {
            match mode {
                AgentMode::Plan => "Every step waits for you",
                AgentMode::Act => "Reads run, writes ask",
            }
        };

        let composer = div()
            .w_full()
            .min_h(px(112.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pt(px(14.0))
            .pb(px(10.0))
            .pl(px(16.0))
            .pr(px(12.0))
            .rounded(px(radii::PAGE))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_med())
            .child(
                div()
                    .h(px(44.0))
                    .text_size(px(15.0))
                    .line_height(px(22.0))
                    .child(Input::new(&self.ask_input).appearance(false)),
            )
            .child(
                // One row: the tools never wrap, the hint shrinks and ellipsises first, and
                // the send button always stays at the end.
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(attach)
                    .child(conn_chip)
                    .child(agent_chip)
                    .child(self.render_mode_toggle(t, "mode", false, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(4.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_muted)
                            .child(hint),
                    )
                    .child(self.render_send_button(t, 36.0, cx)),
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

    /// The compact single-line composer under a thread.
    fn render_follow_up_composer(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .relative()
            .w_full()
            .max_w(px(layout::THREAD_MAX_WIDTH_PT))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(8.0))
                    .pl(px(18.0))
                    .pr(px(8.0))
                    .rounded(px(radii::CHAT))
                    .bg(t.popover)
                    .border_1()
                    .border_color(t.border)
                    .shadow(t.shadow_med())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(14.5))
                            .child(Input::new(&self.ask_input).appearance(false)),
                    )
                    .child(self.render_mode_toggle(t, "fu-mode", true, cx))
                    .child(self.render_send_button(t, 34.0, cx)),
            )
    }

    fn render_agent_picker(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.vm.ask.resolved_agent().map(|a| a.kind);
        let mut list = div()
            .absolute()
            .bottom(px(58.0))
            .left(px(150.0))
            .w(px(380.0))
            .flex()
            .flex_col()
            .p(px(6.0))
            .gap(px(2.0))
            .rounded(px(radii::PANEL))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_high())
            .child(
                div()
                    .flex()
                    .items_center()
                    .pt(px(8.0))
                    .px(px(10.0))
                    .pb(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_muted)
                            .child("Found on this Mac"),
                    )
                    .child(
                        div()
                            .id("agent-rescan-top")
                            .h(px(24.0))
                            .px(px(6.0))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_secondary)
                            .child("Re-scan")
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
                Some(p) => tilde_home(&p.display().to_string()),
                None => "Not found in PATH".to_string(),
            };
            let (pill, bg, fg) = match readiness {
                _ if is_sel => ("Selected", t.accent, t.on_accent),
                ds_agent::AgentReadiness::Ready => ("Ready", t.success_bg, t.success),
                ds_agent::AgentReadiness::NotInstalled => {
                    ("Not installed", t.surface_raised, t.text_secondary)
                }
                ds_agent::AgentReadiness::NotSignedIn => ("Not signed in", t.warning_bg, t.warning),
                ds_agent::AgentReadiness::UnknownSignIn => {
                    ("Sign-in unknown", t.surface_raised, t.text_secondary)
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
                    .when(selectable && !is_sel, |el| {
                        el.cursor_pointer().hover(|s| s.bg(t.surface_hover))
                    })
                    .child(monogram_tinted(
                        kind.monogram(),
                        30.0,
                        11.5,
                        t.surface_raised,
                        t.text_primary,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .text_size(px(type_scale::BODY))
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
                                            .font_family(type_scale::MONO_FAMILY)
                                            .text_size(px(11.5))
                                            .text_color(t.text_muted)
                                            .child(v)
                                    })),
                            )
                            .child(
                                div()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(11.5))
                                    .line_height(px(16.0))
                                    .text_color(t.text_muted)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(px(20.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .bg(bg)
                            .text_size(px(type_scale::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(pill),
                    )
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
                    .text_color(t.text_muted)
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
                        .pt(px(6.0))
                        .px(px(10.0))
                        .pb(px(8.0))
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(17.0))
                        .text_color(t.text_muted)
                        .child(inline_code(&n, t.text_secondary))
                }));
        }
        list
    }

    fn render_profile_picker(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .absolute()
            .bottom(px(58.0))
            .left(px(48.0))
            .w(px(360.0))
            .flex()
            .flex_col()
            .p(px(6.0))
            .gap(px(2.0))
            .rounded(px(radii::PANEL))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_high())
            .child(
                div()
                    .px(px(10.0))
                    .pt(px(8.0))
                    .pb(px(6.0))
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_muted)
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
                            .flex_shrink_0()
                            .size(px(8.0))
                            .rounded_full()
                            .when(connected, |el| el.bg(t.success))
                            .when(!connected, |el| el.border_1().border_color(t.text_muted)),
                    )
                    .child(engine_badge(t, p.engine, 28.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(p.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
                                    .child(format!(
                                        "{} · {}",
                                        if connected {
                                            "Connected"
                                        } else {
                                            "Not connected"
                                        },
                                        p.engine.display_name(),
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
                    .text_size(px(type_scale::BODY))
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
            .gap(px(24.0))
            .pt(px(20.0))
            .pb(px(12.0));
        for turn in &thread.turns {
            col = col.child(self.render_turn(t, thread, turn, cx));
        }
        let thread_id = thread.id;
        let show_context = self.context_fits && !self.vm.ask.hide_context;

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(52.0))
                    .pl(px(20.0))
                    .pr(px(12.0))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(type_scale::HEADING_3))
                            .line_height(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(thread.title.clone()),
                    )
                    .when_some(profile, |el, p| {
                        el.child(engine_glyph(t, p.engine, 16.0)).child(env_pill(
                            t,
                            p.environment,
                            self.context_fits.then(|| p.name.clone()),
                            22.0,
                        ))
                    })
                    .when(self.context_fits, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_muted)
                                .whitespace_nowrap()
                                .child(match &thread.model {
                                    Some(m) => format!(
                                        "{} · {m} · {} mode",
                                        thread.agent.label(),
                                        thread.mode.label()
                                    ),
                                    None => format!(
                                        "{} · {} mode",
                                        thread.agent.label(),
                                        thread.mode.label()
                                    ),
                                }),
                        )
                    })
                    .when(!show_context, |el| {
                        el.child(
                            div()
                                .id("thread-open-editor")
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .h(px(32.0))
                                .px(px(10.0))
                                .rounded(px(radii::ELEMENT))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_hover))
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text_secondary)
                                .child(lucide(IconName::SquareTerminal, 16.0, t.text_secondary))
                                .child("Open SQL editor")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_thread_in_editor(thread_id, window, cx);
                                })),
                        )
                    })
                    .when(self.context_fits, |el| {
                        el.child(
                            icon_button_sized(t, 32.0, show_context)
                                .id("thread-toggle-context")
                                .child(lucide(
                                    if show_context {
                                        IconName::PanelRightClose
                                    } else {
                                        IconName::PanelRightOpen
                                    },
                                    16.0,
                                    t.text_secondary,
                                ))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(if show_context {
                                        "Hide context"
                                    } else {
                                        "Show context"
                                    })
                                    .build(window, cx)
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.ask.hide_context = !this.vm.ask.hide_context;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("thread-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.thread_scroll)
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
                                    .pb(px(16.0))
                                    .pt(px(4.0))
                                    .child(self.render_follow_up_composer(t, cx)),
                            ),
                    )
                    .when(show_context, |el| {
                        el.child(self.render_thread_context(t, thread, cx))
                    }),
            )
    }

    /// Keeps the open chat on its newest message: a new question or another chat always
    /// scrolls down; other changes (plans, results, summaries) follow only while the reader
    /// is already near the bottom, so scrolling back to read is never interrupted.
    pub(super) fn follow_thread(&mut self) {
        let Some(th) = self.vm.ask.active_thread() else {
            self.thread_scroll_seen = (None, 0, 0);
            return;
        };
        let seen = (Some(th.id), th.turns.len(), thread_fingerprint(th));
        if seen == self.thread_scroll_seen {
            return;
        }
        let (prev_id, prev_turns, _) = self.thread_scroll_seen;
        let switched = prev_id != Some(th.id);
        let asked = th.turns.len() > prev_turns;
        let offset = self.thread_scroll.offset().y;
        let max = self.thread_scroll.max_offset().y;
        let near_bottom = max + offset <= px(FOLLOW_SLACK_PT);
        if switched || asked || near_bottom {
            self.thread_scroll.scroll_to_bottom();
        }
        self.thread_scroll_seen = seen;
    }

    /// The chat's Context panel: the connection, the agent, the tables and queries the chat
    /// has touched, and a button that expands them into the SQL editor.
    fn render_thread_context(
        &self,
        t: &AstryxTokens,
        thread: &AgentThread,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let thread_id = thread.id;
        let profile = thread
            .profile_id
            .and_then(|id| self.vm.profiles.iter().find(|p| p.id == id));
        let ctx = ThreadContext::of(thread);

        let section = |title: &'static str, count: Option<usize>| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .pt(px(4.0))
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_muted)
                        .child(title),
                )
                .when_some(count, |el, n| {
                    el.child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_muted)
                            .child(n.to_string()),
                    )
                })
        };
        let muted = |text: String| {
            div()
                .text_size(px(type_scale::SMALL))
                .line_height(px(18.0))
                .text_color(t.text_muted)
                .child(text)
        };

        // Connection
        let connection: AnyElement = match profile {
            Some(p) => {
                let connected = self.vm.active_profile_ids.contains(&p.id);
                let target = match &p.sqlite_path {
                    Some(path) => tilde_home(&path.to_string_lossy()),
                    None => format!("{}:{}/{}", p.host, p.port, p.database),
                };
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .child(engine_badge(t, p.engine, 28.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(type_scale::BODY))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_primary)
                                            .child(p.name.clone()),
                                    )
                                    .child(env_badge(t, p.environment)),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child(target),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child(lucide(
                                        if connected {
                                            IconName::Plug
                                        } else {
                                            IconName::Unplug
                                        },
                                        12.0,
                                        if connected { t.success } else { t.text_muted },
                                    ))
                                    .child(if connected {
                                        "Connected"
                                    } else {
                                        "Not connected"
                                    })
                                    .when(p.readonly || p.environment.is_production(), |el| {
                                        el.child(lucide(IconName::Lock, 12.0, t.text_muted))
                                            .child("Read-only")
                                    }),
                            ),
                    )
                    .into_any_element()
            }
            None => {
                muted("No connection: the agent sees no schema.".to_string()).into_any_element()
            }
        };

        // Agent
        let agent = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(lucide(IconName::Bot, 16.0, t.text_secondary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_primary)
                            .child(thread.agent.label()),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(
                                thread
                                    .model
                                    .clone()
                                    .unwrap_or_else(|| "Default model".to_string()),
                            ),
                    ),
            )
            .child(
                div()
                    .px(px(7.0))
                    .h(px(20.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .bg(t.surface_raised)
                    .text_size(px(type_scale::CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_secondary)
                    .child(format!("{} mode", thread.mode.label())),
            );

        // Tables
        let mut tables = div().flex().flex_wrap().gap(px(6.0));
        for name in &ctx.tables {
            tables = tables.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .child(lucide(IconName::Table2, 12.0, t.text_secondary))
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_primary)
                            .child(name.clone()),
                    ),
            );
        }
        let schema_note = ctx.schema_tables.map(|n| {
            format!(
                "The agent planned from {} {} of schema.",
                group_thousands(n as u64),
                if n == 1 { "table" } else { "tables" }
            )
        });

        // Queries
        let mut queries = div().flex().flex_col().gap(px(6.0));
        for (i, q) in ctx.queries.iter().enumerate() {
            let sql = q.sql.clone();
            let profile_id = thread.profile_id;
            let (icon, fg) = match q.state {
                QueryState::Done => (IconName::CircleCheck, t.success),
                QueryState::Failed => (IconName::CircleX, t.danger),
                QueryState::Running => (IconName::LoaderCircle, t.info),
                QueryState::Skipped => (IconName::CircleMinus, t.text_muted),
                QueryState::Waiting => (IconName::CircleDashed, t.text_secondary),
            };
            queries = queries.child(
                div()
                    .id(SharedString::from(format!("ctx-query-{thread_id}-{i}")))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(lucide(icon, 13.0, fg))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::SMALL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(q.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_muted)
                                    .child(q.state.label()),
                            ),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(first_line(&q.sql)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_sql_in_editor(profile_id, sql.clone(), window, cx);
                    })),
            );
        }

        div()
            .w(px(layout::CONTEXT_PANEL_PT))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .id("thread-context-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .px(px(16.0))
                    .py(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(lucide(IconName::Layers, 15.0, t.text_secondary))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child("Context"),
                            )
                            .child(
                                icon_button_sized(t, 28.0, false)
                                    .id("ctx-expand")
                                    .child(lucide(IconName::Maximize2, 14.0, t.text_secondary))
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            "Expand in SQL editor",
                                        )
                                        .build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_thread_in_editor(thread_id, window, cx);
                                    })),
                            ),
                    )
                    .child(section("Connection", None))
                    .child(connection)
                    .child(section("Agent", None))
                    .child(agent)
                    .child(section("Tables", Some(ctx.tables.len())))
                    .when(ctx.tables.is_empty(), |el| {
                        el.child(muted("No tables mentioned yet.".to_string()))
                    })
                    .when(!ctx.tables.is_empty(), |el| el.child(tables))
                    .when_some(schema_note, |el, n| el.child(muted(n)))
                    .child(section("Queries", Some(ctx.queries.len())))
                    .when(ctx.queries.is_empty(), |el| {
                        el.child(muted(
                            "Queries the agent proposes appear here. Click one to open it."
                                .to_string(),
                        ))
                    })
                    .when(!ctx.queries.is_empty(), |el| el.child(queries)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(16.0))
                    .pb(px(16.0))
                    .pt(px(8.0))
                    .child(
                        div()
                            .id("ctx-open-editor")
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(8.0))
                            .h(px(34.0))
                            .rounded(px(radii::ELEMENT))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child(lucide(IconName::SquareTerminal, 15.0, t.text_primary))
                            .child(if ctx.queries.is_empty() {
                                "Open SQL editor"
                            } else {
                                "Expand queries in SQL editor"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_thread_in_editor(thread_id, window, cx);
                            })),
                    ),
            )
    }

    /// Opens the chat's queries in a new SQL editor tab on its connection (an empty tab when
    /// it has none yet). Nothing runs until the user runs it there.
    pub(super) fn open_thread_in_editor(
        &mut self,
        thread_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.vm.ask.threads.iter().find(|t| t.id == thread_id) else {
            return;
        };
        let profile_id = thread.profile_id;
        let sql = ThreadContext::of(thread).editor_script();
        self.open_sql_in_editor(profile_id, sql, window, cx);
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
                .max_w(gpui_kit::relative(0.82))
                .px(px(16.0))
                .py(px(10.0))
                .rounded_tl(px(20.0))
                .rounded_tr(px(20.0))
                .rounded_bl(px(20.0))
                .rounded_br(px(6.0))
                .bg(t.surface_raised)
                .text_size(px(14.5))
                .line_height(px(22.0))
                .text_color(t.text_primary)
                .child(turn.question.clone()),
        );

        let mut body = div().flex_1().min_w_0().flex().flex_col().gap(px(12.0));
        let body_text = |text: String| {
            div()
                .text_size(px(14.5))
                .line_height(px(22.0))
                .text_color(t.text_primary)
                .child(text)
        };

        match &turn.status {
            TurnStatus::Planning => {
                let label = match turn.planning_tables {
                    None => "Reading the schema…".to_string(),
                    Some(0) => "Planning without any schema details…".to_string(),
                    Some(1) => "Planning from the schema of 1 table…".to_string(),
                    Some(n) => format!("Planning from the schema of {n} tables…"),
                };
                let skeleton = |id: &'static str, w: f32| {
                    div()
                        .id(id)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .px(px(16.0))
                        .py(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .border_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .h(px(12.0))
                                .w(gpui_kit::relative(w))
                                .rounded(px(6.0))
                                .bg(t.surface_raised),
                        )
                        .child(
                            div()
                                .h(px(10.0))
                                .w(gpui_kit::relative(0.8))
                                .rounded(px(5.0))
                                .bg(t.surface_hover),
                        )
                        .child(
                            div()
                                .h(px(54.0))
                                .w_full()
                                .rounded(px(radii::ELEMENT))
                                .bg(t.sunken),
                        )
                };
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_h(px(28.0))
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_secondary)
                            .child(spinner(
                                SharedString::from(format!("plan-spin-{turn_id}")),
                                16.0,
                                t.info,
                            ))
                            .child(div().flex_1().min_w_0().child(label))
                            .child(
                                div()
                                    .id(SharedString::from(format!("stop-{turn_id}")))
                                    .flex_shrink_0()
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .flex()
                                    .items_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_hover))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child("Stop")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.stop_planning(thread_id, turn_id, cx);
                                    })),
                            ),
                    )
                    .child(skeleton("plan-skeleton-1", 0.45))
                    .child(skeleton("plan-skeleton-2", 0.6));
            }
            TurnStatus::Stopped => {
                body = body
                    .child(body_text(format!(
                        "You stopped {} before it made a plan. Nothing ran on the database.",
                        thread.agent.label()
                    )))
                    .child(
                        div().flex().child(
                            action_button(t, ActionKind::Secondary, "Try again")
                                .id(SharedString::from(format!("retry-{turn_id}")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.retry_turn(thread_id, turn_id, cx);
                                })),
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
                let mut actions = div().flex().flex_wrap().gap(px(8.0)).child(
                    action_button(t, ActionKind::Primary, "Try again")
                        .id(SharedString::from(format!("retry-{turn_id}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.retry_turn(thread_id, turn_id, cx);
                        })),
                );
                if let Some(kind) = other {
                    actions = actions.child(
                        action_button(
                            t,
                            ActionKind::OnTint,
                            format!("Use {} instead", kind.label()),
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
                        .px(px(16.0))
                        .py(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.danger_bg)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.danger)
                                .child(lucide(IconName::CircleX, 16.0, t.danger))
                                .child(format!(
                                    "{} stopped before it made a plan",
                                    thread.agent.label()
                                )),
                        )
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(10.0))
                                .rounded(px(radii::ELEMENT))
                                .bg(t.surface)
                                .font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::SMALL))
                                .line_height(px(18.0))
                                .text_color(t.text_secondary)
                                .child(message.clone()),
                        )
                        .children(remediation.clone().map(|r| {
                            div()
                                .text_size(px(type_scale::LABEL))
                                .line_height(px(19.0))
                                .text_color(t.text_primary)
                                .child(what_to_do(&format!(
                                    "{r} Database Studio never stores agent keys."
                                )))
                        }))
                        .child(actions),
                );
            }
            TurnStatus::Ready | TurnStatus::Summarising => {
                if let Some(plan) = &turn.plan {
                    if !plan.summary.trim().is_empty() {
                        body = body.child(body_text(plan.summary.clone()));
                    }
                    for (idx, step) in plan.steps.iter().enumerate() {
                        if let Some(run) = turn.steps.get(idx) {
                            body = body
                                .child(self.render_step(t, thread, turn_id, idx, step, run, cx));
                        }
                    }
                    if let Some(answer) = plan.answer.as_ref().filter(|a| !a.trim().is_empty()) {
                        body = body.child(body_text(answer.clone()));
                    }
                    if matches!(turn.status, TurnStatus::Summarising) {
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(type_scale::BODY))
                                .text_color(t.text_secondary)
                                .child(spinner(
                                    SharedString::from(format!("sum-spin-{turn_id}")),
                                    14.0,
                                    t.info,
                                ))
                                .child("Summarising the shared result rows…"),
                        );
                    }
                    if let Some(summary) = &turn.summary {
                        body = body.child(body_text(summary.clone()));
                    }
                    let follow_ups: Vec<String> = turn
                        .summary_follow_ups
                        .iter()
                        .chain(plan.follow_ups.iter())
                        .take(4)
                        .cloned()
                        .collect();
                    if !follow_ups.is_empty() {
                        let mut row = div().flex().flex_wrap().gap(px(8.0));
                        for (i, f) in follow_ups.into_iter().enumerate() {
                            let q = f.clone();
                            row = row.child(
                                div()
                                    .id(SharedString::from(format!("fu-{turn_id}-{i}")))
                                    .h(px(32.0))
                                    .px(px(14.0))
                                    .flex()
                                    .items_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_hover))
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(f)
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

        div().flex().flex_col().gap(px(16.0)).child(question).child(
            div()
                .flex()
                .items_start()
                .gap(px(12.0))
                .child(div().mt(px(1.0)).child(monogram_tinted(
                    thread.agent.monogram(),
                    28.0,
                    10.5,
                    t.accent,
                    t.on_accent,
                )))
                .child(body),
        )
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
        let profile = profile_id.and_then(|id| self.vm.profiles.iter().find(|p| p.id == id));
        let sql = step.sql.clone();
        let is_write = step.access == StepAccess::Write;
        let blocked = matches!(run.policy, StepPolicy::Blocked { .. });
        let done = matches!(run.status, StepStatus::Done(_));
        let read_only_session =
            profile.is_some_and(|p| p.readonly || p.environment.is_production());

        let (kind_label, kind_bg, kind_fg) = if is_write {
            ("Write", t.warning_bg, t.warning)
        } else {
            ("Read", t.surface_raised, t.text_secondary)
        };
        let (status_icon, status_label, st_bg, st_fg): (Option<IconName>, &str, _, _) = match &run
            .status
        {
            StepStatus::Proposed => match &run.policy {
                StepPolicy::Blocked { .. } => {
                    (Some(IconName::ShieldAlert), "Blocked", t.prod_bg, t.prod_fg)
                }
                _ if is_write => (
                    Some(IconName::TriangleAlert),
                    "Needs review",
                    t.warning_bg,
                    t.warning,
                ),
                StepPolicy::AutoRun => (Some(IconName::Clock), "Queued", t.info_bg, t.info),
                StepPolicy::NeedsApproval => (
                    Some(IconName::CircleDashed),
                    "Waiting for you",
                    t.surface_raised,
                    t.text_secondary,
                ),
            },
            // The spinner is the icon while a step runs.
            StepStatus::Running => (None, "Running", t.info_bg, t.info),
            StepStatus::Done(_) => (Some(IconName::CircleCheck), "Done", t.success_bg, t.success),
            StepStatus::Failed(_) => (Some(IconName::CircleX), "Failed", t.danger_bg, t.danger),
            StepStatus::Skipped => (
                Some(IconName::CircleMinus),
                "Skipped",
                t.surface_raised,
                t.text_secondary,
            ),
        };
        let running = matches!(run.status, StepStatus::Running);
        let pill = |label: SharedString, bg: gpui_kit::Hsla, fg: gpui_kit::Hsla| {
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(20.0))
                .px(px(8.0))
                .rounded_full()
                .bg(bg)
                .text_size(px(type_scale::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(label)
        };

        let header = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_muted)
                    .child(format!("{}", idx + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::BODY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(step.title.clone()),
            )
            .child(pill(kind_label.into(), kind_bg, kind_fg))
            .child(
                pill(status_label.into(), st_bg, st_fg)
                    .when_some(status_icon, |el, icon| {
                        el.child(lucide(icon, 11.0, st_fg)).flex_row_reverse()
                    })
                    .when(running, |el| {
                        el.child(spinner(
                            SharedString::from(format!("step-spin-{turn_id}-{idx}")),
                            10.0,
                            st_fg,
                        ))
                        .flex_row_reverse()
                    }),
            );

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(16.0))
            .py(px(14.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(if blocked {
                t.border_strong
            } else if is_write && !done {
                t.warning_border
            } else {
                t.border
            })
            .child(header);

        if let Some(r) = step.rationale.as_ref().filter(|r| !r.trim().is_empty()) {
            card = card.child(
                div()
                    .text_size(px(type_scale::LABEL))
                    .line_height(px(19.0))
                    .text_color(t.text_secondary)
                    .child(r.clone()),
            );
        }

        // SQL stays visible until a result replaces it; "Show SQL" brings it back.
        if !done || run.show_sql {
            card = card.child(sql_block(t, &step.sql));
        }
        if let StepPolicy::Blocked { reason } = &run.policy {
            let text = match profile {
                Some(p) if p.environment.is_production() => format!(
                    "{} is a production profile, so writes are blocked here. Copy the SQL into your change process, or run it against a staging copy.",
                    p.name
                ),
                _ => reason.clone(),
            };
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.prod_bg)
                    .text_size(px(type_scale::LABEL))
                    .line_height(px(19.0))
                    .text_color(t.prod_fg)
                    .child(
                        div()
                            .mt(px(2.0))
                            .child(lucide(IconName::Lock, 15.0, t.prod_fg)),
                    )
                    .child(div().flex_1().min_w_0().child(text)),
            );
        }
        match &run.status {
            StepStatus::Done(res) => {
                let auto = matches!(run.policy, StepPolicy::AutoRun);
                card = card.child(result_preview(
                    t,
                    res,
                    auto,
                    run.show_sql,
                    SharedString::from(format!("{turn_id}-{idx}")),
                    cx.listener({
                        let sql = sql.clone();
                        move |this, _, window, cx| {
                            this.open_sql_in_editor(profile_id, sql.clone(), window, cx);
                        }
                    }),
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_step_sql(thread_id, turn_id, idx, cx);
                    }),
                ));
            }
            StepStatus::Failed(msg) => {
                card = card.child(
                    div()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.danger_bg)
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(18.0))
                        .text_color(t.danger)
                        .child(msg.clone()),
                );
            }
            _ => {}
        }

        if done {
            return card;
        }

        // Actions
        let mut actions = div().flex().flex_wrap().items_center().gap(px(8.0));
        let can_run =
            matches!(run.status, StepStatus::Proposed | StepStatus::Failed(_)) && !blocked;
        if can_run && is_write {
            actions = actions.child(
                action_button(t, ActionKind::Primary, "Review change…")
                    .id(SharedString::from(format!("review-{turn_id}-{idx}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_review(thread_id, turn_id, idx, window, cx);
                    })),
            );
        } else if can_run {
            let again = matches!(run.status, StepStatus::Failed(_));
            actions = actions.child(
                action_button(
                    t,
                    ActionKind::Primary,
                    if again { "Run again" } else { "Run step" },
                )
                .when(!again, |el| {
                    el.child(lucide(IconName::Play, 13.0, t.on_accent))
                        .flex_row_reverse()
                })
                .id(SharedString::from(format!("run-{turn_id}-{idx}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_step(thread_id, turn_id, idx, true, cx);
                })),
            );
        }
        if running {
            actions = actions.child(
                action_button(t, ActionKind::Secondary, "Cancel")
                    .id(SharedString::from(format!("cancel-{turn_id}-{idx}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cancel_running_write(profile_id, cx);
                    })),
            );
        }
        if blocked {
            let copy = sql.clone();
            actions = actions.child(
                action_button(t, ActionKind::Secondary, "Copy SQL")
                    .id(SharedString::from(format!("copy-{turn_id}-{idx}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy.clone()));
                        this.vm.banner_info = Some("SQL copied.".to_string());
                        cx.notify();
                    })),
            );
        }
        if matches!(run.status, StepStatus::Proposed) && !blocked {
            actions = actions.child(
                action_button(t, ActionKind::Ghost, "Skip")
                    .id(SharedString::from(format!("skip-{turn_id}-{idx}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.skip_step(thread_id, turn_id, idx, cx);
                    })),
            );
        }
        actions = actions.child(
            action_button(t, ActionKind::Ghost, "Open in editor")
                .id(SharedString::from(format!("edit-{turn_id}-{idx}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_sql_in_editor(profile_id, sql.clone(), window, cx);
                })),
        );
        let note = if blocked || running || !matches!(run.status, StepStatus::Proposed) {
            String::new()
        } else if is_write {
            "Runs in one transaction".to_string()
        } else if read_only_session {
            "Read-only session".to_string()
        } else {
            let tables = referenced_tables(&step.sql);
            if tables.is_empty() {
                "Read".to_string()
            } else {
                format!("Read · {}", tables.join(", "))
            }
        };
        actions = actions.child(div().flex_1()).child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_muted)
                .child(note),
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
        let estimate = review.map(|r| &r.estimate);
        let estimated_rows = match estimate {
            Some(RowEstimate::Rows(n)) => Some(*n),
            _ => None,
        };

        // Facts: kind, estimate, and mode or policy.
        let estimate_value = match estimate {
            Some(RowEstimate::Rows(n)) => format!("≈ {} in {target_table}", group_thousands(*n)),
            Some(RowEstimate::Pending) => "Estimating…".to_string(),
            Some(RowEstimate::NotEstimated(_)) | None => "Not estimated".to_string(),
        };
        let estimate_note = match estimate {
            Some(RowEstimate::NotEstimated(why)) => Some(format!("Not estimated: {why}.")),
            _ => None,
        };
        let (third_key, third_value) = if blocked {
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
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(radii::CONTAINER))
                .border_1()
                .border_color(t.border)
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_muted)
                        .child(k),
                )
                .child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(v),
                )
        };
        let facts_row = div()
            .grid()
            .grid_cols(3)
            .gap(px(8.0))
            .child(fact("Kind", facts.kind_label()))
            .child(fact("Estimated rows", estimate_value))
            .child(fact(third_key, third_value));

        let in_transaction = profile.is_none_or(|p| runs_in_transaction(p.engine, &facts.verb));

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .when_some(profile, |el, p| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.sunken)
                        .child(engine_badge(t, p.engine, 24.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(p.name.clone()),
                        )
                        .child(env_badge(t, p.environment))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_right()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(12.5))
                                .text_color(t.text_muted)
                                .child(connection_detail(p)),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_muted)
                            .child("The exact SQL that will run"),
                    )
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(12.0))
                            .rounded(px(radii::CONTAINER))
                            .bg(t.sunken)
                            .border_1()
                            .border_color(t.border)
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .line_height(px(19.0))
                            .text_color(t.text_primary)
                            .child(ds_design_system::sql_text(t, step.sql.trim())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(facts_row)
                    .children(estimate_note.map(|n| {
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_muted)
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
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.danger)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(lucide(IconName::CircleX, 16.0, t.danger))
                            .child(outcome.title().to_string()),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .bg(t.surface)
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child(outcome.error().to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .line_height(px(19.0))
                            .text_color(t.text_primary)
                            .child(what_to_do(&outcome.consequence(&target_table))),
                    ),
            );
        } else if destructive {
            let word = confirm_word.clone().unwrap_or_default();
            let headline = match (facts.verb.as_str(), estimated_rows) {
                ("DELETE", Some(n)) => format!(
                    "This deletes ≈ {} row{} from {target_table}.",
                    group_thousands(n),
                    if n == 1 { "" } else { "s" }
                ),
                _ => facts.destructive.clone().unwrap_or_default(),
            };
            let prompt = format!("There is no undo once it commits. Type {word} to confirm.");
            let word_start = prompt.find(&word).unwrap_or(0);
            let mut danger = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(radii::CONTAINER))
                .bg(t.danger_bg)
                .child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.danger)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(lucide(IconName::CircleX, 16.0, t.danger))
                        .child(headline),
                )
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .line_height(px(19.0))
                        .text_color(t.text_primary)
                        .child(
                            gpui_kit::StyledText::new(prompt.clone())
                                .with_highlights([(
                                    word_start..word_start + word.len(),
                                    gpui_kit::HighlightStyle {
                                        font_weight: Some(FontWeight::SEMIBOLD),
                                        ..Default::default()
                                    },
                                )])
                                .with_font_family_overrides([(
                                    word_start..word_start + word.len(),
                                    SharedString::from(type_scale::MONO_FAMILY),
                                )]),
                        ),
                );
            if let Some(input) = review.and_then(|r| r.confirm_input.as_ref()) {
                danger = danger.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .p(px(1.0))
                                .rounded(px(12.0))
                                .border_2()
                                .border_color(if confirmed { t.success } else { t.focus_ring })
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .h(px(34.0))
                                        .flex()
                                        .items_center()
                                        .rounded(px(radii::ELEMENT))
                                        .bg(t.surface)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_size(px(type_scale::LABEL))
                                        .child(Input::new(input).appearance(false)),
                                ),
                        )
                        .when(confirmed, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(type_scale::SMALL))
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
            let (lead, rest) = match profile {
                Some(p) if p.environment.is_production() => (
                    "Blocked on production.".to_string(),
                    format!(
                        "{} opens read-only, so this write cannot run from Database Studio. Copy the SQL into your change process instead.",
                        p.name
                    ),
                ),
                _ => ("Blocked.".to_string(), reason.clone()),
            };
            let text = format!("{lead} {rest}");
            content = content.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.prod_bg)
                    .child(
                        div()
                            .mt(px(2.0))
                            .child(lucide(IconName::Lock, 16.0, t.prod_fg)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(type_scale::LABEL))
                            .line_height(px(19.0))
                            .text_color(t.prod_fg)
                            .child(gpui_kit::StyledText::new(text).with_highlights([(
                                0..lead.len(),
                                gpui_kit::HighlightStyle {
                                    font_weight: Some(FontWeight::SEMIBOLD),
                                    ..Default::default()
                                },
                            )])),
                    ),
            );
        }
        content = content.child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .text_size(px(12.5))
                .line_height(px(18.0))
                .text_color(t.text_secondary)
                .child(div().mt(px(2.0)).child(lucide(IconName::ShieldCheck, 14.0, t.text_secondary)))
                .child(div().flex_1().min_w_0().child(if blocked {
                    "Nothing runs from here. Writes are never retried automatically."
                } else if in_transaction {
                    "Runs in one transaction. If anything fails it rolls back, and writes are never retried automatically."
                } else {
                    "MySQL and MariaDB commit schema changes immediately, so this runs without a transaction. Writes are never retried automatically."
                })),
        );

        let sql_for_copy = step.sql.clone();
        let mut footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button(t, ActionKind::Ghost, "Copy SQL", false)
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
                dialog_button(t, ActionKind::Ghost, "Open in editor", false)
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
            dialog_button(t, ActionKind::Secondary, "Cancel", false)
                .id("review-cancel")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.cancel_running_write(profile_id, cx);
                }))
        } else {
            dialog_button(t, ActionKind::Secondary, "Back to chat", false)
                .id("review-cancel")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.modal = None;
                    cx.notify();
                }))
        });

        let run_button = if running {
            dialog_button(t, ActionKind::Primary, "Running…", false)
                .id("review-run")
                .child(spinner("review-run-spin", 13.0, t.on_accent))
                .flex_row_reverse()
        } else if outcome.is_some() {
            dialog_button(t, ActionKind::Primary, "Review again", false)
                .id("review-run")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.review_again(window, cx);
                }))
        } else {
            let disabled = blocked || (destructive && !confirmed);
            let label = match (facts.verb.as_str(), destructive, estimated_rows) {
                ("DELETE", true, Some(n)) => format!(
                    "Delete ≈ {} row{}",
                    group_thousands(n),
                    if n == 1 { "" } else { "s" }
                ),
                _ => facts.action_label(),
            };
            dialog_button(
                t,
                if destructive {
                    ActionKind::Danger
                } else {
                    ActionKind::Primary
                },
                label,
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

        let (title, icon_bg, icon_fg) = if blocked {
            ("Review change", t.prod_bg, t.prod_fg)
        } else if destructive {
            ("Review destructive change", t.danger_bg, t.danger)
        } else {
            ("Review change", t.warning_bg, t.warning)
        };
        dialog_frame_with(
            t,
            DialogHead {
                title: title.to_string(),
                subtitle: Some(format!(
                    "Step {} of “{}”, planned by {}",
                    idx + 1,
                    thread.title,
                    thread.agent.label()
                )),
                icon: Some((IconName::TriangleAlert, icon_bg, icon_fg)),
            },
            640.0,
            content,
            footer,
            cx,
        )
        .into_any_element()
    }
}

/// Whether a write step in `thread` waits for the user's review (the sidebar's "Review" pill).
pub(super) fn waits_on_write(thread: &AgentThread) -> bool {
    thread.turns.iter().any(|turn| {
        let Some(plan) = turn.plan.as_ref() else {
            return false;
        };
        turn.steps.iter().zip(&plan.steps).any(|(run, step)| {
            step.access == StepAccess::Write
                && matches!(run.status, StepStatus::Proposed)
                && matches!(run.policy, StepPolicy::NeedsApproval)
        })
    })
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

/// Header of a dialog: title, optional subtitle, and an optional tinted icon tile.
pub(super) struct DialogHead {
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<(IconName, gpui_kit::Hsla, gpui_kit::Hsla)>,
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
    dialog_frame_with(
        t,
        DialogHead {
            title: title.into(),
            subtitle: None,
            icon: None,
        },
        width,
        content,
        footer,
        cx,
    )
}

/// [`dialog_frame`] with a subtitle and an icon tile in the header.
pub(super) fn dialog_frame_with(
    t: &AstryxTokens,
    head: DialogHead,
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
                .overflow_hidden()
                .rounded(px(radii::PAGE))
                .bg(t.popover)
                .shadow(t.shadow_high())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_start()
                        .gap(px(12.0))
                        .pt(px(22.0))
                        .pr(px(22.0))
                        .pb(px(14.0))
                        .pl(px(26.0))
                        .when_some(head.icon, |el, (icon, bg, fg)| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .size(px(36.0))
                                    .rounded(px(radii::CONTAINER))
                                    .bg(bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(lucide(icon, 18.0, fg)),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::HEADING_2))
                                        .line_height(px(24.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(head.title),
                                )
                                .children(head.subtitle.map(|sub| {
                                    div()
                                        .text_size(px(type_scale::LABEL))
                                        .text_color(t.text_secondary)
                                        .child(sub)
                                })),
                        )
                        .child(
                            icon_button_sized(t, 32.0, false)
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
                        .px(px(26.0))
                        .pb(px(18.0))
                        .child(content),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .pt(px(14.0))
                        .pr(px(22.0))
                        .pb(px(20.0))
                        .pl(px(26.0))
                        .child(footer),
                ),
        )
}

/// Button styles used in threads and dialogs (32 pt in cards, 36 pt in dialog footers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionKind {
    Primary,
    Secondary,
    Ghost,
    /// Surface-filled button on a tinted card (for example the agent error card).
    OnTint,
    Danger,
}

fn button_base(
    t: &AstryxTokens,
    kind: ActionKind,
    label: impl Into<String>,
    disabled: bool,
    height: f32,
    pad: f32,
) -> gpui_kit::Div {
    let (bg, fg, hover) = match kind {
        ActionKind::Primary => (t.accent, t.on_accent, t.accent_hover),
        ActionKind::Secondary => (t.surface_raised, t.text_primary, t.surface_hover),
        ActionKind::Ghost => (
            gpui_kit::transparent_black(),
            t.text_secondary,
            t.surface_hover,
        ),
        ActionKind::OnTint => (t.surface, t.text_primary, t.surface),
        ActionKind::Danger => (t.danger_solid, t.on_danger, t.danger_solid),
    };
    let base = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(height))
        .px(px(if kind == ActionKind::Ghost { 10.0 } else { pad }))
        .rounded_full()
        .text_size(px(type_scale::BODY))
        .font_weight(FontWeight::MEDIUM)
        .child(label.into());
    if disabled {
        base.bg(t.surface_raised).text_color(t.text_disabled)
    } else {
        base.bg(bg)
            .text_color(fg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
    }
}

/// 32 pt action button inside thread cards.
pub(super) fn action_button(
    t: &AstryxTokens,
    kind: ActionKind,
    label: impl Into<String>,
) -> gpui_kit::Div {
    button_base(t, kind, label, false, 32.0, 14.0)
}

/// 36 pt button for dialog footers.
pub(super) fn dialog_button(
    t: &AstryxTokens,
    kind: ActionKind,
    label: impl Into<String>,
    disabled: bool,
) -> gpui_kit::Div {
    button_base(t, kind, label, disabled, 36.0, 16.0)
}

/// Environment pill with an optional suffix (`△ STAGING orders-db`).
pub(super) fn env_pill(
    t: &AstryxTokens,
    env: Environment,
    suffix: Option<String>,
    height: f32,
) -> gpui_kit::Div {
    let (bg, fg) = match env {
        Environment::Production => (t.prod_bg, t.prod_fg),
        Environment::Staging => (t.warning_bg, t.warning),
        Environment::Dev => (t.success_bg, t.success),
        Environment::Local => (t.surface_raised, t.text_secondary),
    };
    let label = match suffix {
        Some(s) => format!("{} {s}", env.label()),
        None => env.label().to_string(),
    };
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(lucide(env_icon(env), 11.0, fg))
        .h(px(height))
        .px(px(8.0))
        .rounded_full()
        .bg(bg)
        .text_size(px(type_scale::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(label)
}

/// "What to do: …" with the lead in semibold and `code` spans in mono.
fn what_to_do(text: &str) -> gpui_kit::StyledText {
    let lead = "What to do: ";
    let full = format!("{lead}{text}");
    let (plain, mut runs) = code_runs(&full);
    runs.insert(
        0,
        (
            0..lead.len(),
            gpui_kit::HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        ),
    );
    styled_with_mono(plain, runs)
}

/// Text whose `backtick` spans render in mono (and `code_colour`).
pub(super) fn inline_code(text: &str, code_colour: gpui_kit::Hsla) -> gpui_kit::StyledText {
    let (plain, mut runs) = code_runs(text);
    for (_, style) in &mut runs {
        style.color = Some(code_colour);
    }
    styled_with_mono(plain, runs)
}

/// Removes backticks and returns highlight ranges for the code spans between them.
fn code_runs(
    text: &str,
) -> (
    String,
    Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)>,
) {
    let mut plain = String::with_capacity(text.len());
    let mut runs = Vec::new();
    let mut open: Option<usize> = None;
    for ch in text.chars() {
        if ch == '`' {
            match open.take() {
                Some(start) => runs.push((start..plain.len(), gpui_kit::HighlightStyle::default())),
                None => open = Some(plain.len()),
            }
        } else {
            plain.push(ch);
        }
    }
    (plain, runs)
}

/// Applies `runs` and sets the mono family on every run except a leading bold lead-in.
fn styled_with_mono(
    plain: String,
    runs: Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)>,
) -> gpui_kit::StyledText {
    let mono: Vec<(std::ops::Range<usize>, SharedString)> = runs
        .iter()
        .filter(|(_, style)| style.font_weight.is_none())
        .map(|(r, _)| (r.clone(), SharedString::from(type_scale::MONO_FAMILY)))
        .collect();
    gpui_kit::StyledText::new(plain)
        .with_highlights(runs)
        .with_font_family_overrides(mono)
}

/// `/Users/name/.opencode/bin/opencode` → `~/.opencode/bin/opencode`.
fn tilde_home(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => {
            format!("~{}", &path[home.len()..])
        }
        _ => path.to_string(),
    }
}

/// "PostgreSQL · via SSH tunnel · read-write" for the review dialog.
fn connection_detail(p: &ConnectionProfile) -> String {
    let mut parts = vec![p.engine.display_name().to_string()];
    let hop = p
        .transport
        .hops
        .iter()
        .rev()
        .find(|h| !matches!(h, ds_domain::TransportHop::Direct));
    if let Some(h) = hop {
        parts.push(match h {
            ds_domain::TransportHop::Ssh { .. } => "via SSH tunnel".to_string(),
            ds_domain::TransportHop::GcpCloudSqlProxy { .. } => "Cloud SQL Auth Proxy".to_string(),
            other => format!("via {}", other.label()),
        });
    }
    parts.push(
        if p.readonly {
            "read-only"
        } else {
            "read-write"
        }
        .to_string(),
    );
    parts.join(" · ")
}

/// Whether a write step runs inside one transaction on this engine. MySQL and MariaDB commit
/// DDL implicitly, so only their data-change statements are transactional.
fn runs_in_transaction(engine: EngineKind, verb: &str) -> bool {
    let data_change = matches!(verb, "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "REPLACE");
    !matches!(engine, EngineKind::Mysql | EngineKind::MariaDb) || data_change
}

/// Tables named after `FROM` or `JOIN` in a read, in order and without duplicates.
pub(super) fn referenced_tables(sql: &str) -> Vec<String> {
    use ds_design_system::SqlTokenKind as K;
    let toks: Vec<(String, K)> = ds_design_system::sql_tokens(sql)
        .into_iter()
        .filter(|(_, k)| *k != K::Whitespace && *k != K::Comment)
        .map(|(r, k)| (sql[r].to_string(), k))
        .collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let (word, kind) = &toks[i];
        if *kind == K::Keyword
            && (word.eq_ignore_ascii_case("FROM") || word.eq_ignore_ascii_case("JOIN"))
        {
            // Skip a sub-select: `FROM (SELECT …)`.
            if let Some((name, K::Identifier)) = toks.get(i + 1) {
                let mut name = name.clone();
                // Schema-qualified: keep the table part only.
                if let (Some((dot, K::Punctuation)), Some((tbl, K::Identifier))) =
                    (toks.get(i + 2), toks.get(i + 3))
                    && dot == "."
                {
                    name = tbl.clone();
                    i += 2;
                }
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        i += 1;
    }
    out
}

/// What a chat has touched so far, for its Context panel and the SQL editor.
#[derive(Debug, Default, PartialEq)]
pub(super) struct ThreadContext {
    /// Tables named in the chat's queries, in first-mention order.
    pub tables: Vec<String>,
    /// Tables in the schema the agent last planned from, once known.
    pub schema_tables: Option<usize>,
    pub queries: Vec<ContextQuery>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ContextQuery {
    pub title: String,
    pub sql: String,
    pub state: QueryState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QueryState {
    Waiting,
    Running,
    Done,
    Failed,
    Skipped,
}

impl QueryState {
    fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Proposed",
            Self::Running => "Running",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Skipped => "Skipped",
        }
    }
}

impl ThreadContext {
    pub(super) fn of(thread: &AgentThread) -> Self {
        let mut ctx = Self::default();
        for turn in &thread.turns {
            if turn.planning_tables.is_some() {
                ctx.schema_tables = turn.planning_tables;
            }
            let Some(plan) = &turn.plan else { continue };
            for (i, step) in plan.steps.iter().enumerate() {
                for name in touched_tables(&step.sql) {
                    if !ctx.tables.contains(&name) {
                        ctx.tables.push(name);
                    }
                }
                let state = match turn.steps.get(i).map(|r| &r.status) {
                    Some(StepStatus::Running) => QueryState::Running,
                    Some(StepStatus::Done(_)) => QueryState::Done,
                    Some(StepStatus::Failed(_)) => QueryState::Failed,
                    Some(StepStatus::Skipped) => QueryState::Skipped,
                    Some(StepStatus::Proposed) | None => QueryState::Waiting,
                };
                ctx.queries.push(ContextQuery {
                    title: step.title.clone(),
                    sql: step.sql.clone(),
                    state,
                });
            }
        }
        ctx
    }

    /// Every query as one editor script, each under a comment naming its step.
    pub(super) fn editor_script(&self) -> String {
        self.queries
            .iter()
            .map(|q| {
                let title = q.title.replace(['\n', '\r'], " ");
                let sql = q.sql.trim().trim_end_matches(';');
                format!("-- {title}\n{sql};")
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// Tables a statement reads or writes: `FROM` / `JOIN` targets plus `INTO`, `UPDATE`, and
/// `TABLE` targets, in order and without duplicates.
pub(super) fn touched_tables(sql: &str) -> Vec<String> {
    use ds_design_system::SqlTokenKind as K;
    let mut out = referenced_tables(sql);
    let toks: Vec<(String, K)> = ds_design_system::sql_tokens(sql)
        .into_iter()
        .filter(|(_, k)| *k != K::Whitespace && *k != K::Comment)
        .map(|(r, k)| (sql[r].to_string(), k))
        .collect();
    for (i, (word, kind)) in toks.iter().enumerate() {
        let target = *kind == K::Keyword
            && ["INTO", "UPDATE", "TABLE"]
                .iter()
                .any(|k| word.eq_ignore_ascii_case(k));
        if !target {
            continue;
        }
        if let Some((name, K::Identifier)) = toks.get(i + 1) {
            let mut name = name.clone();
            if let (Some((dot, K::Punctuation)), Some((tbl, K::Identifier))) =
                (toks.get(i + 2), toks.get(i + 3))
                && dot == "."
            {
                name = tbl.clone();
            }
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// A cheap fingerprint of everything in a chat that changes its height.
fn thread_fingerprint(th: &AgentThread) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for turn in &th.turns {
        std::mem::discriminant(&turn.status).hash(&mut h);
        turn.plan.as_ref().map(|p| p.steps.len()).hash(&mut h);
        turn.summary.as_ref().map(String::len).hash(&mut h);
        turn.summary_follow_ups.len().hash(&mut h);
        turn.planning_tables.hash(&mut h);
        for step in &turn.steps {
            std::mem::discriminant(&step.status).hash(&mut h);
            step.show_sql.hash(&mut h);
        }
    }
    h.finish()
}

fn first_line(sql: &str) -> String {
    sql.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

fn suggestion_card(
    t: &AstryxTokens,
    id: impl Into<SharedString>,
    title: impl Into<String>,
    sub: impl Into<String>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.surface_hover;
    div()
        .id(id.into())
        .flex()
        .flex_col()
        .gap(px(2.0))
        .px(px(14.0))
        .py(px(12.0))
        .rounded(px(radii::CONTAINER))
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(
            div()
                .text_size(px(type_scale::BODY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_primary)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_muted)
                .child(sub.into()),
        )
}

/// Read-only SQL on the sunken ground, coloured with the Astryx syntax palette.
pub(super) fn sql_block(t: &AstryxTokens, sql: &str) -> impl IntoElement {
    div()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(radii::ELEMENT))
        .bg(t.sunken)
        .overflow_hidden()
        .whitespace_nowrap()
        .font_family(type_scale::MONO_FAMILY)
        .text_size(px(type_scale::CODE))
        .line_height(px(19.0))
        .text_color(t.text_primary)
        .child(ds_design_system::sql_text(t, sql.trim()))
}

/// Groups the integer part of a plain decimal (`48210.40` → `48,210.40`); anything that is
/// not a plain number is returned unchanged. Presentation only: the value is not rounded.
pub(super) fn group_number_text(text: &str) -> String {
    let (sign, rest) = match text.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", text),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let plain = !int.is_empty()
        && int.chars().all(|c| c.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()));
    if !plain || int.len() > 19 {
        return text.to_string();
    }
    let grouped = int
        .parse::<u64>()
        .map(group_thousands)
        .unwrap_or_else(|_| int.to_string());
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// Whether a column holds numbers (right-aligned, mono) from its database type name.
pub(super) fn is_numeric_type(type_name: &str) -> bool {
    let ty = type_name.trim().to_ascii_lowercase();
    let base = ty.split(['(', ' ']).next().unwrap_or("");
    matches!(
        base,
        "int"
            | "int2"
            | "int4"
            | "int8"
            | "integer"
            | "smallint"
            | "bigint"
            | "tinyint"
            | "mediumint"
            | "numeric"
            | "decimal"
            | "real"
            | "float"
            | "float4"
            | "float8"
            | "double"
            | "money"
            | "serial"
            | "bigserial"
    ) || ty.starts_with("double precision")
        || ty.starts_with("unsigned")
}

#[allow(clippy::too_many_arguments)]
fn result_preview(
    t: &AstryxTokens,
    res: &ds_engine::QueryExecutionResult,
    auto_ran: bool,
    sql_shown: bool,
    key: SharedString,
    on_open: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    on_toggle_sql: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let link = |id: String, label: &'static str| {
        div()
            .id(SharedString::from(id))
            .cursor_pointer()
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text_secondary)
            .hover(|s| s.text_color(t.text_primary))
            .child(label)
    };
    let footer = |meta: String| {
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(6.0))
            .text_size(px(type_scale::SMALL))
            .text_color(t.text_muted)
            .child(div().flex_1().min_w_0().child(meta))
            .child(link(format!("res-open-{key}"), "Open in editor").on_click(on_open))
            .child(
                link(
                    format!("res-sql-{key}"),
                    if sql_shown { "Hide SQL" } else { "Show SQL" },
                )
                .on_click(on_toggle_sql),
            )
    };
    let auto_note = if auto_ran {
        " · ran automatically in Act mode"
    } else {
        ""
    };
    let Some(set) = res.result_sets.first() else {
        let affected = res
            .metrics
            .affected_rows
            .map(|n| {
                format!(
                    "{} row{} affected",
                    group_thousands(n),
                    if n == 1 { "" } else { "s" }
                )
            })
            .unwrap_or_else(|| "Statement completed".to_string());
        return div()
            .rounded(px(radii::ELEMENT))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .child(footer(format!(
                "{affected} · {} ms{auto_note}",
                res.metrics.elapsed_ms
            )))
            .into_any_element();
    };
    let cols: Vec<(String, bool)> = set
        .columns
        .iter()
        .take(RESULT_PREVIEW_COLS)
        .map(|c| (c.name.clone(), is_numeric_type(&c.type_name)))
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
                .border_b_1()
                .border_color(t.border)
                .children(cols.iter().map(|(name, num)| {
                    div()
                        .flex_1()
                        .flex_basis(px(0.0))
                        .min_w_0()
                        .px(px(12.0))
                        .py(px(6.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .when(*num, |el| el.text_right())
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_secondary)
                        .child(name.clone())
                })),
        );
    for row in set.rows.iter().take(RESULT_PREVIEW_ROWS) {
        grid =
            grid.child(
                div()
                    .w_full()
                    .flex()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .children(row.cells.iter().take(RESULT_PREVIEW_COLS).enumerate().map(
                        |(i, v)| {
                            let num = cols.get(i).is_some_and(|c| c.1);
                            div()
                                .flex_1()
                                .flex_basis(px(0.0))
                                .min_w_0()
                                .px(px(12.0))
                                .py(px(6.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .when(num, |el| {
                                    el.text_right().font_family(type_scale::MONO_FAMILY)
                                })
                                .text_size(px(type_scale::CODE))
                                .line_height(px(18.0))
                                .text_color(if v.is_null() {
                                    t.text_disabled
                                } else {
                                    t.text_primary
                                })
                                .child(if v.is_null() {
                                    "NULL".to_string()
                                } else if num {
                                    group_number_text(&v.display_truncated(60))
                                } else {
                                    v.display_truncated(60)
                                })
                        },
                    )),
            );
    }
    let more_cols = set.columns.len().saturating_sub(RESULT_PREVIEW_COLS);
    let n = set.rows.len();
    let meta = format!(
        "{} row{}{}{} · {} ms{}{auto_note}",
        group_thousands(n as u64),
        if n == 1 { "" } else { "s" },
        if n > RESULT_PREVIEW_ROWS {
            format!(" · first {RESULT_PREVIEW_ROWS} shown")
        } else {
            String::new()
        },
        if more_cols > 0 {
            format!(
                " · {more_cols} more column{}",
                if more_cols == 1 { "" } else { "s" }
            )
        } else {
            String::new()
        },
        res.metrics.elapsed_ms,
        if res.metrics.preview_capped {
            " · preview cap reached"
        } else {
            ""
        },
    );
    grid.child(footer(meta)).into_any_element()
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
    use super::{
        code_runs, group_number_text, group_thousands, is_numeric_type, referenced_tables,
        runs_in_transaction,
    };

    #[test]
    fn plain_numbers_are_grouped_and_others_left_alone() {
        assert_eq!(group_number_text("48210.40"), "48,210.40");
        assert_eq!(group_number_text("-1234567"), "-1,234,567");
        assert_eq!(group_number_text("312"), "312");
        assert_eq!(group_number_text("1e10"), "1e10");
        assert_eq!(group_number_text("12."), "12.");
        assert_eq!(group_number_text("NaN"), "NaN");
    }
    use ds_domain::EngineKind;

    #[test]
    fn referenced_tables_reads_from_and_join_targets() {
        assert_eq!(
            referenced_tables(
                "SELECT r.name FROM orders o JOIN public.regions r ON r.id = o.region_id JOIN orders x ON true"
            ),
            vec!["orders".to_string(), "regions".to_string()]
        );
        assert!(referenced_tables("SELECT 1").is_empty());
        assert!(referenced_tables("SELECT * FROM (SELECT 1) s").is_empty());
    }

    #[test]
    fn backtick_spans_become_code_runs() {
        let (plain, runs) = code_runs("Run `gemini` once, then `Re-scan`.");
        assert_eq!(plain, "Run gemini once, then Re-scan.");
        let spans: Vec<&str> = runs.iter().map(|(r, _)| &plain[r.clone()]).collect();
        assert_eq!(spans, vec!["gemini", "Re-scan"]);
        let (plain, runs) = code_runs("No code here");
        assert_eq!(plain, "No code here");
        assert!(runs.is_empty());
    }

    #[test]
    fn numeric_types_are_recognised() {
        for ty in [
            "bigint",
            "numeric(12,2)",
            "double precision",
            "INT4",
            "decimal",
        ] {
            assert!(is_numeric_type(ty), "{ty}");
        }
        for ty in ["text", "varchar(20)", "timestamptz", "uuid", ""] {
            assert!(!is_numeric_type(ty), "{ty}");
        }
    }

    #[test]
    fn mysql_ddl_runs_outside_a_transaction() {
        assert!(runs_in_transaction(EngineKind::Postgres, "CREATE VIEW"));
        assert!(runs_in_transaction(EngineKind::Mysql, "UPDATE"));
        assert!(!runs_in_transaction(EngineKind::Mysql, "CREATE VIEW"));
    }

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(12_480), "12,480");
        assert_eq!(group_thousands(1_234_567), "1,234,567");
    }
}
