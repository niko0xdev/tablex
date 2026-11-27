//! Settings page, plus the small page primitives shared by the Connections, Activity, and
//! Settings pages (page column, headers, pill selectors, toggles, and lazily created inputs).

use super::*;
use ds_design_system::{ButtonSize, ButtonTone, monogram, sizes, soft_button, type_scale};
use ds_domain::{AgentKind, AgentMode};
use gpui_kit::{App, Div, Global, RenderOnce, Stateful, ViewElement, WeakEntity};
use std::collections::HashMap;

// -----------------------------------------------------------------------------
// Shared page primitives
// -----------------------------------------------------------------------------

/// Maximum width of a page column, in points.
pub(super) const PAGE_MAX_W: f32 = 880.0;

/// The centred page column that holds a page's header and sections.
pub(super) fn page_column() -> Div {
    div()
        .w_full()
        .max_w(px(PAGE_MAX_W))
        .flex()
        .flex_col()
        .gap(px(28.0))
}

/// Scrollable page body: the column centred with 32 pt padding.
pub(super) fn page_scroll(id: &'static str, column: Div) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_center()
        .size_full()
        .p(px(32.0))
        .overflow_y_scroll()
        .child(column)
}

/// Page header: H1 title, a one-line description, and an optional action at the top right.
pub(super) fn page_header(
    t: &AstryxTokens,
    title: &str,
    description: &str,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(type_scale::HEADING_1))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .text_color(t.text_secondary)
                        .child(description.to_string()),
                ),
        )
        .when_some(action, |el, a| el.child(a))
}

/// Section heading with an optional description and an optional trailing action.
pub(super) fn section_title(
    t: &AstryxTokens,
    title: &str,
    description: Option<&str>,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(type_scale::HEADING_3))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title.to_string()),
                )
                .when_some(description, |el, d| {
                    el.child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child(d.to_string()),
                    )
                }),
        )
        .when_some(action, |el, a| el.child(a))
}

/// A card that holds `setting_row`s separated by hairlines.
pub(super) fn rows_card(t: &AstryxTokens) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(radii::CONTAINER))
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
}

/// One labelled row of a settings card: title and explanation left, control right.
pub(super) fn setting_row(
    t: &AstryxTokens,
    first: bool,
    title: &str,
    description: &str,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .px(px(16.0))
        .py(px(14.0))
        .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_primary)
                        .child(title.to_string()),
                )
                .when(!description.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child(description.to_string()),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

/// Pill selector: inactive `surface_raised`, active `accent` with `on_accent` text and a tick
/// (so the selection never relies on colour alone).
pub(super) fn select_pill(t: &AstryxTokens, label: impl Into<String>, active: bool) -> Div {
    let base = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(sizes::ELEMENT_SM))
        .px(px(12.0))
        .rounded_full()
        .text_size(px(type_scale::LABEL))
        .font_weight(FontWeight::MEDIUM);
    if active {
        base.bg(t.accent)
            .text_color(t.on_accent)
            .child(lucide(IconName::Check, 13.0, t.on_accent))
            .child(label.into())
    } else {
        let hover = t.surface_hover;
        base.bg(t.surface_raised)
            .text_color(t.text_primary)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(label.into())
    }
}

/// Track of a segmented control; add `segment`s as children.
pub(super) fn segmented_track(t: &AstryxTokens) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(radii::ELEMENT))
        .bg(t.surface_raised)
}

/// One option of a segmented control. The active option is raised and bold.
pub(super) fn segment(t: &AstryxTokens, label: impl Into<String>, active: bool) -> Div {
    let base = div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(sizes::ELEMENT_SM - 2.0))
        .px(px(12.0))
        .rounded(px(radii::INNER))
        .text_size(px(type_scale::LABEL))
        .child(label.into());
    if active {
        base.bg(t.surface)
            .shadow(t.shadow_low())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text_primary)
    } else {
        let hover = t.surface_hover;
        base.font_weight(FontWeight::MEDIUM)
            .text_color(t.text_secondary)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
    }
}

/// Switch with an explicit "On" / "Off" label.
pub(super) fn toggle_switch(t: &AstryxTokens, on: bool) -> Div {
    let track = div()
        .flex()
        .items_center()
        .w(px(34.0))
        .h(px(20.0))
        .p(px(2.0))
        .rounded_full()
        .when(on, |el| el.justify_end().bg(t.accent))
        .when(!on, |el| {
            el.justify_start()
                .bg(t.surface_raised)
                .border_1()
                .border_color(t.border_strong)
        })
        .child(
            div()
                .size(px(if on { 16.0 } else { 14.0 }))
                .rounded_full()
                .bg(if on { t.on_accent } else { t.surface })
                .shadow(t.shadow_low()),
        );
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .child(
            div()
                .w(px(24.0))
                .text_size(px(type_scale::SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .child(if on { "On" } else { "Off" }),
        )
        .child(track)
}

/// Square checkbox; the checked state shows a tick, not only a fill.
pub(super) fn checkbox(t: &AstryxTokens, checked: bool) -> Div {
    let base = div()
        .flex_shrink_0()
        .size(px(18.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radii::INNER));
    if checked {
        base.bg(t.accent)
            .child(lucide(IconName::Check, 13.0, t.on_accent))
    } else {
        base.bg(t.surface).border_1().border_color(t.border_strong)
    }
}

/// A labelled form field with an optional hint below the control.
pub(super) fn field(
    t: &AstryxTokens,
    label: &str,
    hint: Option<&str>,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .min_w_0()
        .child(
            div()
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_primary)
                .child(label.to_string()),
        )
        .child(control)
        .when_some(hint, |el, h| {
            el.child(
                div()
                    .text_size(px(type_scale::CAPTION))
                    .line_height(px(16.0))
                    .text_color(t.text_secondary)
                    .child(h.to_string()),
            )
        })
}

/// Soft button with a leading icon (same tones and sizes as `soft_button`).
pub(super) fn icon_label_button(
    t: &AstryxTokens,
    tone: ButtonTone,
    size: ButtonSize,
    icon: IconName,
    label: impl Into<String>,
    disabled: bool,
) -> Div {
    let (bg, fg, hover) = match tone {
        ButtonTone::Primary => (t.accent, t.on_accent, t.accent_hover),
        ButtonTone::Secondary => (t.surface_raised, t.text_primary, t.surface_hover),
        ButtonTone::Ghost => (
            gpui_kit::transparent_black(),
            t.text_primary,
            t.surface_hover,
        ),
        ButtonTone::Destructive => (t.danger_bg, t.danger, t.danger_bg),
    };
    let h = match size {
        ButtonSize::Small => sizes::ELEMENT_SM,
        ButtonSize::Medium => sizes::ELEMENT_MD,
        ButtonSize::Large => sizes::ELEMENT_LG,
    };
    let fg = if disabled { t.text_disabled } else { fg };
    let base = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(h))
        .px(px(if size == ButtonSize::Small {
            10.0
        } else {
            12.0
        }))
        .rounded(px(radii::ELEMENT))
        .text_size(px(type_scale::LABEL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(lucide(icon, 14.0, fg))
        .child(label.into());
    if disabled {
        base.bg(t.surface_raised)
    } else {
        base.bg(bg).cursor_pointer().hover(move |s| s.bg(hover))
    }
}

/// Quiet empty state: icon, title, and explanation, centred in a card.
pub(super) fn empty_state(t: &AstryxTokens, icon: IconName, title: &str, body: &str) -> Div {
    card_surface(t)
        .items_center()
        .py(px(32.0))
        .gap(px(8.0))
        .child(
            div()
                .size(px(40.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(t.surface_raised)
                .child(lucide(icon, 18.0, t.text_secondary)),
        )
        .child(
            div()
                .text_size(px(type_scale::HEADING_3))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(title.to_string()),
        )
        .child(
            div()
                .max_w(px(460.0))
                .text_size(px(type_scale::SMALL))
                .line_height(px(18.0))
                .text_color(t.text_secondary)
                .text_center()
                .child(body.to_string()),
        )
}

// -----------------------------------------------------------------------------
// Lazily created page inputs
// -----------------------------------------------------------------------------

/// Text inputs owned by the restyled pages. Pages render without a `Window`, so each input
/// is created the first time its `PageInput` element is laid out and kept for the app's life.
#[derive(Default)]
struct PageInputs {
    inputs: HashMap<&'static str, Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

impl Global for PageInputs {}

/// The input registered under `key`, once it has been rendered at least once.
pub(super) fn page_input(cx: &App, key: &'static str) -> Option<Entity<InputState>> {
    cx.try_global::<PageInputs>()?.inputs.get(key).cloned()
}

/// Current text of the input registered under `key` (empty before first render).
pub(super) fn page_input_value(cx: &App, key: &'static str) -> String {
    page_input(cx, key)
        .map(|i| i.read(cx).value().to_string())
        .unwrap_or_default()
}

/// Called when Enter is pressed in a `PageInput`.
pub(super) type PageInputEnter = fn(&mut StudioShell, &mut Window, &mut Context<StudioShell>);

/// A text input that creates and remembers its `InputState` on first layout. Every change
/// re-renders the shell so pages can filter as the user types.
pub(super) struct PageInput {
    pub key: &'static str,
    pub placeholder: &'static str,
    /// Leading icon and its colour (from the page's tokens).
    pub icon: Option<(IconName, gpui_kit::Hsla)>,
    pub shell: WeakEntity<StudioShell>,
    pub on_enter: Option<PageInputEnter>,
}

impl IntoElement for PageInput {
    type Element = ViewElement<Self>;

    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for PageInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let input = match page_input(cx, self.key) {
            Some(existing) => existing,
            None => {
                let placeholder = self.placeholder;
                let created = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                let shell = self.shell.clone();
                let on_enter = self.on_enter;
                let sub =
                    window.subscribe(&created, cx, move |_, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::Change => {
                                let _ = shell.update(cx, |_, cx| cx.notify());
                            }
                            InputEvent::PressEnter { .. } => {
                                if let Some(handler) = on_enter {
                                    let _ = shell.update(cx, |this, cx| handler(this, window, cx));
                                }
                            }
                            _ => {}
                        }
                    });
                let store = cx.default_global::<PageInputs>();
                store.inputs.insert(self.key, created.clone());
                store._subscriptions.push(sub);
                created
            }
        };
        let mut el = Input::new(&input).cleanable(true);
        if let Some((icon, colour)) = self.icon {
            el = el.prefix(lucide(icon, 14.0, colour));
        }
        div().w_full().child(el)
    }
}

// -----------------------------------------------------------------------------
// Settings page
// -----------------------------------------------------------------------------

/// Page-local state that does not belong in the persisted settings.
#[derive(Default, Clone)]
struct SettingsUi {
    confirm_purge_drafts: bool,
}

impl Global for SettingsUi {}

const ROW_LIMIT_CHOICES: [usize; 5] = [10, 25, 50, 100, 200];
const TIMEOUT_CHOICES: [(u64, &str); 5] = [
    (60, "1 min"),
    (120, "2 min"),
    (180, "3 min"),
    (300, "5 min"),
    (600, "10 min"),
];

/// Helper tool name in plain words for the toolchain list.
fn helper_purpose(helper_id: &str) -> &'static str {
    match helper_id {
        "ssh" => "SSH tunnels and the last hop of IAP and Bastion routes",
        "aws" => "AWS sign-in, SSM routes, and RDS IAM tokens",
        "session-manager-plugin" => "AWS SSM port forwarding",
        "gcloud" => "Google Cloud sign-in, IAP tunnels, and Cloud SQL IAM tokens",
        "cloud-sql-proxy" => "Cloud SQL Auth Proxy routes",
        "az" => "Azure sign-in, Bastion routes, and Entra ID tokens",
        "kubectl" => "Kubernetes port-forward routes",
        _ => "Connection helper",
    }
}

impl StudioShell {
    fn persist_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.services.repo.save_settings(&self.vm.settings) {
            self.vm.banner_error = Some((
                format!("Settings could not be saved: {}", e.message),
                e.remediation,
            ));
        }
        cx.notify();
    }

    pub(super) fn render_settings(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let ui = cx.try_global::<SettingsUi>().cloned().unwrap_or_default();

        let column = page_column()
            .child(page_header(
                t,
                "Settings",
                "Appearance, local agents, privacy, and the helper tools Database Studio uses.",
                None,
            ))
            .child(self.render_settings_appearance(t, cx))
            .child(self.render_settings_agents(t, cx))
            .child(self.render_settings_privacy(t, ui.confirm_purge_drafts, cx))
            .child(self.render_settings_helpers(t));

        page_scroll("settings-scroll", column)
    }

    fn render_settings_appearance(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let s = &self.vm.settings;
        let theme = segmented_track(t).children(
            [
                (ThemeMode::Light, "Light"),
                (ThemeMode::Dark, "Dark"),
                (ThemeMode::System, "System"),
            ]
            .into_iter()
            .map(|(mode, label)| {
                segment(t, label, s.theme == mode)
                    .id(SharedString::from(format!("set-theme-{mode:?}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_theme(mode, window, cx);
                    }))
            }),
        );
        let density = segmented_track(t).children(
            [
                (UiDensity::Compact, "Compact"),
                (UiDensity::Comfortable, "Comfortable"),
                (UiDensity::Spacious, "Spacious"),
            ]
            .into_iter()
            .map(|(d, label)| {
                segment(t, label, s.density == d)
                    .id(SharedString::from(format!("set-density-{d:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.settings.density = d;
                        this.persist_settings(cx);
                    }))
            }),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_title(t, "Appearance", None, None))
            .child(
                rows_card(t)
                    .child(setting_row(
                        t,
                        true,
                        "Theme",
                        "System follows your Mac's light or dark appearance.",
                        theme,
                    ))
                    .child(setting_row(
                        t,
                        false,
                        "Density",
                        "Row height in data grids and lists.",
                        density,
                    )),
            )
    }

    fn render_settings_agents(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let ai = &self.vm.settings.ai;
        let detecting = self.vm.ask.detecting;

        let rescan = icon_label_button(
            t,
            ButtonTone::Secondary,
            ButtonSize::Small,
            if detecting {
                IconName::LoaderCircle
            } else {
                IconName::RefreshCw
            },
            if detecting { "Scanning…" } else { "Re-scan" },
            detecting,
        )
        .id("set-agents-rescan")
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.vm.ask.detecting {
                this.detect_local_agents(cx);
            }
        }))
        .into_any_element();

        let mut agents = rows_card(t);
        for (i, kind) in AgentKind::ALL.into_iter().enumerate() {
            let detected = self.vm.ask.agent(kind);
            let ready = detected.is_some_and(|a| a.is_available());
            let is_default = ai.default_agent == Some(kind);
            let (pill_label, pill_tone) = match detected {
                Some(a) if a.is_available() => ("Ready", SemanticTone::Success),
                Some(_) => ("Not installed", SemanticTone::Neutral),
                None => ("Not scanned", SemanticTone::Neutral),
            };
            let path_line = match detected {
                Some(a) => match (&a.path, &a.version) {
                    (Some(p), Some(v)) => format!("{} · {v}", p.display()),
                    (Some(p), None) => format!("{} · version unknown", p.display()),
                    (None, _) => format!("`{}` was not found on this Mac", kind.binary_name()),
                },
                None => "Not scanned yet".to_string(),
            };

            let mut actions = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .flex_shrink_0()
                .child(status_pill(t, pill_label, pill_tone));
            if is_default {
                actions = actions.child(status_pill(t, "✓ Default", SemanticTone::Violet));
            } else if ready {
                actions = actions.child(
                    soft_button(
                        t,
                        ButtonTone::Ghost,
                        ButtonSize::Small,
                        "Make default",
                        false,
                    )
                    .id(SharedString::from(format!("set-agent-default-{kind:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.settings.ai.default_agent = Some(kind);
                        this.vm.ask.selected_agent = Some(kind);
                        this.persist_settings(cx);
                    })),
                );
            }

            agents = agents.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(16.0))
                    .py(px(12.0))
                    .when(i > 0, |el| el.border_t_1().border_color(t.border_subtle))
                    .child(monogram(t, kind.monogram(), 32.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(kind.label()),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child(path_line),
                            ),
                    )
                    .child(actions),
            );
        }

        let auto_default = ai.default_agent.is_none();
        let default_choice = div().flex().flex_wrap().gap(px(6.0)).child(
            select_pill(t, "First available", auto_default)
                .id("set-agent-auto")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.settings.ai.default_agent = None;
                    this.persist_settings(cx);
                })),
        );

        let mode =
            segmented_track(t).children([AgentMode::Plan, AgentMode::Act].into_iter().map(|m| {
                segment(t, m.label(), ai.default_mode == m)
                    .id(SharedString::from(format!("set-mode-{m:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.settings.ai.default_mode = m;
                        this.vm.ask.mode = m;
                        this.persist_settings(cx);
                    }))
            }));

        let share = ai.share_result_rows;
        let share_toggle = toggle_switch(t, share)
            .id("set-share-rows")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.settings.ai.share_result_rows = !this.vm.settings.ai.share_result_rows;
                this.persist_settings(cx);
            }));

        let row_limit = div()
            .flex()
            .gap(px(6.0))
            .children(ROW_LIMIT_CHOICES.into_iter().map(|n| {
                select_pill(t, n.to_string(), ai.result_row_limit == n)
                    .id(SharedString::from(format!("set-rows-{n}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.settings.ai.result_row_limit = n;
                        this.persist_settings(cx);
                    }))
            }));

        let timeout = div()
            .flex()
            .gap(px(6.0))
            .children(TIMEOUT_CHOICES.into_iter().map(|(secs, label)| {
                select_pill(t, label, ai.timeout_secs == secs)
                    .id(SharedString::from(format!("set-timeout-{secs}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.settings.ai.timeout_secs = secs;
                        this.persist_settings(cx);
                    }))
            }));

        let share_description = format!(
            "Off by default. Agents always receive your schema (table and column names). When this is on, up to {} result rows per step are also sent so the agent can summarise them. Rows can contain personal or sensitive data.",
            ai.result_row_limit
        );

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_title(
                t,
                "AI & agents",
                Some(
                    "Database Studio uses an agent CLI that is already installed on this Mac. Agents sign in through their own CLI; no API keys are stored here.",
                ),
                Some(rescan),
            ))
            .child(agents)
            .child(
                rows_card(t)
                    .child(setting_row(
                        t,
                        true,
                        "Default agent",
                        "Used for new threads. Pick another installed agent with Make default above.",
                        default_choice,
                    ))
                    .child(setting_row(
                        t,
                        false,
                        "Default mode",
                        "Plan: the agent proposes steps and nothing runs until you approve. Act: approved read steps run automatically; changes always need review. Production connections always use Plan.",
                        mode,
                    ))
                    .child(setting_row(
                        t,
                        false,
                        "Share result rows with the agent",
                        &share_description,
                        share_toggle,
                    ))
                    .child(setting_row(
                        t,
                        false,
                        "Row limit per step",
                        if share {
                            "Maximum rows sent to the agent for each step."
                        } else {
                            "Applies only when sharing result rows is on."
                        },
                        row_limit,
                    ))
                    .child(setting_row(
                        t,
                        false,
                        "Agent timeout",
                        "How long to wait for the agent before stopping a request.",
                        timeout,
                    )),
            )
    }

    fn render_settings_privacy(
        &self,
        t: &AstryxTokens,
        confirm_purge: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = &self.vm.settings;

        let csv = toggle_switch(t, s.safe_csv_formula_guard)
            .id("set-csv-guard")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.settings.safe_csv_formula_guard = !this.vm.settings.safe_csv_formula_guard;
                this.persist_settings(cx);
            }));
        let strict = toggle_switch(t, s.strict_prod_readonly)
            .id("set-strict-prod")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.settings.strict_prod_readonly = !this.vm.settings.strict_prod_readonly;
                this.persist_settings(cx);
            }));
        let purge = soft_button(
            t,
            ButtonTone::Secondary,
            ButtonSize::Small,
            "Purge drafts…",
            confirm_purge,
        )
        .id("set-purge-drafts")
        .on_click(cx.listener(|_, _, _, cx| {
            cx.default_global::<SettingsUi>().confirm_purge_drafts = true;
            cx.notify();
        }));

        let mut card = rows_card(t)
            .child(setting_row(
                t,
                true,
                "Safe CSV formula guard",
                "Exported cells that start with =, +, -, or @ are prefixed so spreadsheet apps do not run them as formulas.",
                csv,
            ))
            .child(setting_row(
                t,
                false,
                "Keep production read-only",
                "Production connections are created read-only, and the connection dialog will not let you switch them to read-write.",
                strict,
            ))
            .child(setting_row(
                t,
                false,
                "Saved SQL drafts",
                "Drafts saved with ⌘S are stored on this Mac only. Purging removes every saved draft.",
                purge,
            ));

        if confirm_purge {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .mx(px(12.0))
                    .mb(px(12.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.danger)
                            .child(lucide(IconName::TriangleAlert, 14.0, t.danger))
                            .child("Purge every saved SQL draft? This cannot be undone."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Ghost,
                                    ButtonSize::Small,
                                    "Cancel",
                                    false,
                                )
                                .id("set-purge-cancel")
                                .on_click(cx.listener(
                                    |_, _, _, cx| {
                                        cx.default_global::<SettingsUi>().confirm_purge_drafts =
                                            false;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Destructive,
                                    ButtonSize::Small,
                                    "Purge drafts",
                                    false,
                                )
                                .id("set-purge-confirm")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        cx.default_global::<SettingsUi>().confirm_purge_drafts =
                                            false;
                                        match this.services.repo.purge_all_drafts() {
                                            Ok(n) => {
                                                this.vm.banner_info =
                                                    Some(format!("Purged {n} saved SQL draft(s)."));
                                            }
                                            Err(e) => {
                                                this.vm.banner_error =
                                                    Some((e.message, e.remediation));
                                            }
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_title(
                t,
                "Privacy & safety",
                Some("Passwords live in the macOS Keychain only, never in plain text."),
                None,
            ))
            .child(card)
    }

    fn render_settings_helpers(&self, t: &AstryxTokens) -> Div {
        let body = if self.vm.helpers.is_empty() {
            rows_card(t).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(16.0))
                    .py(px(14.0))
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(lucide(IconName::LoaderCircle, 14.0, t.text_secondary))
                    .child("Checking which helper tools are installed…"),
            )
        } else {
            let mut card = rows_card(t);
            for (i, h) in self.vm.helpers.iter().enumerate() {
                let (label, tone) = if h.installed && h.verified {
                    ("✓ Installed", SemanticTone::Success)
                } else if h.installed {
                    ("! Unverified", SemanticTone::Warning)
                } else {
                    ("✕ Missing", SemanticTone::Warning)
                };
                let detail = match (&h.path, &h.detected_version) {
                    (Some(p), Some(v)) => format!("{} · {v}", p.display()),
                    (Some(p), None) => p.display().to_string(),
                    (None, _) => h.notes.clone(),
                };
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .px(px(16.0))
                        .py(px(12.0))
                        .when(i > 0, |el| el.border_t_1().border_color(t.border_subtle))
                        .child(lucide(IconName::Wrench, 15.0, t.text_secondary))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(type_scale::LABEL))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.text_primary)
                                                .child(h.display_name.clone()),
                                        )
                                        .child(
                                            div()
                                                .font_family(type_scale::MONO_FAMILY)
                                                .text_size(px(type_scale::CAPTION))
                                                .text_color(t.text_secondary)
                                                .child(h.helper_id.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::SMALL))
                                        .text_color(t.text_secondary)
                                        .child(helper_purpose(&h.helper_id)),
                                )
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(t.text_secondary)
                                        .child(detail),
                                ),
                        )
                        .child(status_pill(t, label, tone)),
                );
            }
            card
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_title(
                t,
                "Helper toolchain",
                Some(
                    "Official command-line tools used for tunnels and cloud sign-in. Database Studio never installs them for you.",
                ),
                None,
            ))
            .child(body)
    }
}
