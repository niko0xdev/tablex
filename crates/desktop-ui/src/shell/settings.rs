//! Settings page, plus the small page primitives shared by the Connections, Activity, and
//! Settings pages (rows, pill selectors, toggles, form fields, and lazily created inputs).

use super::data::{page_button, tint_pill};
use super::*;
use ds_design_system::{ButtonTone, sizes, type_scale};
use ds_domain::{AgentKind, AgentMode};
use gpui_kit::{App, Div, Global, RenderOnce, ViewElement, WeakEntity};
use std::collections::HashMap;

// -----------------------------------------------------------------------------
// Shared page primitives
// -----------------------------------------------------------------------------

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

thread_local! {
    /// Inputs whose placeholder `ensure_placeholder` has already set.
    static PLACEHOLDERS_SET: std::cell::RefCell<std::collections::HashSet<gpui_kit::EntityId>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Sets the placeholder of a shell-owned input once. Pages render without a `Window`, so
/// the change is deferred to the next window update.
pub(super) fn ensure_placeholder(
    input: &Entity<InputState>,
    text: &'static str,
    cx: &mut Context<StudioShell>,
) {
    let id = input.entity_id();
    if !PLACEHOLDERS_SET.with(|set| set.borrow_mut().insert(id)) {
        return;
    }
    let input = input.clone();
    cx.defer(move |cx| {
        if let Some(window) = cx.windows().first().copied() {
            let _ = window.update(cx, |_, window, cx| {
                input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
            });
        }
    });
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
    /// Draw only the text field; the caller supplies the container, icon, and fill.
    pub plain: bool,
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
        if self.plain {
            return div().w_full().child(
                Input::new(&input)
                    .appearance(false)
                    .px_0()
                    .text_size(px(type_scale::LABEL)),
            );
        }
        let mut el = Input::new(&input).cleanable(true);
        if let Some((icon, colour)) = self.icon {
            el = el.prefix(lucide(icon, 14.0, colour));
        }
        div().w_full().child(el)
    }
}

/// Model fields in Settings › AI & agents, one per agent, created on first layout with the
/// saved model, plus the last validation error for each.
#[derive(Default)]
struct ModelInputs {
    inputs: HashMap<AgentKind, Entity<InputState>>,
    errors: HashMap<AgentKind, &'static str>,
    _subscriptions: Vec<Subscription>,
}

impl Global for ModelInputs {}

/// The model field for one agent. Saves on Enter or when focus leaves the field.
struct ModelInput {
    kind: AgentKind,
    saved: Option<String>,
    shell: WeakEntity<StudioShell>,
}

impl IntoElement for ModelInput {
    type Element = ViewElement<Self>;

    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for ModelInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kind = self.kind;
        let existing = cx
            .try_global::<ModelInputs>()
            .and_then(|g| g.inputs.get(&kind).cloned());
        let input = match existing {
            Some(input) => input,
            None => {
                let saved = self.saved.clone().unwrap_or_default();
                let created = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("Agent default")
                        .default_value(saved)
                });
                let shell = self.shell.clone();
                let sub =
                    window.subscribe(&created, cx, move |state, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            let typed = state.read(cx).value().to_string();
                            let _ = shell
                                .update(cx, |this, cx| this.save_agent_model(kind, &typed, cx));
                        }
                    });
                let store = cx.default_global::<ModelInputs>();
                store.inputs.insert(kind, created.clone());
                store._subscriptions.push(sub);
                created
            }
        };
        div().w(px(260.0)).child(Input::new(&input).cleanable(true))
    }
}

impl StudioShell {
    /// Validates and saves the model typed for `kind`; an empty field restores the default.
    fn save_agent_model(&mut self, kind: AgentKind, typed: &str, cx: &mut Context<Self>) {
        match ds_domain::normalise_model_name(typed) {
            Ok(model) => {
                cx.default_global::<ModelInputs>().errors.remove(&kind);
                if self.vm.settings.ai.model_for(kind) == model.as_deref() {
                    cx.notify();
                    return;
                }
                match model {
                    Some(m) => self.vm.settings.ai.agent_models.insert(kind, m),
                    None => self.vm.settings.ai.agent_models.remove(&kind),
                };
                self.persist_settings(cx);
            }
            Err(message) => {
                cx.default_global::<ModelInputs>()
                    .errors
                    .insert(kind, message);
                cx.notify();
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Settings page
// -----------------------------------------------------------------------------

/// Sections of the Settings page, in the order of the section list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsSection {
    Appearance,
    #[default]
    Agents,
    Privacy,
    Helpers,
    About,
}

impl SettingsSection {
    const NAV: [Self; 5] = [
        Self::Appearance,
        Self::Agents,
        Self::Privacy,
        Self::Helpers,
        Self::About,
    ];
    /// Order of the cards when no section is chosen first.
    const CARDS: [Self; 5] = [
        Self::Agents,
        Self::Appearance,
        Self::Helpers,
        Self::Privacy,
        Self::About,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Agents => "AI & agents",
            Self::Privacy => "Privacy",
            Self::Helpers => "Helper toolchain",
            Self::About => "About",
        }
    }
}

/// Which small value menu is open on the Settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsMenu {
    DefaultAgent,
    RowLimit,
    Timeout,
}

/// Page-local state that does not belong in the persisted settings.
#[derive(Default, Clone)]
struct SettingsUi {
    confirm_purge_drafts: bool,
    section: SettingsSection,
    menu: Option<SettingsMenu>,
}

impl Global for SettingsUi {}

const ROW_LIMIT_CHOICES: [usize; 5] = [10, 25, 50, 100, 200];
const TIMEOUT_CHOICES: [u64; 5] = [60, 120, 180, 300, 600];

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

/// The usual Homebrew command for a missing helper. Shown for the user to run; Database
/// Studio never installs helpers itself.
fn helper_install_hint(helper_id: &str) -> Option<&'static str> {
    Some(match helper_id {
        "aws" => "brew install awscli",
        "session-manager-plugin" => "brew install --cask session-manager-plugin",
        "gcloud" => "brew install --cask google-cloud-sdk",
        "cloud-sql-proxy" => "brew install cloud-sql-proxy",
        "az" => "brew install azure-cli",
        "kubectl" => "brew install kubectl",
        _ => return None,
    })
}

/// Install command and guide for each agent CLI, shown when none is found.
fn agent_install(kind: AgentKind) -> (&'static str, &'static str) {
    match kind {
        AgentKind::ClaudeCode => (
            "npm install -g @anthropic-ai/claude-code",
            "https://docs.anthropic.com/en/docs/claude-code",
        ),
        AgentKind::CodexCli => (
            "npm install -g @openai/codex",
            "https://github.com/openai/codex",
        ),
        AgentKind::OpenCode => ("npm install -g opencode-ai", "https://opencode.ai"),
        AgentKind::GeminiCli => (
            "npm install -g @google/gemini-cli",
            "https://github.com/google-gemini/gemini-cli",
        ),
        AgentKind::Pi => (
            "npm install -g @earendil-works/pi-coding-agent",
            "https://github.com/earendil-works/pi",
        ),
        AgentKind::Goose => ("brew install block-goose-cli", "https://goose-docs.ai"),
    }
}

/// Text with `code` spans: backtick-quoted parts render as small mono chips.
fn text_with_code(t: &AstryxTokens, text: &str) -> Div {
    let mut row = div().flex().flex_wrap().items_center();
    for (i, part) in text.split('`').enumerate() {
        if part.is_empty() {
            continue;
        }
        if i % 2 == 1 {
            row = row.child(
                div()
                    .mx(px(2.0))
                    .px(px(5.0))
                    .rounded(px(radii::INNER))
                    .bg(t.surface_raised)
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_primary)
                    .child(part.to_string()),
            );
        } else {
            row = row.child(part.replace(' ', "\u{00a0}"));
        }
    }
    row
}

/// Bordered settings card with a title block (H2 and an optional description, and an
/// optional trailing action).
fn settings_card(
    t: &AstryxTokens,
    title: &str,
    description: Option<&str>,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .rounded(px(radii::CONTAINER))
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .pt(px(16.0))
                .px(px(18.0))
                .pb(px(12.0))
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
                                .child(title.to_string()),
                        )
                        .when_some(description, |el, d| {
                            el.child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .line_height(px(18.0))
                                    .text_color(t.text_secondary)
                                    .child(d.to_string()),
                            )
                        }),
                )
                .when_some(action, |el, a| el.child(a)),
        )
}

/// One labelled row of a settings card: label and explanation left, control right.
fn settings_row(
    t: &AstryxTokens,
    label: &str,
    description: &str,
    disabled: bool,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(16.0))
        .px(px(18.0))
        .py(px(12.0))
        .border_t_1()
        .border_color(t.border_subtle)
        .child(
            div()
                .flex_1()
                .min_w(px(240.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if disabled {
                            t.text_disabled
                        } else {
                            t.text_primary
                        })
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(16.0))
                        .text_color(if disabled {
                            t.text_muted
                        } else {
                            t.text_secondary
                        })
                        .child(description.to_string()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

/// Aurora segmented track (`.tabs`): a `soft` pill; add `seg`s as children. Tracks that
/// wrap onto two lines override the radius with `radii::PANEL`.
pub(super) fn seg_track(t: &AstryxTokens) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .p(px(3.0))
        .rounded_full()
        .bg(t.surface_raised)
}

/// One option of a segmented control; the chosen one is raised and bold.
pub(super) fn seg(t: &AstryxTokens, label: &'static str, active: bool, pad: f32) -> Div {
    let hover = t.surface_hover;
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px(px(pad + 2.0))
        .rounded_full()
        .text_size(px(type_scale::LABEL))
        .child(label)
        .when(active, |el| {
            el.bg(t.surface)
                .shadow(t.shadow_low())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
        })
        .when(!active, |el| {
            el.font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
        })
}

/// Switch: the knob position says on or off; the track turns dark when on.
pub(super) fn switch(t: &AstryxTokens, on: bool) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .w(px(40.0))
        .h(px(24.0))
        .p(px(2.0))
        .rounded_full()
        .cursor_pointer()
        .bg(if on { t.accent } else { t.switch_off })
        .when(on, |el| el.justify_end())
        .child(
            div()
                .size(px(20.0))
                .rounded_full()
                .bg(if on { t.on_accent } else { gpui_kit::white() })
                .shadow(t.shadow_low()),
        )
}

/// A value box that opens a small menu of choices: `[ 50 ] rows`.
fn value_box(t: &AstryxTokens, value: String, unit: &'static str, disabled: bool) -> Div {
    let fg = if disabled {
        t.text_disabled
    } else {
        t.text_primary
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .w(px(72.0))
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(radii::ELEMENT))
                .bg(t.surface_raised)
                .flex()
                .items_center()
                .justify_end()
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CODE))
                .text_color(fg)
                .when(!disabled, |el| el.cursor_pointer())
                .child(value),
        )
        .child(
            div()
                .w(px(28.0))
                .text_size(px(type_scale::CODE))
                .text_color(if disabled {
                    t.text_disabled
                } else {
                    t.text_secondary
                })
                .child(unit),
        )
}

/// Preview only: show the helper toolchain first, or the usual order.
#[cfg(feature = "preview")]
pub(super) fn preview_settings_helpers_first(cx: &mut App, helpers_first: bool) {
    cx.set_global(SettingsUi {
        section: if helpers_first {
            SettingsSection::Helpers
        } else {
            SettingsSection::Agents
        },
        ..SettingsUi::default()
    });
}

impl StudioShell {
    pub(super) fn open_about(&mut self, cx: &mut Context<Self>) {
        cx.set_global(SettingsUi {
            section: SettingsSection::About,
            ..SettingsUi::default()
        });
        self.vm.route = Some(AppRoute::Settings);
        cx.notify();
    }

    fn persist_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.services.repo.save_settings(&self.vm.settings) {
            self.vm.banner_error = Some((
                format!("Settings could not be saved: {}", e.message),
                e.remediation,
            ));
        }
        cx.notify();
    }

    /// Looks for the helper CLIs again, off the render path.
    fn rescan_helpers(&mut self, cx: &mut Context<Self>) {
        let toolchain = self.services.toolchain.clone();
        let handle = self.tokio.clone();
        self.vm.helpers.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let detected = handle
                .spawn(async move { toolchain.detect_all().await })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.vm.helpers = detected;
                cx.notify();
            });
        })
        .detach();
    }

    /// A popover list of choices under a control; picking one runs `pick`.
    fn settings_menu<T: Copy + 'static>(
        &self,
        t: &AstryxTokens,
        id: &'static str,
        width: f32,
        choices: Vec<(T, String, bool)>,
        pick: fn(&mut StudioShell, T, &mut Context<StudioShell>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = t.surface_hover;
        gpui_kit::deferred(
            div()
                .id(id)
                .absolute()
                .top(px(36.0))
                .right_0()
                .w(px(width))
                .p(px(6.0))
                .flex()
                .flex_col()
                .rounded(px(radii::PANEL))
                .bg(t.popover)
                .shadow(t.shadow_high())
                .on_mouse_down_out(cx.listener(|_, _, _, cx| {
                    cx.default_global::<SettingsUi>().menu = None;
                    cx.notify();
                }))
                .children(
                    choices
                        .into_iter()
                        .enumerate()
                        .map(|(i, (value, label, on))| {
                            div()
                                .id(SharedString::from(format!("{id}-{i}")))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .h(px(32.0))
                                .px(px(10.0))
                                .rounded(px(radii::ELEMENT))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .text_size(px(type_scale::LABEL))
                                .text_color(t.text_primary)
                                .child(div().flex_1().child(label))
                                .when(on, |el| {
                                    el.child(lucide(IconName::Check, 14.0, t.text_primary))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.default_global::<SettingsUi>().menu = None;
                                    pick(this, value, cx);
                                }))
                        }),
                ),
        )
        .with_priority(1)
        .into_any_element()
    }

    pub(super) fn render_settings(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let ui = cx.try_global::<SettingsUi>().cloned().unwrap_or_default();
        let hover = t.surface_hover;

        let nav = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(2.0))
            .w(px(190.0))
            .pt(px(2.0))
            .child(
                div()
                    .mb(px(10.0))
                    .px(px(10.0))
                    .text_size(px(type_scale::HEADING_1))
                    .line_height(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child("Settings"),
            )
            .children(SettingsSection::NAV.into_iter().map(|s| {
                let on = ui.section == s;
                div()
                    .id(SharedString::from(format!("set-nav-{s:?}")))
                    .flex()
                    .items_center()
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .text_size(px(type_scale::BODY))
                    .font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if on { t.text_primary } else { t.text_secondary })
                    .when(on, |el| el.bg(t.surface_raised))
                    .when(!on, |el| el.hover(move |st| st.bg(hover)))
                    .child(s.label())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.default_global::<SettingsUi>().section = s;
                        cx.notify();
                    }))
            }));

        // The chosen section comes first; the others keep their usual order.
        let mut order: Vec<SettingsSection> = vec![ui.section];
        order.extend(
            SettingsSection::CARDS
                .into_iter()
                .filter(|s| *s != ui.section),
        );
        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .max_w(px(760.0))
            .gap(px(16.0))
            .child(
                div()
                    .text_size(px(type_scale::CODE))
                    .line_height(px(18.0))
                    .text_color(t.text_secondary)
                    .child("Appearance, local agents, privacy, and the helper tools TableX uses."),
            );
        for s in order {
            content = content.child(match s {
                SettingsSection::Agents => self.render_settings_agents(t, &ui, cx),
                SettingsSection::Appearance => self.render_settings_appearance(t, cx),
                SettingsSection::Privacy => {
                    self.render_settings_privacy(t, ui.confirm_purge_drafts, cx)
                }
                SettingsSection::Helpers => self.render_settings_helpers(t, cx),
                SettingsSection::About => self.render_settings_about(t),
            });
        }

        div()
            .id("settings-scroll")
            .size_full()
            .bg(t.surface)
            .overflow_y_scroll()
            .pt(px(24.0))
            .px(px(24.0))
            .pb(px(40.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(980.0))
                    .mx_auto()
                    .flex()
                    .items_start()
                    .gap(px(32.0))
                    .child(nav)
                    .child(content),
            )
    }

    fn render_settings_appearance(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let s = &self.vm.settings;
        let theme = seg_track(t).children(
            [
                (ThemeMode::System, "System"),
                (ThemeMode::Light, "Light"),
                (ThemeMode::Dark, "Dark"),
            ]
            .into_iter()
            .map(|(mode, label)| {
                seg(t, label, s.theme == mode, 14.0)
                    .id(SharedString::from(format!("set-theme-{mode:?}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_theme(mode, window, cx);
                    }))
            }),
        );
        let density = seg_track(t).children(
            [
                (UiDensity::Comfortable, "Comfortable"),
                (UiDensity::Compact, "Compact"),
                (UiDensity::Spacious, "Spacious"),
            ]
            .into_iter()
            .map(|(d, label)| {
                seg(t, label, s.density == d, 14.0)
                    .id(SharedString::from(format!("set-density-{d:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.settings.density = d;
                        this.persist_settings(cx);
                    }))
            }),
        );
        settings_card(t, "Appearance", None, None)
            .child(settings_row(
                t,
                "Theme",
                "System follows your Mac's light or dark appearance.",
                false,
                theme,
            ))
            .child(
                settings_row(
                    t,
                    "Density",
                    "Row height in data grids and lists.",
                    false,
                    density,
                )
                .pb(px(16.0)),
            )
    }

    fn render_settings_agents(
        &self,
        t: &AstryxTokens,
        ui: &SettingsUi,
        cx: &mut Context<Self>,
    ) -> Div {
        let ai = &self.vm.settings.ai;
        let detecting = self.vm.ask.detecting;
        let found: Vec<_> = self
            .vm
            .ask
            .agents
            .iter()
            .filter(|a| a.is_available())
            .collect();
        let default_kind = ai
            .default_agent
            .filter(|k| found.iter().any(|a| a.kind == *k))
            .or_else(|| found.first().map(|a| a.kind));

        // Default agent: a select-like box with a menu of the installed agents.
        let default_box = div()
            .id("set-default-agent")
            .relative()
            .flex()
            .items_center()
            .gap(px(8.0))
            .w(px(220.0))
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(radii::ELEMENT))
            .bg(t.surface_raised)
            .text_size(px(type_scale::BODY))
            .text_color(if found.is_empty() {
                t.text_disabled
            } else {
                t.text_primary
            })
            .child(
                div()
                    .flex_1()
                    .child(default_kind.map(|k| k.label()).unwrap_or("No agent found")),
            )
            .child(lucide(
                IconName::ChevronDown,
                14.0,
                if found.is_empty() {
                    t.text_disabled
                } else {
                    t.text_secondary
                },
            ))
            .when(!found.is_empty(), |el| {
                el.cursor_pointer().on_click(cx.listener(|_, _, _, cx| {
                    let ui = cx.default_global::<SettingsUi>();
                    ui.menu = match ui.menu {
                        Some(SettingsMenu::DefaultAgent) => None,
                        _ => Some(SettingsMenu::DefaultAgent),
                    };
                    cx.notify();
                }))
            })
            .when(ui.menu == Some(SettingsMenu::DefaultAgent), |el| {
                el.child(
                    self.settings_menu(
                        t,
                        "set-agent-menu",
                        220.0,
                        found
                            .iter()
                            .map(|a| {
                                (
                                    a.kind,
                                    a.kind.label().to_string(),
                                    Some(a.kind) == default_kind,
                                )
                            })
                            .collect(),
                        |this, kind, cx| {
                            this.vm.settings.ai.default_agent = Some(kind);
                            this.vm.ask.selected_agent = Some(kind);
                            this.persist_settings(cx);
                        },
                        cx,
                    ),
                )
            });

        // Agents on this Mac.
        let rescan = page_button_local(
            t,
            if detecting {
                IconName::LoaderCircle
            } else {
                IconName::RefreshCw
            },
            if detecting {
                "Scanning\u{2026}"
            } else {
                "Re-scan"
            },
            detecting,
        )
        .id("set-agents-rescan")
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.vm.ask.detecting {
                this.detect_local_agents(cx);
            }
        }));
        let list: AnyElement = if found.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .p(px(14.0))
                .rounded(px(radii::CONTAINER))
                .bg(t.sunken)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(if detecting {
                                    "Looking for agent CLIs on this Mac\u{2026}"
                                } else {
                                    "No agent CLI found on this Mac"
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::CODE))
                                .line_height(px(18.0))
                                .text_color(t.text_secondary)
                                .child("Install one of these, sign in through its own CLI, then press Re-scan. Until then you can still use the SQL editor and data grid."),
                        ),
                )
                .child(div().grid().grid_cols(2).gap(px(8.0)).children(
                    AgentKind::ALL.into_iter().map(|kind| {
                        let (cmd, url) = agent_install(kind);
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .min_w_0()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(type_scale::BODY))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_primary)
                                            .child(kind.label()),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("set-install-{kind:?}")))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .cursor_pointer()
                                            .text_size(px(type_scale::CODE))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.info)
                                            .child("Install guide")
                                            .child(lucide(IconName::ExternalLink, 12.0, t.info))
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.open_url(url);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::SMALL))
                                    .line_height(px(18.0))
                                    .text_color(t.text_secondary)
                                    .child(cmd),
                            )
                    }),
                ))
                .into_any_element()
        } else {
            let model_errors = cx
                .try_global::<ModelInputs>()
                .map(|g| g.errors.clone())
                .unwrap_or_default();
            let mut rows = div()
                .flex()
                .flex_col()
                .rounded(px(radii::CONTAINER))
                .bg(t.sunken);
            for (i, a) in found.iter().enumerate() {
                let signed_out = a.readiness() == ds_agent::AgentReadiness::NotSignedIn;
                let status = if signed_out {
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .h(px(22.0))
                        .px(px(9.0))
                        .rounded_full()
                        .bg(t.warning_bg)
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.warning)
                        .child(lucide(IconName::TriangleAlert, 12.0, t.warning))
                        .child("Not signed in")
                } else {
                    super::data::tint_pill_icon(
                        IconName::CircleCheck,
                        a.readiness().label(),
                        t.success_bg,
                        t.success,
                        type_scale::SMALL,
                        22.0,
                        9.0,
                    )
                };
                rows = rows.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .when(i > 0, |el| el.border_t_1().border_color(t.border_subtle))
                        .child(
                            div()
                                .flex_shrink_0()
                                .size(px(28.0))
                                .rounded_full()
                                .bg(t.accent_secondary_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(type_scale::CAPTION))
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.accent_secondary)
                                .child(a.kind.monogram()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(220.0))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(type_scale::BODY))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.text_primary)
                                                .child(a.kind.label()),
                                        )
                                        .when(Some(a.kind) == default_kind, |el| {
                                            el.child(tint_pill(
                                                "Default",
                                                t.surface_raised,
                                                t.text_secondary,
                                                type_scale::CAPTION,
                                                18.0,
                                                7.0,
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_size(px(type_scale::SMALL))
                                        .line_height(px(18.0))
                                        .text_color(t.text_secondary)
                                        .child(
                                            a.path
                                                .as_ref()
                                                .map(|p| p.display().to_string())
                                                .unwrap_or_default(),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w(px(70.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::CODE))
                                .text_color(t.text_secondary)
                                .child(a.version.clone().unwrap_or_default()),
                        )
                        .child(status)
                        .child(
                            div()
                                .w_full()
                                .pl(px(40.0))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(44.0))
                                        .text_size(px(type_scale::SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_secondary)
                                        .child("Model"),
                                )
                                .child(ModelInput {
                                    kind: a.kind,
                                    saved: ai.model_for(a.kind).map(str::to_owned),
                                    shell: cx.entity().downgrade(),
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(180.0))
                                        .text_size(px(type_scale::CODE))
                                        .line_height(px(18.0))
                                        .text_color(t.text_muted)
                                        .child(text_with_code(t, a.kind.model_hint())),
                                ),
                        )
                        .when_some(model_errors.get(&a.kind).copied(), |el, message| {
                            el.child(
                                div()
                                    .w_full()
                                    .pl(px(94.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.danger)
                                    .child(lucide(IconName::CircleAlert, 12.0, t.danger))
                                    .child(format!("Not saved: {message}")),
                            )
                        })
                        .when_some(a.remediation().filter(|_| signed_out), |el, r| {
                            el.child(
                                div()
                                    .w_full()
                                    .pl(px(40.0))
                                    .text_size(px(type_scale::CODE))
                                    .line_height(px(18.0))
                                    .text_color(t.text_secondary)
                                    .child(text_with_code(t, &r)),
                            )
                        }),
                );
            }
            rows.into_any_element()
        };

        let share = ai.share_result_rows;
        let mode = seg_track(t).children([AgentMode::Plan, AgentMode::Act].into_iter().map(|m| {
            seg(t, m.label(), ai.default_mode == m, 16.0)
                .id(SharedString::from(format!("set-mode-{m:?}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.vm.settings.ai.default_mode = m;
                    this.vm.ask.mode = m;
                    this.persist_settings(cx);
                }))
        }));
        let share_toggle =
            switch(t, share)
                .id("set-share-rows")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.settings.ai.share_result_rows = !this.vm.settings.ai.share_result_rows;
                    this.persist_settings(cx);
                }));
        let row_limit = div()
            .id("set-row-limit")
            .relative()
            .child(value_box(
                t,
                ai.result_row_limit.to_string(),
                "rows",
                !share,
            ))
            .when(share, |el| {
                el.on_click(cx.listener(|_, _, _, cx| {
                    let ui = cx.default_global::<SettingsUi>();
                    ui.menu = match ui.menu {
                        Some(SettingsMenu::RowLimit) => None,
                        _ => Some(SettingsMenu::RowLimit),
                    };
                    cx.notify();
                }))
            })
            .when(share && ui.menu == Some(SettingsMenu::RowLimit), |el| {
                el.child(
                    self.settings_menu(
                        t,
                        "set-rows-menu",
                        140.0,
                        ROW_LIMIT_CHOICES
                            .into_iter()
                            .map(|n| (n, format!("{n} rows"), ai.result_row_limit == n))
                            .collect(),
                        |this, n, cx| {
                            this.vm.settings.ai.result_row_limit = n;
                            this.persist_settings(cx);
                        },
                        cx,
                    ),
                )
            });
        let timeout = div()
            .id("set-timeout")
            .relative()
            .child(value_box(t, ai.timeout_secs.to_string(), "s", false))
            .on_click(cx.listener(|_, _, _, cx| {
                let ui = cx.default_global::<SettingsUi>();
                ui.menu = match ui.menu {
                    Some(SettingsMenu::Timeout) => None,
                    _ => Some(SettingsMenu::Timeout),
                };
                cx.notify();
            }))
            .when(ui.menu == Some(SettingsMenu::Timeout), |el| {
                el.child(
                    self.settings_menu(
                        t,
                        "set-timeout-menu",
                        140.0,
                        TIMEOUT_CHOICES
                            .into_iter()
                            .map(|s| (s, format!("{s} s"), ai.timeout_secs == s))
                            .collect(),
                        |this, s, cx| {
                            this.vm.settings.ai.timeout_secs = s;
                            this.persist_settings(cx);
                        },
                        cx,
                    ),
                )
            });
        let share_description = format!(
            "Off by default. Agents always receive your schema (table and column names). When this is on, up to {} result rows per step are also sent so the agent can summarise them. Rows can contain personal or sensitive data.",
            ai.result_row_limit
        );

        settings_card(
            t,
            "AI & agents",
            Some("TableX uses an agent CLI that is already installed on this Mac. Agents sign in through their own CLI; no API keys are stored here."),
            None,
        )
        .child(settings_row(
            t,
            "Default agent",
            "Used for new chats. Each chat keeps the agent it started with.",
            false,
            default_box,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .px(px(18.0))
                .py(px(12.0))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(type_scale::HEADING_3))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child("Agents on this Mac"),
                        )
                        .child(rescan),
                )
                .child(list),
        )
        .child(settings_row(
            t,
            "Default mode",
            "Plan: the agent proposes steps and nothing runs until you approve. Act: approved read steps run automatically; changes always need review. Production connections always use Plan.",
            false,
            mode,
        ))
        .child(settings_row(
            t,
            "Share result rows with the agent",
            &share_description,
            false,
            share_toggle,
        ))
        .child(settings_row(
            t,
            "Row limit per step",
            if share {
                "Maximum rows sent to the agent for each step."
            } else {
                "Applies only when sharing result rows is on."
            },
            !share,
            row_limit,
        ))
        .child(settings_row(
            t,
            "Agent timeout",
            "How long to wait for the agent before stopping a request.",
            false,
            timeout,
        ))
        .child(
            div().pt(px(4.0)).px(px(18.0)).pb(px(18.0)).child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.sunken)
                    .child(lucide(IconName::ShieldCheck, 16.0, t.text_secondary))
                    .child(
                        div()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child("Agents run on this Mac through their own CLI with a cleared environment, in an empty sandbox folder. Credentials are never sent."),
                    ),
            ),
        )
    }

    fn render_settings_privacy(
        &self,
        t: &AstryxTokens,
        confirm_purge: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = &self.vm.settings;
        let csv = switch(t, s.safe_csv_formula_guard)
            .id("set-csv-guard")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.settings.safe_csv_formula_guard = !this.vm.settings.safe_csv_formula_guard;
                this.persist_settings(cx);
            }));
        let strict = switch(t, s.strict_prod_readonly)
            .id("set-strict-prod")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.settings.strict_prod_readonly = !this.vm.settings.strict_prod_readonly;
                this.persist_settings(cx);
            }));
        let purge = page_button(
            t,
            ButtonTone::Secondary,
            None,
            "Purge drafts\u{2026}",
            sizes::ELEMENT_SM,
            confirm_purge,
        )
        .id("set-purge-drafts")
        .on_click(cx.listener(|_, _, _, cx| {
            cx.default_global::<SettingsUi>().confirm_purge_drafts = true;
            cx.notify();
        }));

        let mut card = settings_card(
            t,
            "Privacy",
            Some("Passwords live in the macOS Keychain only, never in plain text."),
            None,
        )
        .child(settings_row(
            t,
            "Safe CSV formula guard",
            "Exported cells that start with =, +, -, or @ are prefixed so spreadsheet apps do not run them as formulas.",
            false,
            csv,
        ))
        .child(settings_row(
            t,
            "Keep production read-only",
            "Production connections are created read-only, and the connection dialog will not let you switch them to read-write.",
            false,
            strict,
        ))
        .child(settings_row(
            t,
            "Saved SQL drafts",
            "Drafts saved with ⌘S are stored on this Mac only. Purging removes every saved draft.",
            false,
            purge,
        ));

        if confirm_purge {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .mx(px(18.0))
                    .mb(px(16.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::CODE))
                            .text_color(t.danger)
                            .child("Purge every saved SQL draft? This cannot be undone."),
                    )
                    .child(
                        page_button(
                            t,
                            ButtonTone::Secondary,
                            None,
                            "Cancel",
                            sizes::ELEMENT_SM,
                            false,
                        )
                        .id("set-purge-cancel")
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.default_global::<SettingsUi>().confirm_purge_drafts = false;
                            cx.notify();
                        })),
                    )
                    .child(
                        page_button(
                            t,
                            ButtonTone::Primary,
                            None,
                            "Purge drafts",
                            sizes::ELEMENT_SM,
                            false,
                        )
                        .bg(t.danger)
                        .text_color(t.on_accent)
                        .id("set-purge-confirm")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.default_global::<SettingsUi>().confirm_purge_drafts = false;
                            match this.services.repo.purge_all_drafts() {
                                Ok(n) => {
                                    this.vm.banner_info =
                                        Some(format!("Purged {n} saved SQL draft(s)."));
                                }
                                Err(e) => {
                                    this.vm.banner_error = Some((e.message, e.remediation));
                                }
                            }
                            cx.notify();
                        })),
                    ),
            );
        }
        card
    }

    fn render_settings_helpers(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let rescan = page_button_local(
            t,
            IconName::RefreshCw,
            "Re-scan",
            self.vm.helpers.is_empty(),
        )
        .id("set-helpers-rescan")
        .on_click(cx.listener(|this, _, _, cx| this.rescan_helpers(cx)))
        .into_any_element();
        let mut card = settings_card(
            t,
            "Helper toolchain",
            Some(
                "Official command-line tools used for tunnels and cloud sign-in. TableX never installs them for you.",
            ),
            Some(rescan),
        );
        if self.vm.helpers.is_empty() {
            return card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(18.0))
                    .py(px(12.0))
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(lucide(IconName::LoaderCircle, 14.0, t.info))
                    .child("Checking which helper tools are installed\u{2026}"),
            );
        }
        for h in &self.vm.helpers {
            let right: AnyElement = if h.installed {
                let (label, bg, fg) = if h.verified {
                    ("\u{2713} Installed", t.success_bg, t.success)
                } else {
                    ("! Unverified", t.warning_bg, t.warning)
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(
                                h.path
                                    .as_ref()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default(),
                            ),
                    )
                    .child(tint_pill(label, bg, fg, type_scale::SMALL, 22.0, 9.0))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .children(helper_install_hint(&h.helper_id).map(|hint| {
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(text_with_code(t, &format!("Install with `{hint}`")))
                    }))
                    .child(tint_pill(
                        "\u{25cb} Missing",
                        t.surface_raised,
                        t.text_secondary,
                        type_scale::SMALL,
                        22.0,
                        9.0,
                    ))
                    .into_any_element()
            };
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(18.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::CODE))
                                    .line_height(px(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(h.helper_id.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .line_height(px(16.0))
                                    .text_color(t.text_secondary)
                                    .child(helper_purpose(&h.helper_id)),
                            ),
                    )
                    .child(right),
            );
        }
        card
    }

    fn render_settings_about(&self, t: &AstryxTokens) -> Div {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(14.0))
            .rounded(px(radii::CONTAINER))
            .border_1()
            .border_color(t.border)
            .child(
                gpui_kit::img(ds_design_system::TABLEX_ICON_PATH)
                    .size(px(64.0))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(type_scale::HEADING_1))
                            .line_height(px(32.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_primary)
                            .child("TableX™"),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_secondary)
                            .child("A local-first database client for macOS."),
                    )
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(format!("Version {}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
    }
}

/// Small secondary button with a leading icon (28 pt, label 12.5).
fn page_button_local(t: &AstryxTokens, icon: IconName, label: &'static str, disabled: bool) -> Div {
    page_button(
        t,
        ButtonTone::Secondary,
        Some(icon),
        label,
        sizes::ELEMENT_SM,
        disabled,
    )
}

#[cfg(test)]
mod tests {
    use super::helper_install_hint;

    #[test]
    fn install_hints_cover_missing_helpers_but_not_ssh() {
        assert_eq!(helper_install_hint("az"), Some("brew install azure-cli"));
        assert_eq!(helper_install_hint("ssh"), None);
    }
}
