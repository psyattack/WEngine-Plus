//! Dialog content for Steam sign-in and adding a download account.
//!
//! Each dialog is its own view entity so QR polling can call `cx.notify()` and re-render the
//! dialog content independently of the page behind it. The parent opens them with
//! `window.open_dialog(cx, ...)`; `Root` renders the modal layer.

use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    Theme, WindowExt,
    alert::Alert,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputContentType, InputState},
    spinner::Spinner,
    v_flex,
};
use gpui_kit::*;

use crate::api::{self, AuthStatus, QrDownloadStatus, QrPoll};
use crate::app::LauncherEnv;
use crate::i18n::{fmt, t, Lang};
use crate::logic::{self, parse_cookie_input, QrMatrix};

fn field_label(theme: &Theme, text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .font_medium()
        .text_color(theme.muted_foreground)
        .child(text.into())
        .into_any_element()
}

fn hint(theme: &Theme, text: impl Into<SharedString>) -> AnyElement {
    div()
        .w_full()
        .text_sm()
        .text_color(theme.muted_foreground)
        .whitespace_normal()
        .child(text.into())
        .into_any_element()
}

fn mode_button(id: &'static str, label: &'static str, selected: bool, theme: &Theme) -> Button {
    let button = if selected {
        Button::new(id).small().primary()
    } else {
        Button::new(id).small().ghost()
    };
    let _ = theme;
    button.label(label)
}

/// Renders a QR matrix as a crisp black/white grid with a two-module quiet zone and rounded tile.
fn render_qr_matrix(matrix: &QrMatrix, theme: &Theme) -> AnyElement {
    let size = matrix.size();
    let total = size + 4;
    let cell = (232.0 / total as f32).floor().clamp(3.0, 8.0);
    let mut rows: Vec<Div> = Vec::with_capacity(total);
    for y in 0..total {
        let mut cells: Vec<Div> = Vec::with_capacity(total);
        for x in 0..total {
            let dark = x >= 2
                && y >= 2
                && x < total - 2
                && y < total - 2
                && matrix.is_dark(x - 2, y - 2);
            cells.push(
                div()
                    .w(px(cell))
                    .h(px(cell))
                    .flex_none()
                    .bg(if dark {
                        gpui_kit::black()
                    } else {
                        gpui_kit::white()
                    }),
            );
        }
        rows.push(h_flex().gap_0().items_start().children(cells));
    }
    v_flex()
        .flex_none()
        .gap_0()
        .p(rems(0.5))
        .rounded(theme.radius)
        .bg(gpui_kit::white())
        .children(rows)
        .into_any_element()
}

/// Terminal-block QR produced by DepotDownloader for the account QR flow.
fn qr_block_box(theme: &Theme, data: &str) -> AnyElement {
    let mut lines = v_flex().gap_0();
    for line in data.lines() {
        lines = lines.child(
            div()
                .whitespace_nowrap()
                .font_family("Consolas")
                .text_size(rems(0.5))
                .line_height(relative(1.0))
                .text_color(gpui_kit::black())
                .child(line.to_string()),
        );
    }
    div()
        .p(rems(0.75))
        .rounded(theme.radius)
        .bg(gpui_kit::white())
        .child(lines)
        .into_any_element()
}

fn success_panel(
    theme: &Theme,
    lang: Lang,
    title: String,
    description: String,
    done_id: &'static str,
) -> AnyElement {
    v_flex()
        .w_full()
        .items_center()
        .gap(rems(0.75))
        .py(rems(1.0))
        .child(
            div()
                .size(rems(3.25))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.success.opacity(0.14))
                .child(Icon::new(IconName::CircleCheck).text_color(theme.success)),
        )
        .child(
            div()
                .text_size(rems(1.125))
                .font_semibold()
                .child(title),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(description),
        )
        .child(
            Button::new(done_id)
                .primary()
                .label(t(lang, "common.done"))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .into_any_element()
}

// ── Steam sign-in dialog ─────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuthMode {
    Qr,
    Password,
    Cookie,
    System,
}

struct QrInfo {
    client_id: String,
    request_id: String,
    matrix: QrMatrix,
}

pub(crate) struct SignInView {
    env: LauncherEnv,
    lang: Lang,
    mode: AuthMode,
    busy: bool,
    error: Option<String>,
    qr: Option<QrInfo>,
    qr_polling: bool,
    qr_done: bool,
    success_name: Option<String>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    cookie: Entity<InputState>,
    cookie_steamid: Entity<InputState>,
}

impl SignInView {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        env: LauncherEnv,
        lang: Lang,
    ) -> Self {
        let username = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(lang, "auth.password.username"))
        });
        let password = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(lang, "auth.password.password"))
        });
        let cookie = cx.new(|cx| {
            InputState::new(window, cx).placeholder("steamLoginSecure=...")
        });
        let cookie_steamid = cx.new(|cx| {
            InputState::new(window, cx).placeholder("76561198000000000")
        });
        let mut this = Self {
            env,
            lang,
            mode: AuthMode::Qr,
            busy: false,
            error: None,
            qr: None,
            qr_polling: false,
            qr_done: false,
            success_name: None,
            username,
            password,
            cookie,
            cookie_steamid,
        };
        this.start_qr(cx);
        this.start_poll_loop(cx);
        this
    }

    fn start_poll_loop(&mut self, cx: &mut Context<Self>) {
        let data_dir = self.env.data_dir.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1000))
                    .await;
                let Some(job) = this
                    .update(cx, |this, _| {
                        if this.mode == AuthMode::Qr && this.qr_polling && !this.qr_done {
                            this.qr
                                .as_ref()
                                .map(|qr| (qr.client_id.clone(), qr.request_id.clone()))
                        } else {
                            None
                        }
                    })
                    .ok()
                    .flatten()
                else {
                    // Stop once the dialog view has been dropped.
                    if this.update(cx, |_, _| ()).is_err() {
                        break;
                    }
                    continue;
                };
                let dir = data_dir.clone();
                let result = cx
                    .background_spawn(async move { api::auth_qr_poll(&dir, &job.0, &job.1) })
                    .await;
                let alive = this
                    .update(cx, |this, cx| this.handle_qr_poll(result, cx))
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_qr(&mut self, cx: &mut Context<Self>) {
        self.mode = AuthMode::Qr;
        self.qr = None;
        self.qr_polling = false;
        self.qr_done = false;
        self.error = None;
        self.busy = true;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { api::auth_qr_begin(&data_dir) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(begin) => {
                        if begin.challenge_url.trim().is_empty() {
                            this.error = Some(fmt(
                                this.lang,
                                "auth.qr.failed",
                                &[("error", "Steam returned an empty challenge URL.")],
                            ));
                            this.qr_done = true;
                        } else {
                            match logic::qr_matrix(&begin.challenge_url) {
                                Ok(matrix) => {
                                    this.qr = Some(QrInfo {
                                        client_id: begin.client_id,
                                        request_id: begin.request_id,
                                        matrix,
                                    });
                                    this.qr_polling = true;
                                    this.qr_done = false;
                                }
                                Err(error) => {
                                    this.error = Some(fmt(
                                        this.lang,
                                        "auth.qr.failed",
                                        &[("error", &error)],
                                    ));
                                    this.qr_done = true;
                                }
                            }
                        }
                    }
                    Err(error) => {
                        this.error = Some(fmt(
                            this.lang,
                            "auth.qr.failed",
                            &[("error", &error)],
                        ));
                        this.qr_done = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_qr_poll(&mut self, result: Result<QrPoll, String>, cx: &mut Context<Self>) {
        match result {
            Ok(poll) => match poll.status.as_str() {
                "success" => {
                    self.qr_done = true;
                    self.qr_polling = false;
                    self.error = None;
                    let name = poll
                        .session
                        .and_then(|session| session.display_name())
                        .unwrap_or_else(|| t(self.lang, "auth.account_fallback").to_string());
                    self.success_name = Some(name);
                    cx.notify();
                }
                "expired" => {
                    self.qr_done = true;
                    self.qr_polling = false;
                    self.error = Some(t(self.lang, "auth.qr.expired").to_string());
                    cx.notify();
                }
                "error" => {
                    self.qr_done = true;
                    self.qr_polling = false;
                    let detail = poll
                        .error
                        .unwrap_or_else(|| t(self.lang, "common.error_generic").to_string());
                    self.error = Some(fmt(
                        self.lang,
                        "auth.failed",
                        &[("error", &detail)],
                    ));
                    cx.notify();
                }
                _ => {}
            },
            Err(error) => {
                self.qr_done = true;
                self.qr_polling = false;
                self.error = Some(fmt(self.lang, "auth.failed", &[("error", &error)]));
                cx.notify();
            }
        }
    }

    fn set_mode(&mut self, mode: AuthMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.error = None;
        self.qr_polling = false;
        self.qr_done = true;
        cx.notify();
        if mode == AuthMode::Qr {
            self.start_qr(cx);
        }
    }

    fn finish_auth(&mut self, result: Result<AuthStatus, String>, cx: &mut Context<Self>) {
        self.busy = false;
        match result {
            Ok(status) => {
                self.success_name = Some(
                    status
                        .display_name()
                        .unwrap_or_else(|| t(self.lang, "auth.account_fallback").to_string()),
                );
                self.error = None;
                self.qr_polling = false;
                self.qr_done = true;
            }
            Err(error) => {
                self.error = Some(fmt(self.lang, "auth.failed", &[("error", &error)]));
            }
        }
        cx.notify();
    }

    fn submit_password(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let username = self.username.read(cx).value().trim().to_string();
        let password = self.password.read(cx).value().to_string();
        if username.is_empty() || password.is_empty() {
            self.error = Some(t(self.lang, "auth.password.required").to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { api::auth_login(&data_dir, &username, &password) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_auth(result, cx));
        })
        .detach();
    }

    fn submit_cookie(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let raw = self.cookie.read(cx).value().to_string();
        let manual = self.cookie_steamid.read(cx).value().to_string();
        let parsed = match parse_cookie_input(&raw, &manual) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.error = Some(t(self.lang, error.key()).to_string());
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move {
            api::auth_cookie(
                &data_dir,
                &parsed.steamid,
                &parsed.steam_login_secure,
                None,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_auth(result, cx));
        })
        .detach();
    }

    fn submit_system(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { api::auth_system(&data_dir) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_auth(result, cx));
        })
        .detach();
    }
}

impl Render for SignInView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let lang = self.lang;

        if let Some(name) = &self.success_name {
            return success_panel(
                &theme,
                lang,
                fmt(lang, "auth.success", &[("name", name)]),
                t(lang, "auth.success_desc").to_string(),
                "signin-done",
            );
        }

        let mut root = v_flex().w_full().gap(rems(0.875));
        if let Some(error) = &self.error {
            root = root.child(Alert::error("auth-error", error.clone()).into_any_element());
        }

        let modes: [(AuthMode, &'static str, &'static str); 4] = [
            (AuthMode::Qr, "auth-mode-qr", "auth.mode.qr"),
            (AuthMode::Password, "auth-mode-password", "auth.mode.password"),
            (AuthMode::Cookie, "auth-mode-cookie", "auth.mode.cookie"),
            (AuthMode::System, "auth-mode-system", "auth.mode.system"),
        ];
        let mut tabs = h_flex().w_full().gap_2().flex_wrap();
        for (mode, id, label_key) in modes {
            tabs = tabs.child(
                mode_button(id, t(lang, label_key), self.mode == mode, &theme)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_mode(mode, cx))),
            );
        }
        root = root.child(tabs);

        match self.mode {
            AuthMode::Qr => {
                let mut body = v_flex().w_full().items_center().gap(rems(0.75));
                if self.busy && self.qr.is_none() {
                    body = body.child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Spinner::new().small().color(theme.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(t(lang, "auth.qr.generating")),
                            ),
                    );
                } else if let Some(qr) = self.qr.as_ref().filter(|_| !self.qr_done) {
                    body = body
                        .child(hint(&theme, t(lang, "auth.qr.hint")))
                        .child(render_qr_matrix(&qr.matrix, &theme))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Spinner::new().small().color(theme.primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child(t(lang, "auth.qr.waiting")),
                                ),
                        );
                } else {
                    body = body.child(hint(&theme, t(lang, "auth.qr.hint")));
                }
                body = body.child(
                    Button::new("auth-qr-retry")
                        .outline()
                        .icon(IconName::RefreshCw)
                        .label(t(lang, "auth.qr.retry"))
                        .loading(self.busy)
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.start_qr(cx))),
                );
                root = root.child(body);
            }
            AuthMode::Password => {
                root = root
                    .child(hint(&theme, t(lang, "auth.password.hint")))
                    .child(field_label(&theme, t(lang, "auth.password.username")))
                    .child(Input::new(&self.username).cleanable(false).w_full())
                    .child(field_label(&theme, t(lang, "auth.password.password")))
                    .child(
                        Input::new(&self.password)
                            .content_type(InputContentType::Password)
                            .w_full(),
                    )
                    .child(
                        h_flex().w_full().gap_2().child(
                            Button::new("auth-password-submit")
                                .primary()
                                .icon(IconName::ArrowRight)
                                .label(t(lang, "auth.password.submit"))
                                .loading(self.busy)
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_password(cx))),
                        ),
                    );
            }
            AuthMode::Cookie => {
                root = root
                    .child(hint(&theme, t(lang, "auth.cookie.hint")))
                    .child(field_label(&theme, t(lang, "auth.cookie.value")))
                    .child(Input::new(&self.cookie).cleanable(true).w_full())
                    .child(field_label(&theme, t(lang, "auth.cookie.steamid")))
                    .child(Input::new(&self.cookie_steamid).cleanable(false).w_full())
                    .child(
                        h_flex().w_full().gap_2().child(
                            Button::new("auth-cookie-submit")
                                .primary()
                                .icon(IconName::ArrowRight)
                                .label(t(lang, "auth.cookie.submit"))
                                .loading(self.busy)
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_cookie(cx))),
                        ),
                    );
            }
            AuthMode::System => {
                root = root
                    .child(hint(&theme, t(lang, "auth.system.hint")))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .size(rems(2.75))
                                    .flex_none()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(theme.primary.opacity(0.12))
                                    .child(Icon::new(IconName::CircleUser).text_color(theme.primary)),
                            )
                            .child(
                                Button::new("auth-system-submit")
                                    .primary()
                                    .icon(IconName::ArrowRight)
                                    .label(t(lang, "auth.system.submit"))
                                    .loading(self.busy)
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.submit_system(cx))),
                            ),
                    );
            }
        }
        root.into_any_element()
    }
}

// ── Add download account dialog ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AddMode {
    Manual,
    Qr,
}

pub(crate) struct AddAccountView {
    env: LauncherEnv,
    lang: Lang,
    mode: AddMode,
    busy: bool,
    error: Option<String>,
    success_name: Option<String>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    qr_polling: bool,
    qr_done: bool,
    qr_status: String,
    qr_data: Option<String>,
    qr_error: Option<String>,
}

impl AddAccountView {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        env: LauncherEnv,
        lang: Lang,
    ) -> Self {
        let username = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(lang, "account.manual.username"))
        });
        let password = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(lang, "account.manual.password"))
        });
        let mut this = Self {
            env,
            lang,
            mode: AddMode::Manual,
            busy: false,
            error: None,
            success_name: None,
            username,
            password,
            qr_polling: false,
            qr_done: true,
            qr_status: "idle".to_string(),
            qr_data: None,
            qr_error: None,
        };
        this.start_poll_loop(cx);
        this
    }

    fn start_poll_loop(&mut self, cx: &mut Context<Self>) {
        let data_dir = self.env.data_dir.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1000))
                    .await;
                let active = this
                    .update(cx, |this, _| {
                        this.mode == AddMode::Qr && this.qr_polling && !this.qr_done
                    })
                    .ok();
                let Some(active) = active else { break };
                if !active {
                    continue;
                }
                let dir = data_dir.clone();
                let result = cx
                    .background_spawn(async move { api::accounts_qr_status(&dir) })
                    .await;
                let alive = this
                    .update(cx, |this, cx| this.handle_qr_status(result, cx))
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn set_mode(&mut self, mode: AddMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.error = None;
        self.qr_error = None;
        cx.notify();
        if mode == AddMode::Qr {
            self.start_qr(cx);
        } else {
            self.cancel_qr(cx);
        }
    }

    fn cancel_qr(&mut self, cx: &mut Context<Self>) {
        let was_active = self.qr_polling || !self.qr_done;
        self.qr_polling = false;
        self.qr_done = true;
        self.qr_status = "idle".to_string();
        self.qr_data = None;
        cx.notify();
        if was_active {
            let data_dir = self.env.data_dir.clone();
            cx.background_spawn(async move {
                let _ = api::accounts_qr_cancel(&data_dir);
            })
            .detach();
        }
    }

    fn start_qr(&mut self, cx: &mut Context<Self>) {
        self.mode = AddMode::Qr;
        self.qr_polling = false;
        self.qr_done = false;
        self.qr_status = "starting".to_string();
        self.qr_data = None;
        self.qr_error = None;
        self.error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move {
            let _ = api::accounts_qr_cancel(&data_dir);
            api::accounts_qr_start(&data_dir)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if this.mode == AddMode::Qr {
                            this.qr_polling = true;
                            this.qr_done = false;
                        }
                    }
                    Err(error) => {
                        this.qr_polling = false;
                        this.qr_done = true;
                        this.qr_error = Some(fmt(
                            this.lang,
                            "account.qr.failed",
                            &[("error", &error)],
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_qr_status(&mut self, result: Result<QrDownloadStatus, String>, cx: &mut Context<Self>) {
        match result {
            Ok(status) => {
                if let Some(block) = status.qr_block() {
                    self.qr_data = Some(block.to_string());
                }
                self.qr_status = status.status.clone();
                match status.status.as_str() {
                    "success" => {
                        self.qr_done = true;
                        self.qr_polling = false;
                        self.qr_error = None;
                        let name = status
                            .username
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| {
                                t(self.lang, "settings.accounts.custom").to_string()
                            });
                        self.success_name = Some(name);
                        cx.notify();
                    }
                    "failed" | "error" => {
                        self.qr_done = true;
                        self.qr_polling = false;
                        let detail = status
                            .error
                            .unwrap_or_else(|| t(self.lang, "common.error_generic").to_string());
                        self.qr_error = Some(fmt(
                            self.lang,
                            "account.qr.failed",
                            &[("error", &detail)],
                        ));
                        cx.notify();
                    }
                    _ => {
                        cx.notify();
                    }
                }
            }
            Err(error) => {
                self.qr_done = true;
                self.qr_polling = false;
                self.qr_error = Some(fmt(
                    self.lang,
                    "account.qr.failed",
                    &[("error", &error)],
                ));
                cx.notify();
            }
        }
    }

    fn submit_manual(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let username = self.username.read(cx).value().trim().to_string();
        if username.is_empty() {
            self.error = Some(t(self.lang, "account.manual.required").to_string());
            cx.notify();
            return;
        }
        let password = self.password.read(cx).value().to_string();
        self.busy = true;
        self.error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let username_for_task = username.clone();
        let task = cx.background_spawn(async move {
            api::accounts_add(&data_dir, &username_for_task, &password)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        this.success_name = Some(username);
                        this.error = None;
                    }
                    Err(error) => {
                        this.error = Some(fmt(
                            this.lang,
                            "account.failed",
                            &[("error", &error)],
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for AddAccountView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let lang = self.lang;

        if let Some(name) = &self.success_name {
            return success_panel(
                &theme,
                lang,
                fmt(lang, "account.added", &[("name", name)]),
                t(lang, "account.saved_desc").to_string(),
                "add-account-done",
            );
        }

        let mut root = v_flex().w_full().gap(rems(0.875));

        let mut tabs = h_flex().w_full().gap_2();
        tabs = tabs
            .child(
                mode_button(
                    "add-mode-manual",
                    t(lang, "account.mode.manual"),
                    self.mode == AddMode::Manual,
                    &theme,
                )
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, _, cx| this.set_mode(AddMode::Manual, cx))),
            )
            .child(
                mode_button(
                    "add-mode-qr",
                    t(lang, "account.mode.qr"),
                    self.mode == AddMode::Qr,
                    &theme,
                )
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, _, cx| this.set_mode(AddMode::Qr, cx))),
            );
        root = root.child(tabs);

        match self.mode {
            AddMode::Manual => {
                if let Some(error) = &self.error {
                    root = root.child(Alert::error("account-error", error.clone()).into_any_element());
                }
                root = root
                    .child(hint(&theme, t(lang, "account.manual.hint")))
                    .child(field_label(&theme, t(lang, "account.manual.username")))
                    .child(Input::new(&self.username).cleanable(false).w_full())
                    .child(field_label(&theme, t(lang, "account.manual.password")))
                    .child(
                        Input::new(&self.password)
                            .content_type(InputContentType::Password)
                            .w_full(),
                    )
                    .child(
                        h_flex().w_full().gap_2().child(
                            Button::new("account-add-submit")
                                .primary()
                                .icon(IconName::Plus)
                                .label(t(lang, "account.manual.submit"))
                                .loading(self.busy)
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_manual(cx))),
                        ),
                    );
            }
            AddMode::Qr => {
                if let Some(error) = &self.qr_error {
                    root = root.child(Alert::error("account-qr-error", error.clone()).into_any_element());
                }
                root = root.child(hint(&theme, t(lang, "account.qr.hint")));
                let mut body = v_flex().w_full().items_center().gap(rems(0.75));
                if let Some(data) = &self.qr_data {
                    body = body.child(qr_block_box(&theme, data)).child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Spinner::new().small().color(theme.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(t(lang, "account.qr.waiting")),
                            ),
                    );
                } else if self.qr_polling {
                    body = body.child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Spinner::new().small().color(theme.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(t(lang, "account.qr.starting")),
                            ),
                    );
                }
                if self.qr_polling && !self.qr_done {
                    body = body.child(
                        Button::new("account-qr-cancel")
                            .outline()
                            .icon(IconName::Close)
                            .label(t(lang, "account.qr.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_qr(cx))),
                    );
                } else {
                    let label = if self.qr_error.is_some() {
                        t(lang, "common.retry")
                    } else {
                        t(lang, "auth.qr.retry")
                    };
                    body = body.child(
                        Button::new("account-qr-restart")
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label(label)
                            .on_click(cx.listener(|this, _, _, cx| this.start_qr(cx))),
                    );
                }
                root = root.child(body);
            }
        }
        root.into_any_element()
    }
}
