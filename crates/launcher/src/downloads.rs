//! Manual Workshop downloads in the launcher.
//!
//! The daemon remains the single owner of actual downloads: this module turns mixed user input
//! (numeric published-file ids and Steam Community Workshop links) into a local queue, sends at
//! most [`MAX_PARALLEL_DOWNLOADS`] `POST /api/workshop/download` requests at once and follows the
//! daemon's existing per-id task map. No download URL is fetched here; a link is only parsed for a
//! Wallpaper Engine Workshop id.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_kit::{AppContext as _, Context, Window};
use url::Url;

use crate::api::{self, DownloadTaskPhase, DownloadTaskStatus};
use crate::app::{Launcher, Page};
use crate::i18n::{fmt, t, Lang};

/// Keep a manual batch from presenting as a browser-style mass downloader. The daemon already
/// accepts one `DepotDownloaderMod` child per id; three concurrent children is a practical balance
/// for Steam, disk and the account pool.
pub(crate) const MAX_PARALLEL_DOWNLOADS: usize = 3;
/// Upper bound of unique ids accepted from one submission. Extra valid ids are reported as skipped.
pub(crate) const MAX_BATCH_ITEMS: usize = 200;
/// Poll cadence for daemon download status while the page is visible or work is still in flight.
const DOWNLOAD_POLL_MS: u64 = 700;
const MAX_INVALID_SHOWN: usize = 8;
const MAX_INVALID_TOKEN_CHARS: usize = 72;
const MAX_STATUS_LINE_CHARS: usize = 180;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedInput {
    pub(crate) ids: Vec<String>,
    pub(crate) invalid: Vec<String>,
    pub(crate) invalid_overflow: usize,
    pub(crate) duplicates: usize,
    pub(crate) overflow: usize,
}

impl ParsedInput {
    pub(crate) fn preview(&self) -> DownloadInputPreview {
        DownloadInputPreview {
            valid_count: self.ids.len(),
            invalid: self.invalid.clone(),
            invalid_overflow: self.invalid_overflow,
            duplicates: self.duplicates,
            overflow: self.overflow,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DownloadInputPreview {
    pub(crate) valid_count: usize,
    pub(crate) invalid: Vec<String>,
    pub(crate) invalid_overflow: usize,
    pub(crate) duplicates: usize,
    pub(crate) overflow: usize,
}

/// Parses free-form input: numeric Workshop ids and supported Steam links in any order, separated
/// by whitespace, commas or semicolons. Duplicate ids keep their first position.
pub(crate) fn parse_download_input(raw: &str) -> ParsedInput {
    let mut parsed = ParsedInput::default();
    let mut seen = HashSet::new();
    for token in raw
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter(|token| !token.is_empty())
    {
        match parse_entry(token) {
            Some(id) => {
                if !seen.insert(id.clone()) {
                    parsed.duplicates += 1;
                } else if parsed.ids.len() < MAX_BATCH_ITEMS {
                    parsed.ids.push(id);
                } else {
                    parsed.overflow += 1;
                }
            }
            None => {
                if parsed.invalid.len() < MAX_INVALID_SHOWN {
                    parsed.invalid.push(display_token(token));
                } else {
                    parsed.invalid_overflow += 1;
                }
            }
        }
    }
    parsed
}

fn trim_wrapped(mut token: &str) -> &str {
    loop {
        let next = token.trim_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}'
                )
        });
        if next.len() == token.len() {
            return token;
        }
        token = next;
    }
}

fn valid_workshop_id(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(value.to_string())
}

fn parse_entry(raw: &str) -> Option<String> {
    let token = trim_wrapped(raw);
    if token.is_empty() {
        return None;
    }
    if token.bytes().all(|byte| byte.is_ascii_digit()) {
        return valid_workshop_id(token);
    }
    parse_link(token)
}

/// Extracts the wallpaper id from a supported Steam link. Links without a scheme are accepted only
/// when they start with a Steam Community host; unrelated URLs are never fetched or guessed from.
fn parse_link(raw: &str) -> Option<String> {
    let mut token = trim_wrapped(raw);
    loop {
        let next = trim_wrapped(token.trim_end_matches(['.', ',', ';', '!', '?']));
        if next.len() == token.len() {
            break;
        }
        token = next;
    }
    if token.is_empty() {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    let has_scheme = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("steam://");
    let parsed = if has_scheme {
        Url::parse(token).ok()?
    } else {
        Url::parse(&format!("https://{token}")).ok()?
    };
    match parsed.scheme().to_ascii_lowercase().as_str() {
        "steam" => parse_steam_link(&parsed),
        "http" | "https" => parse_community_link(&parsed),
        _ => None,
    }
}

fn parse_community_link(url: &Url) -> Option<String> {
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?;
    if !host.eq_ignore_ascii_case("steamcommunity.com")
        && !host.eq_ignore_ascii_case("www.steamcommunity.com")
    {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    if !path.eq_ignore_ascii_case("/sharedfiles/filedetails")
        && !path.eq_ignore_ascii_case("/workshop/filedetails")
    {
        return None;
    }
    let mut id = None;
    for (key, value) in url.query_pairs() {
        if key == "id" {
            if id.is_some() {
                return None;
            }
            id = Some(value.into_owned());
        }
    }
    valid_workshop_id(&id?)
}

fn parse_steam_link(url: &Url) -> Option<String> {
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    if !url.host_str()?.eq_ignore_ascii_case("url") {
        return None;
    }
    let path = url.path().trim_matches('/');
    let mut segments = path.split('/');
    let action = segments.next()?;
    let id = segments.next()?;
    if !action.eq_ignore_ascii_case("CommunityFilePage") || segments.next().is_some() {
        return None;
    }
    valid_workshop_id(id)
}

fn display_token(token: &str) -> String {
    let cleaned: String = token
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out: String = cleaned.chars().take(MAX_INVALID_TOKEN_CHARS).collect();
    if cleaned.chars().count() > MAX_INVALID_TOKEN_CHARS {
        out.push('…');
    }
    out
}

fn clean_status_line(raw: &str) -> String {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = normalized.chars().take(MAX_STATUS_LINE_CHARS).collect();
    if normalized.chars().count() > MAX_STATUS_LINE_CHARS {
        out.push('…');
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DownloadError {
    Interrupted,
    Rejected(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DownloadNotice {
    AllActive,
    SomeActive(usize),
}

impl DownloadNotice {
    pub(crate) fn text(&self, lang: Lang) -> String {
        match self {
            DownloadNotice::AllActive => t(lang, "downloads.notice.already_active").to_string(),
            DownloadNotice::SomeActive(count) => fmt(
                lang,
                "downloads.notice.some_already_active",
                &[("count", &count.to_string())],
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownloadPhase {
    /// In the launcher queue, waiting for one of the parallel slots.
    Pending,
    /// `POST /api/workshop/download` is in flight.
    Launching,
    /// Accepted by the daemon; waiting for the first task-map poll.
    Queued,
    Starting,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DownloadItem {
    pub(crate) id: String,
    pub(crate) phase: DownloadPhase,
    pub(crate) status_text: String,
    pub(crate) progress: Option<f32>,
    pub(crate) account: Option<String>,
    pub(crate) error: Option<DownloadError>,
    pub(crate) cancel_requested: bool,
    /// Changes on every retry/recovery so a late response from an older request is ignored.
    attempt: u64,
    /// Only task-map snapshots requested after the launch was accepted may describe this run.
    poll_after_seq: u64,
    /// Consecutive task-map polls after acceptance that no longer contained this id. Three misses
    /// mean the daemon lost its in-memory task (for example after a fast restart).
    missing_polls: u8,
}

impl DownloadItem {
    fn pending(id: String, attempt: u64) -> Self {
        Self {
            id,
            phase: DownloadPhase::Pending,
            status_text: String::new(),
            progress: None,
            account: None,
            error: None,
            cancel_requested: false,
            attempt,
            poll_after_seq: 0,
            missing_polls: 0,
        }
    }

    fn reset_for_run(&mut self, attempt: u64) {
        self.phase = DownloadPhase::Pending;
        self.status_text.clear();
        self.progress = None;
        self.account = None;
        self.error = None;
        self.cancel_requested = false;
        self.attempt = attempt;
        self.poll_after_seq = 0;
        self.missing_polls = 0;
    }

    fn begin_launch(&mut self, attempt: u64) {
        self.reset_for_run(attempt);
        self.phase = DownloadPhase::Launching;
    }

    /// Phases that occupy one of the limiter's parallel slots until the daemon reports a terminal
    /// state (or the start request itself fails).
    pub(crate) fn is_slot_active(&self) -> bool {
        matches!(
            self.phase,
            DownloadPhase::Launching
                | DownloadPhase::Queued
                | DownloadPhase::Starting
                | DownloadPhase::Running
        )
    }

    pub(crate) fn is_unfinished(&self) -> bool {
        self.phase == DownloadPhase::Pending || self.is_slot_active()
    }

    pub(crate) fn is_terminal(&self) -> bool {
        matches!(
            self.phase,
            DownloadPhase::Completed | DownloadPhase::Failed | DownloadPhase::Cancelled
        )
    }

    /// Stable non-text element id component for per-row progress bars.
    pub(crate) fn element_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut hasher);
        hasher.finish()
    }

    /// Applies a daemon task-map entry. Snapshots requested before this run was accepted are
    /// ignored, and a terminal local result (for example an optimistic confirmed cancel) is never
    /// revived by a stale "running" entry.
    fn apply_task(&mut self, task: &DownloadTaskStatus, seq: u64) -> bool {
        if !matches!(
            self.phase,
            DownloadPhase::Queued | DownloadPhase::Starting | DownloadPhase::Running
        ) || seq <= self.poll_after_seq
        {
            return false;
        }
        if task.phase == DownloadTaskPhase::Unknown {
            return false;
        }
        self.missing_polls = 0;
        let cleaned = clean_status_line(&task.status);
        if !cleaned.is_empty() {
            self.status_text = cleaned;
        }
        if !task.account.trim().is_empty() {
            self.account = Some(task.account.trim().to_string());
        }
        match task.phase {
            DownloadTaskPhase::Starting => {
                self.phase = DownloadPhase::Starting;
                self.progress = Some(crate::logic::clamp_progress(task.progress.unwrap_or(0.0)));
            }
            DownloadTaskPhase::Running => {
                self.phase = DownloadPhase::Running;
                if let Some(progress) = task.progress {
                    self.progress = Some(crate::logic::clamp_progress(progress));
                }
            }
            DownloadTaskPhase::Completed => {
                self.phase = DownloadPhase::Completed;
                self.progress = Some(100.0);
                self.error = None;
                self.cancel_requested = false;
            }
            DownloadTaskPhase::Failed => {
                self.phase = DownloadPhase::Failed;
                self.progress = None;
                self.error = None;
                self.cancel_requested = false;
            }
            DownloadTaskPhase::Cancelled => {
                self.phase = DownloadPhase::Cancelled;
                self.progress = None;
                self.error = None;
                self.cancel_requested = false;
            }
            DownloadTaskPhase::Unknown => unreachable!("unknown phase returned above"),
        }
        true
    }

    /// Records a poll that no longer contains an accepted task. Missing data is retried briefly so
    /// a transiently inconsistent snapshot cannot fail an active download; after three polls the
    /// task is treated like a daemon interruption and becomes retryable.
    fn note_missing_task(&mut self, seq: u64) -> bool {
        if !matches!(
            self.phase,
            DownloadPhase::Queued | DownloadPhase::Starting | DownloadPhase::Running
        ) || seq <= self.poll_after_seq
        {
            return false;
        }
        self.missing_polls = self.missing_polls.saturating_add(1);
        if self.missing_polls < 3 {
            return false;
        }
        self.phase = DownloadPhase::Failed;
        self.status_text.clear();
        self.progress = None;
        self.account = None;
        self.error = Some(DownloadError::Interrupted);
        self.cancel_requested = false;
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DownloadStats {
    pub(crate) total: usize,
    pub(crate) pending: usize,
    pub(crate) active: usize,
    pub(crate) completed: usize,
    pub(crate) failed: usize,
    pub(crate) cancelled: usize,
}

impl DownloadStats {
    pub(crate) fn from_items(items: &[DownloadItem]) -> Self {
        let mut stats = Self {
            total: items.len(),
            ..Self::default()
        };
        for item in items {
            match item.phase {
                DownloadPhase::Pending => stats.pending += 1,
                DownloadPhase::Launching
                | DownloadPhase::Queued
                | DownloadPhase::Starting
                | DownloadPhase::Running => stats.active += 1,
                DownloadPhase::Completed => stats.completed += 1,
                DownloadPhase::Failed => stats.failed += 1,
                DownloadPhase::Cancelled => stats.cancelled += 1,
            }
        }
        stats
    }

    pub(crate) fn has_finished(&self) -> bool {
        self.completed + self.failed + self.cancelled > 0
    }

    /// Overall progress is successful completion plus the real progress reported for currently
    /// downloading items. Failed and cancelled items do not contribute; the bar therefore reads as
    /// the share of the batch that has been downloaded, not merely processed.
    pub(crate) fn overall_progress(&self, items: &[DownloadItem]) -> f32 {
        if items.is_empty() {
            return 0.0;
        }
        let units: f32 = items
            .iter()
            .map(|item| match item.phase {
                DownloadPhase::Completed => 1.0,
                DownloadPhase::Starting | DownloadPhase::Running => {
                    crate::logic::clamp_progress(item.progress.unwrap_or(0.0)) / 100.0 * 0.99
                }
                _ => 0.0,
            })
            .sum();
        (units / items.len() as f32 * 100.0).clamp(0.0, 100.0)
    }
}

#[derive(Default)]
pub(crate) struct DownloadsState {
    pub(crate) items: Vec<DownloadItem>,
    pub(crate) preview: DownloadInputPreview,
    pub(crate) notice: Option<DownloadNotice>,
    pub(crate) action_error: Option<String>,
    pub(crate) poll_error: Option<String>,
    pub(crate) polling: bool,
    pub(crate) history_imported: bool,
    poll_seq: u64,
    next_attempt: u64,
}

impl DownloadsState {
    fn allocate_attempt(&mut self) -> u64 {
        self.next_attempt = self.next_attempt.wrapping_add(1);
        if self.next_attempt == 0 {
            self.next_attempt = 1;
        }
        self.next_attempt
    }

    pub(crate) fn has_work(&self) -> bool {
        self.items.iter().any(DownloadItem::is_unfinished)
    }

    /// Adds the parsed ids to the queue. An id already queued or downloading is skipped; a terminal
    /// row from an earlier batch is reused for the new run. Returns `(queued, already_unfinished)`.
    fn queue_ids(&mut self, ids: &[String]) -> (usize, usize) {
        let mut queued = 0;
        let mut skipped = 0;
        for id in ids {
            if let Some(index) = self.items.iter().position(|item| &item.id == id) {
                if self.items[index].is_unfinished() {
                    skipped += 1;
                } else {
                    let attempt = self.allocate_attempt();
                    self.items[index].reset_for_run(attempt);
                    queued += 1;
                }
            } else {
                let attempt = self.allocate_attempt();
                self.items.push(DownloadItem::pending(id.clone(), attempt));
                queued += 1;
            }
        }
        (queued, skipped)
    }

    /// The daemon's task map is in-memory only. On the first successful poll after the page opens,
    /// adopt tasks that are already running (for example from the overlay or from before this
    /// launcher window was opened). Old terminal records are not replayed as this tab's history.
    fn hydrate_active_tasks(&mut self, tasks: &HashMap<String, DownloadTaskStatus>) -> bool {
        let mut incoming: Vec<(&String, &DownloadTaskStatus)> = tasks
            .iter()
            .filter(|(_, task)| {
                matches!(
                    task.phase,
                    DownloadTaskPhase::Starting | DownloadTaskPhase::Running
                )
            })
            .filter(|(id, _)| !self.items.iter().any(|item| &item.id == *id))
            .collect();
        incoming.sort_by(|left, right| left.0.cmp(right.0));
        let mut changed = false;
        for (id, task) in incoming {
            let attempt = self.allocate_attempt();
            let mut item = DownloadItem::pending(id.clone(), attempt);
            item.phase = DownloadPhase::Queued;
            if item.apply_task(task, 1) {
                self.items.push(item);
                changed = true;
            }
        }
        changed
    }

    /// Stops every unfinished row from waiting on a daemon that is no longer running. Active child
    /// processes are terminated by the daemon itself on shutdown, so these rows become retryable
    /// failures; attempts are invalidated to ignore late network responses from the old session.
    pub(crate) fn interrupt_unfinished(&mut self) -> bool {
        if !self.has_work() {
            return false;
        }
        let invalidated = self.allocate_attempt();
        for item in &mut self.items {
            if item.is_unfinished() {
                item.phase = DownloadPhase::Failed;
                item.status_text.clear();
                item.progress = None;
                item.account = None;
                item.error = Some(DownloadError::Interrupted);
                item.cancel_requested = false;
                item.attempt = invalidated;
                item.missing_polls = 0;
            }
        }
        self.poll_error = None;
        self.action_error = None;
        self.notice = None;
        true
    }
}

/// Cancellation result for a single row, applied after the borrow of the row ends.
enum CancelOutcome {
    Confirmed,
    NotActive,
    Failed(String),
}

impl Launcher {
    pub(crate) fn downloads_input_changed(&mut self, cx: &mut Context<Self>) {
        let raw = self.downloads_input.read(cx).value().to_string();
        self.downloads.preview = parse_download_input(&raw).preview();
        self.downloads.notice = None;
        cx.notify();
    }

    pub(crate) fn start_downloads_poll_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(DOWNLOAD_POLL_MS))
                .await;
            let Some((seq, data_dir)) = this
                .update(cx, |this, _| {
                    let should_poll = this.snapshot.daemon_running
                        && !this.downloads.polling
                        && (this.page == Page::Downloads || this.downloads.has_work());
                    if !should_poll {
                        return None;
                    }
                    this.downloads.polling = true;
                    this.downloads.poll_seq = this.downloads.poll_seq.wrapping_add(1);
                    Some((this.downloads.poll_seq, this.env.data_dir.clone()))
                })
                .ok()
                .flatten()
            else {
                if this.update(cx, |_, _| ()).is_err() {
                    break;
                }
                continue;
            };
            let task = cx.background_spawn(async move { api::downloads_all(&data_dir) });
            let result = task.await;
            let alive = this
                .update(cx, |this, cx| this.finish_downloads_poll(seq, result, cx))
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
    }

    fn finish_downloads_poll(
        &mut self,
        seq: u64,
        result: Result<HashMap<String, DownloadTaskStatus>, String>,
        cx: &mut Context<Self>,
    ) {
        self.downloads.polling = false;
        if self.downloads.poll_seq != seq {
            return;
        }
        match result {
            Ok(tasks) => {
                let had_error = self.downloads.poll_error.take().is_some();
                let mut changed = false;
                if self.page == Page::Downloads
                    && !self.downloads.history_imported
                    && self.snapshot.daemon_running
                {
                    self.downloads.history_imported = true;
                    changed |= self.downloads.hydrate_active_tasks(&tasks);
                }
                if self.snapshot.daemon_running {
                    for item in &mut self.downloads.items {
                        if let Some(task) = tasks.get(&item.id) {
                            changed |= item.apply_task(task, seq);
                        } else {
                            changed |= item.note_missing_task(seq);
                        }
                    }
                }
                let launched = self.pump_download_queue(cx);
                if changed || had_error || launched {
                    cx.notify();
                }
            }
            Err(error) => {
                if self.snapshot.daemon_running {
                    let changed = self.downloads.poll_error.as_deref() != Some(error.as_str());
                    self.downloads.poll_error = Some(error);
                    if changed && self.page == Page::Downloads {
                        cx.notify();
                    }
                }
            }
        }
    }

    pub(crate) fn submit_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.snapshot.daemon_running {
            return;
        }
        let raw = self.downloads_input.read(cx).value().to_string();
        let parsed = parse_download_input(&raw);
        if parsed.ids.is_empty() {
            self.downloads.preview = parsed.preview();
            cx.notify();
            return;
        }
        let (queued, skipped) = self.downloads.queue_ids(&parsed.ids);
        if queued > 0 {
            self.downloads_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
            self.downloads.preview = DownloadInputPreview::default();
            self.downloads.notice = if skipped > 0 {
                Some(DownloadNotice::SomeActive(skipped))
            } else {
                None
            };
            self.downloads.action_error = None;
            let _ = self.pump_download_queue(cx);
            cx.notify();
        } else if skipped > 0 {
            self.downloads.preview = parsed.preview();
            self.downloads.notice = Some(DownloadNotice::AllActive);
            cx.notify();
        }
    }

    /// Fills available parallel slots from the head of the local pending queue.
    fn pump_download_queue(&mut self, cx: &mut Context<Self>) -> bool {
        let mut launched = false;
        while self.snapshot.daemon_running {
            let active = self
                .downloads
                .items
                .iter()
                .filter(|item| item.is_slot_active())
                .count();
            if active >= MAX_PARALLEL_DOWNLOADS {
                break;
            }
            let Some(index) = self
                .downloads
                .items
                .iter()
                .position(|item| item.phase == DownloadPhase::Pending)
            else {
                break;
            };
            let attempt = self.downloads.allocate_attempt();
            self.downloads.items[index].begin_launch(attempt);
            let item_id = self.downloads.items[index].id.clone();
            let data_dir = self.env.data_dir.clone();
            let request_id = item_id.clone();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move { api::download_start(&data_dir, &request_id) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.finish_download_launch(item_id, attempt, result, cx)
                });
            })
            .detach();
            launched = true;
        }
        if launched {
            cx.notify();
        }
        launched
    }

    fn finish_download_launch(
        &mut self,
        id: String,
        attempt: u64,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.downloads.items.iter().position(|item| item.id == id) else {
            return;
        };
        let poll_seq = self.downloads.poll_seq;
        let item = &mut self.downloads.items[index];
        if item.attempt != attempt || item.phase != DownloadPhase::Launching {
            return;
        }
        match result {
            Ok(()) => {
                item.phase = DownloadPhase::Queued;
                item.error = None;
                item.cancel_requested = false;
                item.poll_after_seq = poll_seq;
            }
            Err(error) => {
                item.phase = DownloadPhase::Failed;
                item.error = Some(DownloadError::Rejected(error));
                item.progress = None;
                item.cancel_requested = false;
            }
        }
        let _ = self.pump_download_queue(cx);
        cx.notify();
    }

    pub(crate) fn cancel_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.downloads.items.iter().position(|item| item.id == id) else {
            return;
        };
        match self.downloads.items[index].phase {
            DownloadPhase::Pending => {
                let item = &mut self.downloads.items[index];
                item.phase = DownloadPhase::Cancelled;
                item.progress = None;
                item.error = None;
                item.cancel_requested = false;
                self.downloads.action_error = None;
                let _ = self.pump_download_queue(cx);
                cx.notify();
                return;
            }
            DownloadPhase::Queued | DownloadPhase::Starting | DownloadPhase::Running => {}
            // A launch request is short-lived; it cannot be cancelled reliably until the daemon
            // has registered the task and the queued/starting state has been observed.
            DownloadPhase::Launching
            | DownloadPhase::Completed
            | DownloadPhase::Failed
            | DownloadPhase::Cancelled => return,
        }
        if self.downloads.items[index].cancel_requested {
            return;
        }
        self.downloads.items[index].cancel_requested = true;
        let attempt = self.downloads.items[index].attempt;
        self.downloads.action_error = None;
        let data_dir = self.env.data_dir.clone();
        let request_id = id.to_string();
        let result_id = id.to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { api::download_cancel(&data_dir, &request_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_download_cancel(result_id, attempt, result, cx)
            });
        })
        .detach();
    }

    fn finish_download_cancel(
        &mut self,
        id: String,
        attempt: u64,
        result: Result<bool, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.downloads.items.iter().position(|item| item.id == id) else {
            return;
        };
        let outcome = {
            let item = &mut self.downloads.items[index];
            if item.attempt != attempt
                || !item.cancel_requested
                || !matches!(
                    item.phase,
                    DownloadPhase::Queued | DownloadPhase::Starting | DownloadPhase::Running
                )
            {
                return;
            }
            match result {
                Ok(true) => {
                    item.phase = DownloadPhase::Cancelled;
                    item.status_text.clear();
                    item.progress = None;
                    item.error = None;
                    item.cancel_requested = false;
                    CancelOutcome::Confirmed
                }
                Ok(false) => {
                    item.cancel_requested = false;
                    CancelOutcome::NotActive
                }
                Err(error) => {
                    item.cancel_requested = false;
                    CancelOutcome::Failed(error)
                }
            }
        };
        match outcome {
            CancelOutcome::Confirmed => {
                let _ = self.pump_download_queue(cx);
            }
            CancelOutcome::Failed(error) => self.downloads.action_error = Some(error),
            CancelOutcome::NotActive => {}
        }
        cx.notify();
    }

    pub(crate) fn retry_download(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.snapshot.daemon_running {
            return;
        }
        let Some(index) = self.downloads.items.iter().position(|item| item.id == id) else {
            return;
        };
        if !matches!(
            self.downloads.items[index].phase,
            DownloadPhase::Failed | DownloadPhase::Cancelled
        ) {
            return;
        }
        let attempt = self.downloads.allocate_attempt();
        self.downloads.items[index].reset_for_run(attempt);
        self.downloads.action_error = None;
        self.downloads.notice = None;
        let _ = self.pump_download_queue(cx);
        cx.notify();
    }

    pub(crate) fn retry_failed_downloads(&mut self, cx: &mut Context<Self>) {
        if !self.snapshot.daemon_running {
            return;
        }
        let mut changed = false;
        for index in 0..self.downloads.items.len() {
            if self.downloads.items[index].phase == DownloadPhase::Failed {
                let attempt = self.downloads.allocate_attempt();
                self.downloads.items[index].reset_for_run(attempt);
                changed = true;
            }
        }
        if changed {
            self.downloads.action_error = None;
            self.downloads.notice = None;
            let _ = self.pump_download_queue(cx);
            cx.notify();
        }
    }

    pub(crate) fn clear_finished_downloads(&mut self, cx: &mut Context<Self>) {
        let before = self.downloads.items.len();
        self.downloads.items.retain(|item| !item.is_terminal());
        if self.downloads.items.len() != before {
            self.downloads.action_error = None;
            self.downloads.notice = None;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(id: &str, phase: DownloadTaskPhase, progress: Option<f32>) -> DownloadTaskStatus {
        DownloadTaskStatus {
            pubfileid: id.to_string(),
            status: "line".to_string(),
            account: "Auto".to_string(),
            phase,
            progress,
        }
    }

    #[test]
    fn parses_mixed_links_ids_duplicates_and_separators() {
        let raw = "1234567890, https://steamcommunity.com/sharedfiles/filedetails/?id=2222222222\n\
                   steam://url/CommunityFilePage/3333333333; 1234567890 \
                   http://www.steamcommunity.com/workshop/filedetails/?id=4444444444&l=english";
        let parsed = parse_download_input(raw);
        assert_eq!(
            parsed.ids,
            vec!["1234567890", "2222222222", "3333333333", "4444444444"]
        );
        assert_eq!(parsed.duplicates, 1);
        assert!(parsed.invalid.is_empty());
        assert_eq!(parsed.ids.len(), 4);
    }

    #[test]
    fn strips_wrapping_punctuation_and_accepts_schemeless_community_links() {
        let raw = "<https://steamcommunity.com/sharedfiles/filedetails/?id=1234567890>.\n\
                   (steamcommunity.com/sharedfiles/filedetails/?id=2222222222)\n\
                   `STEAM://url/CommunityFilePage/3333333333`";
        let parsed = parse_download_input(raw);
        assert_eq!(parsed.ids, vec!["1234567890", "2222222222", "3333333333"]);
        assert!(parsed.invalid.is_empty());
    }

    #[test]
    fn rejects_non_workshop_links_and_malformed_ids() {
        let raw = "https://example.com/sharedfiles/filedetails/?id=1234567890 \
                   https://steamcommunity.com/profiles/76561198000000000 \
                   https://steamcommunity.com/sharedfiles/filedetails/?id=123abc \
                   https://steamcommunity.com/sharedfiles/filedetails/?id=123&id=456 \
                   https://steamcommunity.com.evil.example/sharedfiles/filedetails/?id=1234567890 \
                   https://evil.example@steamcommunity.com/sharedfiles/filedetails/?id=1234567890 \
                   steam://run/431960 ../1234567890 999999999999999999999 goodword";
        let parsed = parse_download_input(raw);
        assert!(parsed.ids.is_empty());
        assert_eq!(parsed.invalid.len(), MAX_INVALID_SHOWN);
        assert_eq!(parsed.invalid_overflow, 2);
        assert!(parsed
            .invalid
            .iter()
            .any(|token| token.contains("example.com/sharedfiles/filedetails/?id=1234567890")));
        assert!(parsed
            .invalid
            .iter()
            .any(|token| token.contains("filedetails/?id=123abc")));

        // Leading zeros are kept verbatim, like the daemon's existing pubfile id sanitizer.
        let numeric = parse_download_input("000123");
        assert_eq!(numeric.ids, vec!["000123"]);
    }

    #[test]
    fn caps_unique_ids_and_keeps_invalid_tokens_bounded() {
        let raw = (1..=MAX_BATCH_ITEMS + 5)
            .map(|index| format!("{}", 100_000 + index))
            .collect::<Vec<_>>()
            .join(" ");
        let parsed = parse_download_input(&raw);
        assert_eq!(parsed.ids.len(), MAX_BATCH_ITEMS);
        assert_eq!(parsed.overflow, 5);
        let invalid = "x".repeat(500) + &" bad".repeat(20);
        let parsed_invalid = parse_download_input(&invalid);
        assert!(parsed_invalid
            .invalid
            .iter()
            .all(|token| token.chars().count() <= MAX_INVALID_TOKEN_CHARS + 1));
        assert_eq!(parsed_invalid.invalid.len(), MAX_INVALID_SHOWN);
        assert_eq!(parsed_invalid.invalid_overflow, 13);
    }

    #[test]
    fn queue_reuses_terminal_rows_and_skips_unfinished_ones() {
        let mut state = DownloadsState::default();
        let (queued, skipped) =
            state.queue_ids(&["111".to_string(), "222".to_string(), "111".to_string()]);
        assert_eq!((queued, skipped), (2, 1));
        state.items[0].begin_launch(999);
        state.items[1].phase = DownloadPhase::Completed;
        let (queued, skipped) = state.queue_ids(&["111".to_string(), "222".to_string()]);
        assert_eq!((queued, skipped), (1, 1));
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[0].phase, DownloadPhase::Launching);
        assert_eq!(state.items[1].phase, DownloadPhase::Pending);
    }

    #[test]
    fn task_map_updates_ignore_stale_snapshots_and_respect_terminal_states() {
        let mut item = DownloadItem::pending("111".to_string(), 5);
        assert!(!item.apply_task(&status("111", DownloadTaskPhase::Running, Some(20.0)), 10));
        item.phase = DownloadPhase::Queued;
        item.poll_after_seq = 5;
        assert!(!item.apply_task(&status("111", DownloadTaskPhase::Running, Some(20.0)), 5));
        assert!(item.apply_task(&status("111", DownloadTaskPhase::Running, Some(20.0)), 6));
        assert_eq!(item.phase, DownloadPhase::Running);
        assert_eq!(item.progress, Some(20.0));
        assert!(item.apply_task(&status("111", DownloadTaskPhase::Completed, Some(100.0)), 7));
        assert_eq!(item.phase, DownloadPhase::Completed);
        assert!(!item.apply_task(&status("111", DownloadTaskPhase::Running, Some(30.0)), 8));
        assert_eq!(item.phase, DownloadPhase::Completed);
    }

    #[test]
    fn missing_tasks_fail_only_after_three_fresh_polls() {
        let mut item = DownloadItem::pending("111".to_string(), 5);
        item.phase = DownloadPhase::Running;
        item.poll_after_seq = 10;
        assert!(!item.note_missing_task(10));
        assert!(!item.note_missing_task(11));
        assert!(!item.note_missing_task(12));
        assert_eq!(item.phase, DownloadPhase::Running);
        assert!(item.note_missing_task(13));
        assert_eq!(item.phase, DownloadPhase::Failed);
        assert_eq!(item.error, Some(DownloadError::Interrupted));
        assert!(!item.note_missing_task(14));
    }

    #[test]
    fn stats_and_overall_progress_reflect_real_completion() {
        let mut pending = DownloadItem::pending("1".to_string(), 1);
        pending.phase = DownloadPhase::Pending;
        let mut completed = DownloadItem::pending("2".to_string(), 2);
        completed.phase = DownloadPhase::Completed;
        let mut running = DownloadItem::pending("3".to_string(), 3);
        running.phase = DownloadPhase::Running;
        running.progress = Some(50.0);
        let mut failed = DownloadItem::pending("4".to_string(), 4);
        failed.phase = DownloadPhase::Failed;
        let items = vec![pending, completed, running, failed];
        let stats = DownloadStats::from_items(&items);
        assert_eq!(stats.total, 4);
        assert_eq!(stats.pending, 1);
        assert_eq!(stats.active, 1);
        assert_eq!(stats.completed, 1);
        assert_eq!(stats.failed, 1);
        assert!(stats.has_finished());
        let progress = stats.overall_progress(&items);
        let expected = (1.0 + 0.5 * 0.99) / 4.0 * 100.0;
        assert!((progress - expected).abs() < 0.001);
    }

    #[test]
    fn hydrates_only_active_daemon_tasks_once_and_interrupts_unfinished() {
        let mut tasks = HashMap::new();
        tasks.insert(
            "100".to_string(),
            status("100", DownloadTaskPhase::Running, Some(40.0)),
        );
        tasks.insert(
            "200".to_string(),
            status("200", DownloadTaskPhase::Completed, Some(100.0)),
        );
        tasks.insert(
            "300".to_string(),
            status("300", DownloadTaskPhase::Starting, Some(0.0)),
        );
        let mut state = DownloadsState::default();
        assert!(state.hydrate_active_tasks(&tasks));
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[0].id, "100");
        assert_eq!(state.items[0].phase, DownloadPhase::Running);
        assert_eq!(state.items[1].id, "300");
        assert!(!state.hydrate_active_tasks(&tasks));
        assert_eq!(
            state
                .items
                .iter()
                .filter(|item| item.is_slot_active())
                .count(),
            2
        );
        assert!(state.interrupt_unfinished());
        assert!(state
            .items
            .iter()
            .all(|item| item.phase == DownloadPhase::Failed
                && item.error == Some(DownloadError::Interrupted)));
        assert!(!state.has_work());
        assert!(!state.interrupt_unfinished());
    }

    #[test]
    fn notice_text_is_localized() {
        let notice = DownloadNotice::SomeActive(2);
        assert!(notice.text(Lang::En).contains('2'));
        assert!(notice.text(Lang::En).contains("Already"));
        assert_ne!(notice.text(Lang::Ru), notice.text(Lang::En));
        assert_ne!(notice.text(Lang::Zh), notice.text(Lang::En));
    }
}
