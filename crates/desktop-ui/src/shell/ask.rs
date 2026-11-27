//! ask view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Grok-Inspired Centered Neon Welcome Stage (UI01)
    // -------------------------------------------------------------------------
    pub(super) fn render_welcome(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let action_tile = |id: &'static str,
                           icon: IconName,
                           title: &'static str,
                           desc: &'static str,
                           glow: gpui_kit::Hsla,
                           badge_bg: gpui_kit::Hsla| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(10.0))
                .p(px(18.0))
                .rounded(px(radii::LG))
                .bg(tokens.surface_raised)
                .border_1()
                .border_color(tokens.border)
                .border_t_2()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_hover).border_color(glow))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(34.0))
                        .rounded(px(radii::MD))
                        .bg(badge_bg)
                        .border_1()
                        .border_color(glow)
                        .child(lucide(icon, 16.5, glow)),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_secondary)
                        .child(desc),
                )
        };

        div()
            .id("welcome-scroll")
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .p(px(36.0))
            .bg(tokens.surface)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .max_w(px(740.0))
                    .gap(px(26.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(54.0))
                                    .rounded(px(16.0))
                                    .bg(tokens.selection)
                                    .border_2()
                                    .border_color(tokens.accent)
                                    .child(lucide(IconName::Zap, 24.0, tokens.accent)),
                            )
                            .child(
                                div()
                                    .text_size(px(26.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.text_primary)
                                    .child("Where are we querying today?"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(tokens.text_secondary)
                                    .child("Local-first Rust & GPUI workspace · PostgreSQL, MySQL, SQLite · AWS, GCP & Azure tunnels"),
                            ),
                    )
                    .child(
                        div()
                            .id("grok-hero-bar")
                            .flex()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .h(px(50.0))
                            .pl(px(18.0))
                            .pr(px(8.0))
                            .rounded_full()
                            .bg(tokens.canvas)
                            .border_1()
                            .border_color(tokens.border)
                            .cursor_pointer()
                            .hover(|s| s.border_color(tokens.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_command_palette = true;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(lucide(IconName::DatabaseSearch, 16.0, tokens.accent))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(tokens.text_muted)
                                            .child("Search saved profiles, jump to a table, or start a new connection..."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("grok-hero-cta")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(tokens.accent)
                                    .hover(|s| s.bg(tokens.accent_hover))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.on_accent)
                                    .child(lucide(IconName::ServerPlus, 13.0, tokens.on_accent))
                                    .child("New Connection")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.wizard = ConnectionWizardDraft::default();
                                        this.vm.route = Some(AppRoute::NewConnection);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .gap(px(12.0))
                            .child(
                                action_tile(
                                    "tile-new-conn",
                                    IconName::ServerPlus,
                                    "PostgreSQL & MySQL",
                                    "Strict TLS VerifyFull, SSH, SOCKS5, Kubernetes, or Cloud tunnels.",
                                    tokens.accent,
                                    tokens.selection,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.wizard = ConnectionWizardDraft::default();
                                    this.vm.route = Some(AppRoute::NewConnection);
                                    cx.notify();
                                })),
                            )
                            .child(
                                action_tile(
                                    "tile-open-sqlite",
                                    IconName::Folder,
                                    "Local SQLite",
                                    "Open or create .sqlite3 files locally with zero configuration.",
                                    tokens.accent_secondary,
                                    tokens.accent_secondary_bg,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("SQLite", &["sqlite", "sqlite3", "db"])
                                        .save_file()
                                    {
                                        let name = path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("Local SQLite")
                                            .to_string();
                                        let profile = ConnectionProfile::new_sqlite(name, path);
                                        let _ = this.services.repo.upsert_profile(&profile);
                                        this.vm.profiles =
                                            this.services.repo.list_profiles().unwrap_or_default();
                                        this.connect_profile(profile, cx);
                                    }
                                })),
                            )
                            .child(
                                action_tile(
                                    "tile-cloud",
                                    IconName::Cloud,
                                    "Cloud Identity & Tunnels",
                                    "AWS SSM / RDS IAM, GCP Cloud SQL / IAP, Azure Bastion / Entra.",
                                    tokens.success,
                                    tokens.success_bg,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.route = Some(AppRoute::CloudAccounts);
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap(px(16.0))
                            .pt(px(4.0))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘K")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Palette")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘N")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Connect")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘T")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("SQL")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘↩")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Run")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘S")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Save Draft"))),
                    ),
            )
    }
}
