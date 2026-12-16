//! Page rendering for the launcher. UI only paints state; all mutations go through methods on
//! [`Launcher`] defined in `app.rs`.

use gpui_kit::component::{
    ColorName, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, Theme,
    alert::Alert,
    button::{Button, ButtonVariants},
    h_flex,
    input::Textarea,
    label::Label,
    progress::Progress,
    resizable::{HandleEdge, resize_handle},
    spinner::Spinner,
    switch::Switch,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wengine_core::config::ThemePreference;
use wengine_core::update::UpdateStatus;

use crate::api::{AccountsData, AuthStatus};
use crate::app::{
    ActionKind, CONTRIBUTORS_URL, CREATOR_URL, DEPOT_DOWNLOADER_URL, DOCS_URL,
    DownloadDialogInfo, GPUI_KIT_URL, GPUI_URL, ISSUES_URL, LICENSE_URL, Launcher, Page,
    RELEASES_URL, REPKG_URL, REPO_URL, SettingsBusy, SettingsSnapshot, THIRD_PARTY_NOTICES_URL,
    UpdateUiError,
};
use crate::assets::LOGO_PATH;
use crate::downloads::{
    DownloadError, DownloadItem, DownloadPhase, DownloadStats, MAX_BATCH_ITEMS,
    MAX_PARALLEL_DOWNLOADS,
};
use crate::i18n::{fmt, t, Lang};
use crate::logic::{
    self, AutostartView, CompatView, HeroStatus, IssueView, PatchStateView, PrimaryAction,
};
use crate::markdown;
use crate::sidebar::{SidebarResizeDrag, measure_sidebar_fit_rems};

// ── Small presentation helpers ───────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
enum Tone {
    Success,
    Warning,
    Danger,
    Info,
    Neutral,
}

fn tag(tone: Tone, label: impl Into<SharedString>) -> Tag {
    let tag = match tone {
        Tone::Success => Tag::success(),
        Tone::Warning => Tag::warning(),
        Tone::Danger => Tag::danger(),
        Tone::Info => Tag::info(),
        Tone::Neutral => Tag::secondary(),
    };
    tag.child(label.into())
}

fn card(theme: &Theme) -> Div {
    v_flex()
        .w_full()
        .gap(rems(0.875))
        .p(rems(1.25))
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
}

fn soft_box(theme: &Theme) -> Div {
    v_flex()
        .w_full()
        .gap(rems(0.625))
        .p(rems(0.875))
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
}

fn card_title(theme: &Theme, icon: IconName, title: impl Into<SharedString>) -> AnyElement {
    h_flex()
        .gap_2()
        .child(Icon::new(icon).text_color(theme.primary))
        .child(
            div()
                .text_size(rems(0.9375))
                .font_semibold()
                .child(title.into()),
        )
        .into_any_element()
}

fn muted(theme: &Theme, text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_sm()
        .text_color(theme.muted_foreground)
        .whitespace_normal()
        .child(text.into())
        .into_any_element()
}

fn status_row(
    theme: &Theme,
    label: impl Into<SharedString>,
    tag_element: Tag,
    detail: Option<String>,
) -> AnyElement {
    let mut left = v_flex().gap(rems(0.125)).child(div().text_sm().child(label.into()));
    if let Some(detail) = detail {
        left = left.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(detail),
        );
    }
    h_flex()
        .w_full()
        .justify_between()
        .items_start()
        .gap_3()
        .child(left)
        .child(tag_element)
        .into_any_element()
}

fn kv_row(theme: &Theme, label: impl Into<SharedString>, value: impl Into<SharedString>) -> AnyElement {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(rems(9.5))
                .flex_none()
                .text_sm()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .whitespace_normal()
                .child(value.into()),
        )
        .into_any_element()
}

fn lang_button_id(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "language-en",
        Lang::Ru => "language-ru",
        Lang::Zh => "language-zh",
    }
}

// ── Shell ────────────────────────────────────────────────────────────────────────────────────

impl Launcher {
    pub(crate) fn render_sidebar(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapsed = self.sidebar.is_collapsed();
        let fit = measure_sidebar_fit_rems(window, self.lang);
        v_flex()
            .relative()
            .w(rems(self.sidebar.effective_width_rems(fit)))
            .h_full()
            .flex_none()
            .pt(rems(1.25))
            .pb(rems(1.25))
            .when(collapsed, |this| this.px(rems(0.75)))
            .when(!collapsed, |this| this.px(rems(1.25)))
            .gap(rems(0.625))
            .bg(theme.sidebar)
            .child(
                v_flex()
                    .gap(rems(0.25))
                    .child(self.nav_item(Page::Overview, IconName::LayoutDashboard, theme, cx))
                    .child(self.nav_item(Page::Downloads, IconName::ArrowDown, theme, cx))
                    .child(self.nav_item(Page::Settings, IconName::Settings, theme, cx))
                    .child(self.nav_item(Page::Updates, IconName::RefreshCw, theme, cx))
                    .child(self.nav_item(Page::About, IconName::Info, theme, cx)),
            )
            .child(
                resize_handle("sidebar-resize-handle", Axis::Horizontal)
                    .inside(HandleEdge::Trailing)
                    .on_drag(SidebarResizeDrag, |_, _, _, cx| cx.new(|_| Empty))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.begin_sidebar_drag(event.position.x, window);
                            if event.click_count == 2 {
                                this.toggle_sidebar_collapsed(cx);
                            }
                        }),
                    ),
            )
            .into_any_element()
    }

    fn nav_item(
        &self,
        page: Page,
        icon: IconName,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = self.lang;
        let active = self.page == page;
        let collapsed = self.sidebar.is_collapsed();
        let id = match page {
            Page::Overview => "nav-overview",
            Page::Downloads => "nav-downloads",
            Page::Settings => "nav-settings",
            Page::Updates => "nav-updates",
            Page::About => "nav-about",
        };
        let fg = if active {
            theme.sidebar_accent_foreground
        } else {
            theme.sidebar_foreground
        };
        h_flex()
            .id(id)
            .w_full()
            .h(rems(2.25))
            .items_center()
            .rounded(theme.radius)
            .cursor_pointer()
            .when(collapsed, |this| this.justify_center())
            .when(!collapsed, |this| this.gap_2().px(rems(0.75)))
            .when(active, |this| this.bg(theme.sidebar_accent))
            .when(!active, |this| {
                this.hover(|style| style.bg(theme.sidebar_accent.opacity(0.55)))
            })
            .child(Icon::new(icon).text_color(fg))
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(fg)
                        .when(active, |this| this.font_semibold())
                        .child(t(lang, page.nav_key())),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.set_page(page, cx)))
            .into_any_element()
    }

    pub(crate) fn render_page_header(&self, theme: &Theme, _cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let daemon_tag = if self.snapshot.daemon_running {
            tag(Tone::Success, t(lang, "status.running"))
        } else {
            tag(Tone::Neutral, t(lang, "status.stopped"))
        };
        h_flex()
            .w_full()
            .justify_between()
            .items_start()
            .gap_4()
            .px(rems(1.75))
            .pt(rems(1.5))
            .pb(rems(1.0))
            .child(
                v_flex()
                    .gap(rems(0.25))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(rems(1.5))
                            .font_bold()
                            .child(t(lang, self.page.title_key())),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(t(lang, self.page.subtitle_key())),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_none()
                    .child(
                        Icon::new(IconName::CircleUser)
                            .text_color(theme.muted_foreground),
                    )
                    .child(daemon_tag),
            )
            .into_any_element()
    }
}

// ── Downloads ────────────────────────────────────────────────────────────────────────────────

impl Launcher {
    pub(crate) fn render_downloads(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let online = self.snapshot.daemon_running;
        let mut root = v_flex().w_full().gap(rems(1.0));
        if online {
            root = root.child(self.render_download_form(theme, cx));
        } else {
            root = root.child(
                Alert::info(
                    "downloads-daemon-required",
                    t(lang, "downloads.daemon_required"),
                )
                .into_any_element(),
            );
        }
        if online || !self.downloads.items.is_empty() {
            root = root.child(self.render_download_queue(theme, cx));
        }
        root.into_any_element()
    }

    fn render_download_form(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let preview = &self.downloads.preview;
        let mut panel = card(theme)
            .child(card_title(
                theme,
                IconName::Plus,
                t(lang, "downloads.form.title"),
            ))
            .child(muted(theme, t(lang, "downloads.form.desc")))
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(t(lang, "downloads.input.label")),
            )
            .child(
                Textarea::new(&self.downloads_input)
                    .w_full()
                    .aria_label(t(lang, "downloads.input.label")),
            )
            .child(muted(
                theme,
                fmt(
                    lang,
                    "downloads.input.hint",
                    &[
                        ("max_items", &MAX_BATCH_ITEMS.to_string()),
                        ("parallel", &MAX_PARALLEL_DOWNLOADS.to_string()),
                    ],
                ),
            ));

        if preview.valid_count > 0 {
            let mut summary = fmt(
                lang,
                "downloads.ready",
                &[("count", &preview.valid_count.to_string())],
            );
            if preview.duplicates > 0 {
                summary.push_str(" · ");
                summary.push_str(&fmt(
                    lang,
                    "downloads.duplicates_skipped",
                    &[("count", &preview.duplicates.to_string())],
                ));
            }
            panel = panel.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .flex_none()
                            .text_color(theme.success),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme.success)
                            .whitespace_normal()
                            .child(summary),
                    ),
            );
            if preview.overflow > 0 {
                panel = panel.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .flex_none()
                                .text_color(theme.warning),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(theme.warning)
                                .whitespace_normal()
                                .child(fmt(
                                    lang,
                                    "downloads.overflow",
                                    &[
                                        ("limit", &MAX_BATCH_ITEMS.to_string()),
                                        ("count", &preview.overflow.to_string()),
                                    ],
                                )),
                        ),
                );
            }
        }

        if !preview.invalid.is_empty() {
            let mut details = v_flex()
                .flex_1()
                .min_w_0()
                .gap(rems(0.125))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.warning)
                        .whitespace_normal()
                        .child(fmt(
                            lang,
                            "downloads.invalid",
                            &[("items", &preview.invalid.join(", "))],
                        )),
                );
            if preview.invalid_overflow > 0 {
                details = details.child(muted(
                    theme,
                    fmt(
                        lang,
                        "downloads.invalid_more",
                        &[("count", &preview.invalid_overflow.to_string())],
                    ),
                ));
            }
            panel = panel.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .flex_none()
                            .text_color(theme.warning),
                    )
                    .child(details),
            );
        }

        if let Some(notice) = &self.downloads.notice {
            panel = panel.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::Info)
                            .flex_none()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(notice.text(lang)),
                    ),
            );
        }

        panel.child(
            h_flex()
                .w_full()
                .gap_3()
                .items_center()
                .flex_wrap()
                .child(
                    Button::new("downloads-submit")
                        .primary()
                        .icon(IconName::ArrowDown)
                        .label(t(lang, "downloads.submit"))
                        .disabled(preview.valid_count == 0)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_downloads(window, cx)
                        })),
                ),
        )
        .into_any_element()
    }

    fn render_download_queue(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let online = self.snapshot.daemon_running;
        let items = &self.downloads.items;
        let stats = DownloadStats::from_items(items);
        let mut body = v_flex().w_full().gap(rems(0.75));

        if online {
            if let Some(error) = &self.downloads.poll_error {
                body = body.child(
                    Alert::warning(
                        "downloads-poll-error",
                        fmt(lang, "downloads.queue.poll_error", &[("error", error)]),
                    )
                    .into_any_element(),
                );
            }
            if let Some(error) = &self.downloads.action_error {
                body = body.child(
                    Alert::error(
                        "downloads-action-error",
                        fmt(lang, "downloads.queue.action_error", &[("error", error)]),
                    )
                    .into_any_element(),
                );
            }
        }

        if items.is_empty() {
            body = body.child(muted(theme, t(lang, "downloads.queue.empty")));
            return card(theme)
                .child(card_title(
                    theme,
                    IconName::Inbox,
                    t(lang, "downloads.queue.title"),
                ))
                .child(body)
                .into_any_element();
        }

        let mut parts = vec![fmt(
            lang,
            "downloads.queue.completed_count",
            &[
                ("completed", &stats.completed.to_string()),
                ("total", &stats.total.to_string()),
            ],
        )];
        if stats.active > 0 {
            parts.push(fmt(
                lang,
                "downloads.queue.active_count",
                &[("count", &stats.active.to_string())],
            ));
        }
        if stats.pending > 0 {
            parts.push(fmt(
                lang,
                "downloads.queue.pending_count",
                &[("count", &stats.pending.to_string())],
            ));
        }
        if stats.failed > 0 {
            parts.push(fmt(
                lang,
                "downloads.queue.failed_count",
                &[("count", &stats.failed.to_string())],
            ));
        }
        if stats.cancelled > 0 {
            parts.push(fmt(
                lang,
                "downloads.queue.cancelled_count",
                &[("count", &stats.cancelled.to_string())],
            ));
        }
        let summary = parts.join(" · ");
        body = body.child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .flex_wrap()
                .when(stats.active > 0, |this| {
                    this.child(Spinner::new().small().color(theme.primary))
                })
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(summary),
                ),
        );
        let overall_label = fmt(
            lang,
            "downloads.queue.overall_label",
            &[
                ("completed", &stats.completed.to_string()),
                ("total", &stats.total.to_string()),
            ],
        );
        body = body.child(
            Progress::new("downloads-overall-progress")
                .value(stats.overall_progress(items))
                .color(theme.primary)
                .w_full()
                .accessibility_label(overall_label),
        );

        let rows: Vec<AnyElement> = items
            .iter()
            .map(|item| self.render_download_row(theme, item, cx))
            .collect();
        body = body.child(
            div()
                .id("downloads-queue-list")
                .w_full()
                .max_h(rems(22.0))
                .overflow_y_scroll()
                .child(v_flex().w_full().gap(rems(0.5)).children(rows)),
        );

        let show_retry = online && stats.failed > 0;
        let show_clear = stats.has_finished();
        if show_retry || show_clear {
            let mut actions = h_flex().w_full().gap_2().items_center().flex_wrap();
            if show_retry {
                actions = actions.child(
                    Button::new("downloads-retry-failed")
                        .outline()
                        .icon(IconName::RotateCw)
                        .label(t(lang, "downloads.queue.retry_failed"))
                        .on_click(cx.listener(|this, _, _, cx| this.retry_failed_downloads(cx))),
                );
            }
            if show_clear {
                actions = actions.child(
                    Button::new("downloads-clear-finished")
                        .ghost()
                        .icon(IconName::Delete)
                        .label(t(lang, "downloads.queue.clear_finished"))
                        .on_click(cx.listener(|this, _, _, cx| this.clear_finished_downloads(cx))),
                );
            }
            body = body.child(actions);
        }

        card(theme)
            .child(card_title(
                theme,
                IconName::Inbox,
                t(lang, "downloads.queue.title"),
            ))
            .child(body)
            .into_any_element()
    }

    fn render_download_row(
        &self,
        theme: &Theme,
        item: &DownloadItem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = self.lang;
        let online = self.snapshot.daemon_running;
        let cancelling = item.cancel_requested
            && matches!(
                item.phase,
                DownloadPhase::Queued | DownloadPhase::Starting | DownloadPhase::Running
            );
        let (phase_key, tone, icon, icon_color) = if cancelling {
            (
                "downloads.phase.cancelling",
                Tone::Warning,
                IconName::LoaderCircle,
                theme.warning,
            )
        } else {
            match item.phase {
                DownloadPhase::Pending => (
                    "downloads.phase.queued",
                    Tone::Neutral,
                    IconName::Inbox,
                    theme.muted_foreground,
                ),
                DownloadPhase::Launching | DownloadPhase::Queued | DownloadPhase::Starting => (
                    "downloads.phase.starting",
                    Tone::Info,
                    IconName::LoaderCircle,
                    theme.info,
                ),
                DownloadPhase::Running => (
                    "downloads.phase.running",
                    Tone::Info,
                    IconName::ArrowDown,
                    theme.info,
                ),
                DownloadPhase::Completed => (
                    "downloads.phase.completed",
                    Tone::Success,
                    IconName::CircleCheck,
                    theme.success,
                ),
                DownloadPhase::Failed => (
                    "downloads.phase.failed",
                    Tone::Danger,
                    IconName::CircleAlert,
                    theme.danger,
                ),
                DownloadPhase::Cancelled => (
                    "downloads.phase.cancelled",
                    Tone::Neutral,
                    IconName::Ban,
                    theme.muted_foreground,
                ),
            }
        };

        let mut detail: Option<String> = None;
        let mut detail_color = theme.muted_foreground;
        match item.phase {
            DownloadPhase::Starting | DownloadPhase::Running => {
                let mut line = String::new();
                if let Some(progress) = item.progress {
                    line.push_str(&format!("{}%", logic::clamp_progress(progress).round() as i32));
                }
                if !item.status_text.is_empty() {
                    if !line.is_empty() {
                        line.push_str(" · ");
                    }
                    line.push_str(&item.status_text);
                }
                if !line.is_empty() {
                    detail = Some(line);
                }
            }
            DownloadPhase::Failed => {
                let line = match &item.error {
                    Some(DownloadError::Interrupted) => {
                        t(lang, "downloads.error.interrupted").to_string()
                    }
                    Some(DownloadError::Rejected(error)) => {
                        fmt(lang, "downloads.error.rejected", &[("error", error)])
                    }
                    None if !item.status_text.is_empty()
                        && !item.status_text.eq_ignore_ascii_case("Failed") =>
                    {
                        item.status_text.clone()
                    }
                    None => t(lang, "downloads.error.daemon_failed").to_string(),
                };
                detail = Some(line);
                detail_color = theme.danger;
            }
            _ => {}
        }

        let mut info = v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(0.25))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(Icon::new(icon).text_color(icon_color))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(item.id.clone()),
                    )
                    .child(tag(tone, t(lang, phase_key)))
                    .when_some(
                        item.account
                            .as_deref()
                            .filter(|account| !account.trim().is_empty()),
                        |this, account| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(fmt(
                                        lang,
                                        "downloads.account",
                                        &[("account", account)],
                                    )),
                            )
                        },
                    ),
            );
        if let Some(detail) = detail {
            info = info.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(detail_color)
                    .whitespace_normal()
                    .child(detail),
            );
        }

        let mut top = h_flex()
            .w_full()
            .gap_3()
            .items_start()
            .child(info);

        let action: Option<AnyElement> = match item.phase {
            DownloadPhase::Pending => {
                let id = item.id.clone();
                Some(
                    Button::new(format!("downloads-cancel-{}", item.id))
                        .small()
                        .ghost()
                        .icon(IconName::CircleX)
                        .label(t(lang, "downloads.action.cancel"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.cancel_download(&id, cx)
                        }))
                        .into_any_element(),
                )
            }
            DownloadPhase::Launching => Some(
                Button::new(format!("downloads-cancel-{}", item.id))
                    .small()
                    .ghost()
                    .icon(IconName::CircleX)
                    .label(t(lang, "downloads.action.cancel"))
                    .loading(true)
                    .disabled(true)
                    .into_any_element(),
            ),
            DownloadPhase::Queued | DownloadPhase::Starting | DownloadPhase::Running => {
                let id = item.id.clone();
                let button = Button::new(format!("downloads-cancel-{}", item.id))
                    .small()
                    .ghost()
                    .icon(IconName::CircleX)
                    .label(t(lang, "downloads.action.cancel"))
                    .loading(item.cancel_requested)
                    .disabled(item.cancel_requested);
                Some(if item.cancel_requested {
                    button.into_any_element()
                } else {
                    button
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.cancel_download(&id, cx)
                        }))
                        .into_any_element()
                })
            }
            DownloadPhase::Failed | DownloadPhase::Cancelled if online => {
                let id = item.id.clone();
                Some(
                    Button::new(format!("downloads-retry-{}", item.id))
                        .small()
                        .outline()
                        .icon(IconName::RotateCw)
                        .label(t(lang, "downloads.action.retry"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.retry_download(&id, cx)
                        }))
                        .into_any_element(),
                )
            }
            _ => None,
        };
        if let Some(action) = action {
            top = top.child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .child(action),
            );
        }
        let mut row = soft_box(theme).child(top);

        if matches!(item.phase, DownloadPhase::Starting | DownloadPhase::Running) {
            let progress = logic::clamp_progress(item.progress.unwrap_or(0.0));
            let label = fmt(
                lang,
                "downloads.item.progress_label",
                &[("progress", &format!("{}", progress.round() as i32))],
            );
            row = row.child(
                Progress::new(("downloads-item-progress", item.element_key()))
                    .value(progress)
                    .color(theme.primary)
                    .w_full()
                    .accessibility_label(label),
            );
        }

        row.into_any_element()
    }
}

// ── Overview ─────────────────────────────────────────────────────────────────────────────────

impl Launcher {
    pub(crate) fn render_overview(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        if !self.initialized {
            return v_flex()
                .w_full()
                .items_center()
                .gap_3()
                .py(rems(3.0))
                .child(Spinner::new().large().color(theme.primary))
                .child(muted(theme, t(lang, "common.loading")))
                .into_any_element();
        }

        let state = self.action_state();
        let mut root = v_flex().w_full().gap(rems(1.0));
        root = root.child(self.render_hero(theme, cx, state));

        if let Some(error) = &self.action_error {
            root = root.child(
                Alert::error("overview-action-error", error.text(lang)).into_any_element(),
            );
        }
        if let Some(error) = self.we_error_text() {
            root = root.child(Alert::warning("overview-we-error", error).into_any_element());
        }
        if !self.snapshot.patch.issues.is_empty() {
            root = root.child(self.render_mismatches(theme));
        }
        root = root.child(self.render_we_card(theme, cx));
        if let Some(alert) = self.compatibility_alert() {
            root = root.child(alert);
        }
        root = root.child(self.render_status_card(theme));
        root = root.child(self.render_runtime_card(theme, cx));
        root.into_any_element()
    }

    fn render_hero(&self, theme: &Theme, cx: &mut Context<Self>, state: logic::ActionState) -> AnyElement {
        let lang = self.lang;
        let we_known = self.snapshot.patch.we_dir.is_some();
        let needs_fix = state.primary == PrimaryAction::Fix;

        let (title_key, body_key) = match state.hero {
            HeroStatus::Active => ("overview.hero_active.title", "overview.hero_active.body"),
            HeroStatus::ActionRequired => {
                if !we_known {
                    ("overview.hero_locate.title", "overview.hero_locate.body")
                } else if needs_fix {
                    ("overview.hero_repair.title", "overview.hero_repair.body")
                } else {
                    ("overview.hero_disabled.title", "overview.hero_disabled.body")
                }
            }
            HeroStatus::Disabled => ("overview.hero_disabled.title", "overview.hero_disabled.body"),
        };
        let accent = match state.hero {
            HeroStatus::Active => theme.success,
            HeroStatus::Disabled => theme.muted_foreground,
            HeroStatus::ActionRequired => theme.warning,
        };

        let busy = self.action_busy.is_some();
        let enable_busy = self.action_busy == Some(ActionKind::Enable);
        let fix_busy = self.action_busy == Some(ActionKind::Fix);
        let disable_busy = self.action_busy == Some(ActionKind::Disable);
        let busy_step = self
            .action_step
            .map(|step| step.key())
            .unwrap_or("overview.step.preparing");
        // While an action runs, the button that started it shows the current step as its label
        // (with its existing loading spinner) instead of a separate status line.
        let label_for = |active: bool, key: &'static str| -> String {
            if active {
                t(lang, busy_step).to_string()
            } else {
                t(lang, key).to_string()
            }
        };
        let action_state = self.action_state();

        let primary: AnyElement = match action_state.primary {
            PrimaryAction::Locate => Button::new("overview-primary-locate")
                .primary()
                .icon(IconName::FolderOpen)
                .label(t(lang, "overview.primary.locate"))
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)))
                .into_any_element(),
            PrimaryAction::Enable => Button::new("overview-primary-enable")
                .primary()
                .icon(IconName::Play)
                .label(label_for(enable_busy, "overview.primary.enable"))
                .loading(enable_busy)
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.start_action(ActionKind::Enable, cx)))
                .into_any_element(),
            PrimaryAction::Fix => Button::new("overview-primary-fix")
                .primary()
                .icon(IconName::RefreshCw)
                .label(label_for(fix_busy, "overview.primary.fix"))
                .loading(fix_busy)
                .disabled(busy || !action_state.primary_enabled)
                .on_click(cx.listener(|this, _, _, cx| this.start_action(ActionKind::Fix, cx)))
                .into_any_element(),
            PrimaryAction::Disable => Button::new("overview-primary-disable")
                .danger()
                .icon(IconName::Square)
                .label(label_for(disable_busy, "overview.primary.disable"))
                .loading(disable_busy)
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.start_action(ActionKind::Disable, cx)))
                .into_any_element(),
        };

        let mut actions = h_flex().gap_2().items_center().flex_wrap().child(primary);
        if action_state.secondary_disable && action_state.primary != PrimaryAction::Disable {
            actions = actions.child(
                Button::new("overview-secondary-disable")
                    .ghost()
                    .icon(IconName::Square)
                    .label(label_for(disable_busy, "overview.secondary.disable"))
                    .loading(disable_busy)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.start_action(ActionKind::Disable, cx))),
            );
        }
        if we_known {
            actions = actions.child(
                Button::new("overview-open-we")
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .label(t(lang, "overview.open_we"))
                    .disabled(busy || self.open_we_busy)
                    .on_click(cx.listener(|this, _, _, cx| this.open_we(cx))),
            );
        }

        let hero = v_flex()
            .w_full()
            .gap(rems(0.75))
            .p(rems(1.5))
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        div()
                            .size(rems(2.75))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(accent.opacity(0.14))
                            .child(
                                Icon::new(match state.hero {
                                    HeroStatus::Active => IconName::CircleCheck,
                                    HeroStatus::Disabled => IconName::Info,
                                    HeroStatus::ActionRequired => IconName::TriangleAlert,
                                })
                                .text_color(accent),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(rems(0.25))
                            .child(
                                div()
                                    .text_size(rems(1.25))
                                    .font_semibold()
                                    .child(t(lang, title_key)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .whitespace_normal()
                                    .child(t(lang, body_key)),
                            ),
                    ),
            )
            .child(actions);

        hero.into_any_element()
    }

    fn render_mismatches(&self, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let patch = &self.snapshot.patch;
        let mut body = v_flex().w_full().gap(rems(0.625));
        if !patch.repairable {
            body = body.child(
                Alert::warning("mismatch-not-repairable", t(lang, "overview.mismatch.not_repairable"))
                    .into_any_element(),
            );
        }
        for (index, issue) in patch.issues.iter().enumerate() {
            body = body.child(issue_row(theme, lang, issue, index));
        }
        card(theme)
            .child(card_title(theme, IconName::TriangleAlert, t(lang, "overview.mismatch.title")))
            .child(muted(theme, t(lang, "overview.mismatch.desc")))
            .child(body)
            .into_any_element()
    }

    fn render_we_card(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let patch = &self.snapshot.patch;
        let busy = self.action_busy.is_some();
        let mut body = v_flex().w_full().gap(rems(0.625));
        match &patch.we_dir {
            Some(dir) => {
                body = body
                    .child(kv_row(theme, t(lang, "overview.we.path"), dir.display().to_string()))
                    .child(kv_row(
                        theme,
                        t(lang, "overview.we.version"),
                        patch
                            .we_version
                            .clone()
                            .unwrap_or_else(|| t(lang, "status.unknown").to_string()),
                    ));
            }
            None => {
                body = body.child(
                    Alert::warning("we-not-found", t(lang, "overview.we.not_found")).into_any_element(),
                );
            }
        }
        body = body.child(
            h_flex()
                .gap_2()
                .mt(rems(0.25))
                .child(
                    Button::new("we-change-folder")
                        .outline()
                        .icon(IconName::FolderOpen)
                        .label(t(lang, "overview.we.change"))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                )
                .child(
                    Button::new("we-detect")
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .label(t(lang, "overview.we.detect"))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.detect_we(cx))),
                ),
        );
        card(theme)
            .child(card_title(theme, IconName::FolderOpen, t(lang, "overview.we.title")))
            .child(body)
            .into_any_element()
    }

    fn compatibility_alert(&self) -> Option<AnyElement> {
        let lang = self.lang;
        let patch = &self.snapshot.patch;
        patch.we_dir.as_ref()?;
        let title = t(lang, "overview.we.compat_title");
        match &patch.compatibility {
            CompatView::Older { detected, expected } => Some(
                Alert::warning(
                    "we-compat",
                    fmt(
                        lang,
                        "overview.we.older",
                        &[("detected", detected), ("expected", expected)],
                    ),
                )
                .title(title)
                .into_any_element(),
            ),
            CompatView::Newer { detected, expected } => Some(
                Alert::warning(
                    "we-compat",
                    fmt(
                        lang,
                        "overview.we.newer",
                        &[("detected", detected), ("expected", expected)],
                    ),
                )
                .title(title)
                .into_any_element(),
            ),
            CompatView::Unknown => Some(
                Alert::info("we-compat", t(lang, "overview.we.unknown"))
                    .title(title)
                    .into_any_element(),
            ),
            CompatView::Supported => None,
        }
    }

    fn render_status_card(&self, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let snapshot = &self.snapshot;

        let daemon_tag = if snapshot.daemon_running {
            tag(Tone::Success, t(lang, "status.running"))
        } else {
            tag(Tone::Neutral, t(lang, "status.stopped"))
        };
        let (autostart_tag, autostart_detail) = match &snapshot.autostart {
            AutostartView::Missing => (tag(Tone::Neutral, t(lang, "status.missing")), None),
            AutostartView::Current => (tag(Tone::Success, t(lang, "status.current")), None),
            AutostartView::Stale(value) => (
                tag(Tone::Warning, t(lang, "status.stale")),
                Some(fmt(
                    lang,
                    "overview.status.autostart_stale_detail",
                    &[("value", &logic::short_text(value, 64))],
                )),
            ),
            AutostartView::Error(error) => (
                tag(Tone::Danger, t(lang, "status.error")),
                Some(fmt(lang, "overview.status.autostart_error", &[("error", error)])),
            ),
        };
        let patch_tag = match snapshot.patch.state {
            PatchStateView::Installed => tag(Tone::Success, t(lang, "status.installed")),
            PatchStateView::NotInstalled => tag(Tone::Neutral, t(lang, "status.not_installed")),
            PatchStateView::RepairRequired => tag(Tone::Warning, t(lang, "status.repair_required")),
        };

        card(theme)
            .child(card_title(theme, IconName::Info, t(lang, "overview.status.title")))
            .child(
                v_flex()
                    .w_full()
                    .gap(rems(0.5))
                    .child(status_row(
                        theme,
                        t(lang, "overview.status.daemon"),
                        daemon_tag,
                        None,
                    ))
                    .child(status_row(
                        theme,
                        t(lang, "overview.status.autostart"),
                        autostart_tag,
                        autostart_detail,
                    ))
                    .child(status_row(
                        theme,
                        t(lang, "overview.status.patch"),
                        patch_tag,
                        None,
                    )),
            )
            .into_any_element()
    }

    /// Runtime components card on Overview, styled like the Service status card above it.
    /// Refreshed by the same settings snapshot poll while Overview is visible.
    fn render_runtime_card(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let title = card_title(theme, IconName::HardDrive, t(lang, "overview.runtime.title"));
        let mut body = v_flex().w_full().gap(rems(0.5));

        if !self.snapshot.daemon_running {
            return card(theme)
                .child(title)
                .child(muted(theme, t(lang, "overview.runtime.offline")))
                .into_any_element();
        }

        let Some(settings) = &self.settings else {
            return card(theme)
                .child(title)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .py(rems(0.25))
                        .child(Spinner::new().small().color(theme.primary))
                        .child(muted(theme, t(lang, "common.loading"))),
                )
                .into_any_element();
        };

        let busy_all = self.settings_busy.is_some();
        if let Some(error) = &self.settings_error {
            body = body.child(
                Alert::error(
                    "overview-runtime-action-error",
                    fmt(lang, "settings.action_error", &[("error", error)]),
                )
                .into_any_element(),
            );
        }

        let plugins = match &settings.plugins {
            Err(error) => {
                body = body
                    .child(
                        Alert::error(
                            "runtime-load-error",
                            fmt(lang, "overview.runtime.load_failed", &[("error", error)]),
                        )
                        .into_any_element(),
                    )
                    .child(
                        Button::new("runtime-retry-status")
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .label(t(lang, "common.retry"))
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_settings_async(cx))),
                    );
                return card(theme).child(title).child(body).into_any_element();
            }
            Ok(plugins) => plugins,
        };

        let dotnet = &settings.dotnet;
        let dotnet_ready = plugins.dotnet_ready || matches!(dotnet, Ok(status) if status.ready());
        let dotnet_busy = matches!(dotnet, Ok(status) if status.busy());
        let dotnet_failed = matches!(dotnet, Ok(status) if status.phase == "error");
        let plugin_downloading = plugins.is_downloading;
        let downloading = plugin_downloading || dotnet_busy;
        let current = plugins.current_plugin.trim();
        let depot_downloading = plugin_downloading
            && (current.is_empty() || current.eq_ignore_ascii_case("DepotDownloaderMod"));
        let repkg_downloading = plugin_downloading && current.eq_ignore_ascii_case("RePKG");
        let dotnet_downloading =
            dotnet_busy || (plugin_downloading && current.eq_ignore_ascii_case(".NET Runtime"));

        let component_tag = |ready: bool, downloading_now: bool| -> Tag {
            if ready {
                tag(Tone::Success, t(lang, "status.ready"))
            } else if downloading_now {
                tag(Tone::Info, t(lang, "status.downloading"))
            } else {
                tag(Tone::Warning, t(lang, "status.component_missing"))
            }
        };

        body = body
            .child(status_row(
                theme,
                t(lang, "overview.runtime.depot"),
                component_tag(plugins.depot_downloader_ready, depot_downloading),
                None,
            ))
            .child(status_row(
                theme,
                t(lang, "overview.runtime.repkg"),
                component_tag(plugins.repkg_ready, repkg_downloading),
                None,
            ))
            .child(status_row(
                theme,
                t(lang, "overview.runtime.dotnet"),
                component_tag(dotnet_ready, dotnet_downloading),
                None,
            ));

        if downloading {
            let (progress, message) = if dotnet_busy {
                match dotnet {
                    Ok(status) => (
                        status.progress.unwrap_or(0.0),
                        if status.message.trim().is_empty() {
                            plugins.message.clone()
                        } else {
                            status.message.clone()
                        },
                    ),
                    Err(_) => (plugins.progress, plugins.message.clone()),
                }
            } else {
                (plugins.progress, plugins.message.clone())
            };
            let mut progress_box = v_flex()
                .w_full()
                .gap(rems(0.375))
                .child(
                    Progress::new("runtime-progress")
                        .value(logic::clamp_progress(progress))
                        .color(theme.primary)
                        .w_full(),
                );
            if !message.trim().is_empty() {
                progress_box = progress_box.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(message),
                );
            }
            body = body.child(progress_box);
        }
        if let Some(error) = &plugins.error {
            body = body.child(
                Alert::error(
                    "runtime-error",
                    fmt(lang, "overview.runtime.error", &[("error", error)]),
                )
                .into_any_element(),
            );
        }
        if !(plugins.ready && dotnet_ready) {
            let retry = plugins.error.is_some() || dotnet_failed || downloading;
            let button = Button::new("runtime-ensure")
                .outline()
                .icon(IconName::RefreshCw)
                .label(t(
                    lang,
                    if retry {
                        "overview.runtime.retry"
                    } else {
                        "overview.runtime.install"
                    },
                ))
                .loading(self.settings_busy == Some(SettingsBusy::Components))
                .disabled(busy_all || downloading)
                .on_click(cx.listener(|this, _, _, cx| this.ensure_components(cx)));
            body = body.child(h_flex().gap_2().child(button));
        }

        card(theme).child(title).child(body).into_any_element()
    }
}

fn issue_row(theme: &Theme, lang: Lang, issue: &IssueView, index: usize) -> AnyElement {
    let mut text = v_flex()
        .flex_1()
        .min_w_0()
        .gap(rems(0.125))
        .child(div().text_sm().whitespace_normal().child(t(lang, issue.code.key())));
    if let Some(detail) = &issue.detail {
        if !detail.trim().is_empty() {
            text = text.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_normal()
                    .child(detail.clone()),
            );
        }
    }
    h_flex()
        .id(("issue-row", index))
        .w_full()
        .gap_2()
        .items_start()
        .child(
            Icon::new(IconName::CircleAlert)
                .text_color(theme.warning)
                .mt(rems(0.125)),
        )
        .child(text)
        .into_any_element()
}

// ── Settings ─────────────────────────────────────────────────────────────────────────────────

impl Launcher {
    pub(crate) fn render_settings(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let mut root = v_flex().w_full().gap(rems(1.0));
        root = root.child(self.render_appearance_card(theme, cx));
        root = root.child(self.render_language_card(theme, cx));
        root = root.child(self.render_update_settings_card(theme, cx));

        if !self.snapshot.daemon_running {
            // The daemon-off notice is informational: there is no Enable shortcut here (enabling
            // lives on Overview). Only an unknown WE folder still offers the Overview shortcut.
            let shortcut: Option<AnyElement> = if self.we_dir.is_none() {
                Some(
                    Button::new("settings-overview")
                        .primary()
                        .icon(IconName::FolderOpen)
                        .label(t(lang, "settings.daemon_off.overview"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_page(Page::Overview, cx)))
                        .into_any_element(),
                )
            } else {
                None
            };
            let mut off = card(theme)
                .child(card_title(
                    theme,
                    IconName::Info,
                    t(lang, "settings.daemon_off.title"),
                ))
                .child(muted(theme, t(lang, "settings.daemon_off.body")));
            if let Some(shortcut) = shortcut {
                off = off.child(h_flex().gap_2().items_center().child(shortcut));
            }
            if let Some(error) = &self.action_error {
                off = off.child(Alert::error("settings-action-error", error.text(lang)).into_any_element());
            }
            root = root.child(off);
            return root.into_any_element();
        }

        if let Some(error) = &self.settings_error {
            root = root.child(
                Alert::error(
                    "settings-action-error",
                    fmt(lang, "settings.action_error", &[("error", error)]),
                )
                .into_any_element(),
            );
        }

        match &self.settings {
            None => {
                root = root.child(
                    h_flex()
                        .w_full()
                        .justify_center()
                        .gap_2()
                        .py(rems(2.0))
                        .child(Spinner::new().color(theme.primary))
                        .child(muted(theme, t(lang, "settings.loading"))),
                );
            }
            Some(settings) => {
                root = root.child(self.render_steam_card(theme, cx, settings));
                root = root.child(self.render_accounts_card(theme, cx, settings));
            }
        }
        root.into_any_element()
    }

    fn render_language_card(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let mut buttons = h_flex().gap_2();
        for candidate in Lang::ALL {
            let selected = candidate == lang;
            let button = if selected {
                Button::new(lang_button_id(candidate)).small().primary()
            } else {
                Button::new(lang_button_id(candidate)).small().ghost()
            };
            buttons = buttons.child(
                button
                    .label(candidate.native_name())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_language(candidate, window, cx)
                    })),
            );
        }
        card(theme)
            .child(card_title(theme, IconName::Globe, t(lang, "settings.language.title")))
            .child(muted(theme, t(lang, "settings.language.desc")))
            .child(buttons)
            .into_any_element()
    }

    fn render_appearance_card(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let options = [
            (ThemePreference::System, "settings.theme.system", "theme-system"),
            (ThemePreference::Dark, "settings.theme.dark", "theme-dark"),
            (ThemePreference::Light, "settings.theme.light", "theme-light"),
        ];
        let mut buttons = h_flex().gap_2().flex_wrap();
        for (preference, label_key, id) in options {
            let selected = self.config.theme == preference;
            let button = if selected {
                Button::new(id).small().primary()
            } else {
                Button::new(id).small().ghost()
            };
            buttons = buttons.child(button.label(t(lang, label_key)).on_click(
                cx.listener(move |this, _, window, cx| this.set_theme(preference, window, cx)),
            ));
        }
        card(theme)
            .child(card_title(
                theme,
                IconName::Palette,
                t(lang, "settings.appearance.title"),
            ))
            .child(muted(theme, t(lang, "settings.appearance.desc")))
            .child(buttons)
            .into_any_element()
    }

    fn render_update_settings_card(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let auto_check = self.config.check_updates_on_startup;
        let check_switch = Switch::new("settings-auto-check")
            .checked(auto_check)
            .on_click(
                cx.listener(|this, checked: &bool, _, cx| this.set_auto_update_checks(*checked, cx)),
            );

        card(theme)
            .child(card_title(
                theme,
                IconName::Bell,
                t(lang, "settings.updates.title"),
            ))
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_start()
                    .gap_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(rems(0.125))
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(t(lang, "settings.updates.auto_check.title")),
                            )
                            .child(muted(theme, t(lang, "settings.updates.auto_check.desc"))),
                    )
                    .child(check_switch),
            )
            .into_any_element()
    }

    fn render_steam_card(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
        settings: &SettingsSnapshot,
    ) -> AnyElement {
        let lang = self.lang;
        let busy_all = self.settings_busy.is_some();
        let mut body = v_flex().w_full().gap(rems(0.75));
        match &settings.auth {
            Err(error) => {
                body = body.child(
                    Alert::error(
                        "steam-load-error",
                        fmt(lang, "settings.steam.load_failed", &[("error", error)]),
                    )
                    .into_any_element(),
                );
                body = body.child(
                    Button::new("steam-retry")
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .label(t(lang, "common.retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_settings_async(cx))),
                );
            }
            Ok(auth) if auth.logged_in => {
                body = body.child(self.signed_in_box(theme, cx, auth, busy_all));
            }
            Ok(_) => {
                body = body.child(
                    soft_box(theme).child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(
                                h_flex()
                                    .gap_3()
                                    .items_center()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .size(rems(2.25))
                                            .flex_none()
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .bg(theme.danger.opacity(0.14))
                                            .child(
                                                Icon::new(IconName::CircleX).text_color(theme.danger),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t(lang, "settings.steam.not_signed_in")),
                                    ),
                            )
                            .child(
                                Button::new("steam-sign-in")
                                    .primary()
                                    .icon(IconName::ArrowRight)
                                    .label(t(lang, "common.sign_in"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_signin(window, cx)
                                    })),
                            ),
                    ),
                );
            }
        }
        card(theme)
            .child(card_title(theme, IconName::CircleUser, t(lang, "settings.steam.title")))
            .child(muted(theme, t(lang, "settings.steam.desc")))
            .child(body)
            .into_any_element()
    }

    fn signed_in_box(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
        auth: &AuthStatus,
        busy_all: bool,
    ) -> AnyElement {
        let lang = self.lang;
        let name = auth
            .display_name()
            .unwrap_or_else(|| t(lang, "auth.account_fallback").to_string());
        let is_persona = auth
            .persona_name
            .as_deref()
            .map(|name| !name.trim().is_empty())
            .unwrap_or(false);
        let mut details = v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(0.25))
            .child(div().text_sm().font_semibold().child(name));
        if is_persona {
            if let Some(steamid) = &auth.steamid {
                details = details.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{}: {steamid}", t(lang, "settings.steam.steamid"))),
                );
            }
        }
        soft_box(theme)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex().gap_3().items_start().child(
                            div()
                                .size(rems(2.25))
                                .flex_none()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(theme.success.opacity(0.14))
                                .child(Icon::new(IconName::CircleCheck).text_color(theme.success)),
                        ).child(details),
                    )
                    .child(
                        Button::new("steam-sign-out")
                            .outline()
                            .icon(IconName::ArrowLeft)
                            .label(t(lang, "common.sign_out"))
                            .loading(self.settings_busy == Some(SettingsBusy::Logout))
                            .disabled(busy_all)
                            .on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_accounts_card(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
        settings: &SettingsSnapshot,
    ) -> AnyElement {
        let lang = self.lang;
        let busy_all = self.settings_busy.is_some();
        let mut body = v_flex().w_full().gap(rems(0.75));
        match &settings.accounts {
            Err(error) => {
                body = body.child(
                    Alert::error(
                        "accounts-load-error",
                        fmt(lang, "settings.accounts.load_failed", &[("error", error)]),
                    )
                    .into_any_element(),
                );
                body = body.child(
                    Button::new("accounts-retry")
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .label(t(lang, "common.retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_settings_async(cx))),
                );
            }
            Ok(data) => {
                body = body.child(self.accounts_list(theme, cx, data, busy_all));
            }
        }
        let add_button = Button::new("accounts-add")
            .outline()
            .icon(IconName::Plus)
            .label(t(lang, "settings.accounts.add"))
            .disabled(busy_all || settings.accounts.is_err())
            .on_click(cx.listener(|this, _, window, cx| this.open_add_account(window, cx)));
        card(theme)
            .child(card_title(theme, IconName::User, t(lang, "settings.accounts.title")))
            .child(muted(theme, t(lang, "settings.accounts.desc")))
            .child(body)
            .child(h_flex().gap_2().child(add_button))
            .into_any_element()
    }

    fn accounts_list(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
        data: &AccountsData,
        busy_all: bool,
    ) -> AnyElement {
        let lang = self.lang;
        let mut list = v_flex().w_full().gap(rems(0.5));
        for account in &data.accounts {
            let index = account.index;
            let username = account.username.clone();
            let is_auto = account.is_auto || account.username == "Auto";
            let selected = index == data.selected_index;
            let name = if is_auto {
                t(lang, "settings.accounts.auto").to_string()
            } else {
                account.username.clone()
            };

            let mut tags = h_flex().gap_2().items_center();
            if is_auto {
                tags = tags.child(tag(Tone::Neutral, t(lang, "settings.accounts.auto_desc")));
            } else {
                tags = tags.child(tag(Tone::Neutral, t(lang, "settings.accounts.custom")));
            }

            let select_area = h_flex()
                .id(format!("account-select-{index}"))
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .when(!busy_all, |this| this.cursor_pointer())
                .on_click(cx.listener(move |this, _, _, cx| this.select_account(index, cx)))
                .child(
                    Icon::new(if selected {
                        IconName::CircleCheck
                    } else {
                        IconName::CircleUser
                    })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    }),
                )
                .child(
                    div()
                        .text_sm()
                        .when(selected, |this| this.font_semibold())
                        .child(name),
                )
                .child(tags);

            let mut row = h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .gap_3()
                .px(rems(0.5))
                .py(rems(0.25))
                .rounded(theme.radius)
                .when(selected, |this| this.bg(theme.list_active))
                .hover(|style| {
                    if selected || busy_all {
                        style
                    } else {
                        style.bg(theme.list_hover)
                    }
                })
                .child(select_area);
            if account.is_custom && !is_auto {
                row = row.child(
                    Button::new(format!("account-remove-{}", account.username))
                        .ghost()
                        .icon(IconName::Delete)
                        .tooltip(t(lang, "common.remove"))
                        .disabled(busy_all)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_account(username.clone(), cx);
                        })),
                );
            }
            list = list.child(row);
        }
        if data.accounts.is_empty() {
            list = list.child(muted(theme, t(lang, "settings.loading")));
        }
        soft_box(theme).child(list).into_any_element()
    }

}

// ── Updates ──────────────────────────────────────────────────────────────────────────────────

impl Launcher {
    pub(crate) fn render_updates(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let info = self.update_info.as_ref();
        let checking = self.update_checking || matches!(info.map(|i| &i.status), Some(UpdateStatus::Checking));
        let downloading = matches!(info.map(|i| &i.status), Some(UpdateStatus::Downloading));
        let installing = matches!(info.map(|i| &i.status), Some(UpdateStatus::Installing));
        let current_version = info
            .map(|i| i.current_version.clone())
            .unwrap_or_else(|| self.env.version.clone());
        let latest_version = info
            .and_then(|i| i.latest_version.clone())
            .unwrap_or_else(|| "—".to_string());
        let daemon_off = !self.snapshot.daemon_running && !self.env.mock_update;

        let mut content = v_flex().w_full().gap(rems(0.875));

        // Versions row.
        content = content.child(
            h_flex()
                .w_full()
                .gap_6()
                .child(
                    v_flex()
                        .gap(rems(0.125))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(t(lang, "updates.current")))
                        .child(div().text_base().font_semibold().child(format!("v{current_version}"))),
                )
                .child(
                    v_flex()
                        .gap(rems(0.125))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(t(lang, "updates.latest")))
                        .child(div().text_base().font_semibold().child(if latest_version == "—" { latest_version.clone() } else { format!("v{latest_version}") })),
                ),
        );

        // Release checks are performed by the daemon; with it stopped only a cached result can be
        // shown and no new check can run (mock mode checks locally and is exempt).
        if daemon_off {
            content = content.child(
                Alert::info("updates-daemon-required", t(lang, "updates.daemon_required"))
                    .into_any_element(),
            );
        }

        if let Some(error) = &self.update_ui_error {
            // While the daemon is stopped the notice above already explains the requirement; avoid
            // showing the same sentence twice if a check raced with the service stopping.
            let duplicate_notice = daemon_off
                && matches!(error, UpdateUiError::Key("updates.daemon_required"));
            if !duplicate_notice {
                content = content.child(
                    Alert::error("update-error", error.text(lang)).into_any_element(),
                );
            }
        }
        if let Some(key) = self.update_ui_notice {
            content = content
                .child(Alert::warning("update-notice", t(lang, key)).into_any_element());
        }

        // An in-flight check is carried by the Check button itself (label + spinner), so no
        // separate status row is rendered and stale info from the previous result stays hidden.
        if !checking {
            if let Some(info) = info {
                match &info.status {
                    UpdateStatus::Downloading => {
                        let progress = logic::clamp_progress(info.progress);
                        content = content.child(
                            v_flex()
                                .w_full()
                                .gap(rems(0.5))
                                .child(
                                    Progress::new("update-progress")
                                        .value(progress)
                                        .color(theme.primary)
                                        .w_full(),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child(fmt(
                                            lang,
                                            "updates.downloading",
                                            &[("progress", &format!("{}", progress.round() as i32))],
                                        )),
                                ),
                        );
                    }
                    UpdateStatus::ReadyToInstall => {
                        // The download is complete and the install follows automatically; this
                        // state is only visible while another launcher action (Enable / Fix /
                        // Disable) is still finishing.
                        content = content.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Spinner::new().small().color(theme.primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child(t(lang, "updates.waiting_install")),
                                ),
                        );
                    }
                    UpdateStatus::Installing => {
                        content = content.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Spinner::new().small().color(theme.primary))
                                .child(div().text_sm().text_color(theme.muted_foreground).child(t(lang, "updates.installing"))),
                        );
                    }
                    UpdateStatus::Error => {
                        let error = info
                            .error
                            .clone()
                            .unwrap_or_else(|| t(lang, "common.error_generic").to_string());
                        content = content.child(
                            Alert::error(
                                "update-error-status",
                                fmt(lang, "updates.error", &[("error", &error)]),
                            )
                            .into_any_element(),
                        );
                    }
                    UpdateStatus::Checking => {}
                    UpdateStatus::Idle => {}
                }
            } else {
                content = content.child(muted(theme, t(lang, "updates.idle")));
            }
        }

        // Action buttons.
        let mut actions = h_flex().w_full().gap_2().items_center().flex_wrap();
        let staged = matches!(
            info.map(|i| i.status),
            Some(UpdateStatus::ReadyToInstall)
        );
        // Checks need the daemon (except mock mode), and a new check must not discard a staged
        // update or disturb a running download/install.
        let check_disabled = checking || self.update_polling || installing || daemon_off || staged;
        actions = actions.child(
            Button::new("update-check")
                .outline()
                .icon(IconName::RefreshCw)
                .label(if checking {
                    t(lang, "updates.checking")
                } else {
                    t(lang, "updates.check")
                })
                .loading(checking)
                .disabled(check_disabled)
                .on_click(cx.listener(|this, _, _, cx| this.check_updates_async(true, cx))),
        );
        if let Some(info) = info {
            if matches!(info.status, UpdateStatus::Idle | UpdateStatus::Error) && info.has_update {
                actions = actions.child(
                    Button::new("update-download")
                        .primary()
                        .icon(IconName::ArrowDown)
                        .label(t(lang, "updates.download"))
                        .loading(self.update_polling && downloading)
                        .disabled(self.update_polling || checking)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.start_download_update(window, cx)),
                        ),
                );
            }
            if let Some(url) = info.release_url.as_ref().filter(|url| !url.trim().is_empty()) {
                let url = url.clone();
                actions = actions.child(
                    Button::new("update-release-page")
                        .ghost()
                        .icon(IconName::ExternalLink)
                        .label(t(lang, "updates.release_page"))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
        content = content.child(actions);

        card(theme)
            .child(card_title(theme, IconName::RefreshCw, t(lang, "updates.card.title")))
            .child(muted(theme, t(lang, "updates.card.desc")))
            .child(content)
            .into_any_element()
    }
}

// ── Download confirmation dialog ─────────────────────────────────────────────────────────────

/// Content for the download confirmation dialog (title and footer buttons are provided by the
/// dialog host in `app.rs`). Shows the release/version transition, the compatibility warning that
/// precedes a download/installation, formatted release notes in a bounded scroll area and a
/// release-page link.
pub(crate) fn render_download_dialog(
    theme: &Theme,
    lang: Lang,
    info: &DownloadDialogInfo,
) -> AnyElement {
    let mut column = v_flex().w_full().gap(rems(0.75));

    let mut header = v_flex().w_full().gap(rems(0.125));
    if let Some(name) = info
        .release_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        header = header.child(
            div()
                .w_full()
                .whitespace_normal()
                .text_size(rems(1.0))
                .font_semibold()
                .child(name.to_string()),
        );
    }
    let transition = if info.latest_version.trim().is_empty() {
        format!("v{}", info.current_version)
    } else {
        format!("v{} → v{}", info.current_version, info.latest_version)
    };
    header = header.child(
        div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(transition),
    );
    column = column.child(header);

    column = column.child(
        Alert::warning(
            "update-download-warning",
            t(lang, "updates.download_dialog.warning"),
        )
        .title(t(lang, "updates.download_dialog.warning_title"))
        .into_any_element(),
    );

    let notes = info
        .release_notes
        .as_deref()
        .map(str::trim)
        .filter(|notes| !notes.is_empty());
    let notes_box = if let Some(notes) = notes {
        div()
            .id("update-download-notes")
            .w_full()
            .max_h(px(300.))
            .overflow_y_scroll()
            .p(rems(0.875))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(markdown::render_markdown(notes, theme))
    } else {
        div()
            .id("update-download-notes-empty")
            .w_full()
            .p(rems(0.875))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(muted(theme, t(lang, "updates.download_dialog.no_notes")))
    };
    column = column.child(notes_box);

    column.into_any_element()
}

// ── About ────────────────────────────────────────────────────────────────────────────────────

impl Launcher {
    pub(crate) fn render_about(&self, theme: &Theme, _cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang;
        let dir = self.env.data_dir.clone();

        let brand = card(theme).child(
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(img(LOGO_PATH).size(px(64.)).rounded(theme.radius_lg).flex_none())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(rems(0.375))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .flex_wrap()
                                .child(div().text_size(rems(1.5)).font_bold().child(t(lang, "app.name")))
                                // The brand card itself uses `theme.secondary` as its background, so
                                // the neutral `Tag::secondary()` variant would blend into it. Use an
                                // explicit gray palette chip so the version reads as a regular badge.
                                .child(
                                    Tag::color(ColorName::Gray)
                                        .child(fmt(lang, "app.version", &[("version", &self.env.version)])),
                                )
                                .child(tag(Tone::Info, t(lang, "app.built_for"))),
                        )
                        .child(muted(theme, t(lang, "about.description"))),
                ),
        );

        let links = card(theme)
            .child(card_title(theme, IconName::ExternalLink, t(lang, "about.links.title")))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("about-source")
                            .outline()
                            .icon(IconName::Github)
                            .label(t(lang, "about.links.source"))
                            .on_click(|_, _, cx| cx.open_url(REPO_URL)),
                    )
                    .child(
                        Button::new("about-docs")
                            .outline()
                            .icon(IconName::BookOpen)
                            .label(t(lang, "about.links.docs"))
                            .on_click(|_, _, cx| cx.open_url(DOCS_URL)),
                    )
                    .child(
                        Button::new("about-releases")
                            .outline()
                            .icon(IconName::ArrowDown)
                            .label(t(lang, "about.links.releases"))
                            .on_click(|_, _, cx| cx.open_url(RELEASES_URL)),
                    )
                    .child(
                        Button::new("about-issues")
                            .ghost()
                            .icon(IconName::CircleAlert)
                            .label(t(lang, "about.links.issues"))
                            .on_click(|_, _, cx| cx.open_url(ISSUES_URL)),
                    ),
            );

        let data_card = card(theme)
            .child(card_title(theme, IconName::FolderOpen, t(lang, "about.data.title")))
            .child(muted(theme, t(lang, "about.data.desc")))
            .child(
                div()
                    .w_full()
                    .p(rems(0.625))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(
                        Label::new(self.env.data_dir.display().to_string())
                            .text_sm()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("about-open-data")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t(lang, "about.data.open"))
                            .on_click(move |_, _, cx| cx.open_with_system(&dir)),
                    ),
            );

        let credits = card(theme)
            .child(card_title(theme, IconName::Info, t(lang, "about.credits.title")))
            .child(muted(theme, t(lang, "about.credits.body")))
            .child(
                v_flex()
                    .w_full()
                    .gap(rems(0.5))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child(t(lang, "about.credits.components")),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("about-link-gpui-kit")
                                    .small()
                                    .outline()
                                    .icon(IconName::ExternalLink)
                                    .label(t(lang, "about.components.gpui_kit"))
                                    .on_click(|_, _, cx| cx.open_url(GPUI_KIT_URL)),
                            )
                            .child(
                                Button::new("about-link-gpui")
                                    .small()
                                    .outline()
                                    .icon(IconName::ExternalLink)
                                    .label(t(lang, "about.components.gpui"))
                                    .on_click(|_, _, cx| cx.open_url(GPUI_URL)),
                            )
                            .child(
                                Button::new("about-link-depot")
                                    .small()
                                    .outline()
                                    .icon(IconName::ExternalLink)
                                    .label(t(lang, "about.components.depot"))
                                    .on_click(|_, _, cx| cx.open_url(DEPOT_DOWNLOADER_URL)),
                            )
                            .child(
                                Button::new("about-link-repkg")
                                    .small()
                                    .outline()
                                    .icon(IconName::ExternalLink)
                                    .label(t(lang, "about.components.repkg"))
                                    .on_click(|_, _, cx| cx.open_url(REPKG_URL)),
                            ),
                    ),
            )
            .child(div().h(px(1.)).w_full().bg(theme.border))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child(t(lang, "about.credits.creator")),
                    )
                    .child(
                        Button::new("about-link-creator")
                            .small()
                            .ghost()
                            .icon(IconName::Github)
                            .label("psyattack")
                            .on_click(|_, _, cx| cx.open_url(CREATOR_URL)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child(t(lang, "about.credits.contributors")),
                    )
                    .child(
                        Button::new("about-link-contributors")
                            .small()
                            .ghost()
                            .icon(IconName::Github)
                            .label(t(lang, "about.credits.contributors_link"))
                            .on_click(|_, _, cx| cx.open_url(CONTRIBUTORS_URL)),
                    ),
            );

        let license = card(theme)
            .child(card_title(theme, IconName::FileText, t(lang, "about.license.title")))
            .child(muted(theme, t(lang, "about.license.body")))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("about-license-file")
                            .outline()
                            .icon(IconName::FileText)
                            .label(t(lang, "about.license.file"))
                            .on_click(|_, _, cx| cx.open_url(LICENSE_URL)),
                    )
                    .child(
                        Button::new("about-license-notices")
                            .outline()
                            .icon(IconName::FileText)
                            .label(t(lang, "about.license.notices"))
                            .on_click(|_, _, cx| cx.open_url(THIRD_PARTY_NOTICES_URL)),
                    ),
            );

        v_flex()
            .w_full()
            .gap(rems(1.0))
            .child(brand)
            .child(links)
            .child(data_card)
            .child(credits)
            .child(license)
            .into_any_element()
    }
}
