#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod allowance;
mod brand;
mod cli;
mod icons;
mod live_selection;
mod locale;
mod telemetry;
mod ui;
mod updates_panel;
use cli::{Application, Call, Cli, NodeSelection, Reply, Source};
use locale::Locale;
use rune::{
    App, AppHandle, AppSpec, CloseResponse, FileDialogOptions, QuitResponse, SecretInput, Tray,
    TrayEvent, TrayItem, TraySpec, Tx,
};
use std::{path::PathBuf, sync::mpsc, thread, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Nodes,
    Sources,
    Rules,
    Activity,
    Settings,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    Updates,
    Diagnostics,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum AppFilter {
    Selected,
    Running,
}

struct State {
    screen: Screen,
    section: SettingsSection,
    filter: AppFilter,
    search: rune::TextEdit,
    domain_tab: bool,
    browser: ui::browser_rules::Model,
    log_tab: bool,
    log: Vec<&'static str>,
    engine_log: Vec<telemetry::EngineEvent>,
    traffic: Option<Reply>,
    history: std::collections::VecDeque<(std::time::Instant, telemetry::Rate)>,
    node_filter: Option<String>,
    node_filter_open: bool,
    node_search: rune::TextEdit,
    telemetry_state: Option<telemetry::State>,
    telemetry_in_flight: bool,
    telemetry_scheduled: bool,
    foreground: bool,
    app: Option<AppHandle<Self>>,
    cli: Option<Cli>,
    tray_ready: bool,
    apps: Vec<Application>,
    running_inventory: Option<bool>,
    pending_app_rule: Option<(String, bool)>,
    subscription: SecretInput,
    status: Option<Reply>,
    sources: Option<Vec<Source>>,
    source_selection: Option<NodeSelection>,
    live_selection: live_selection::Status,
    live_note: &'static str,
    live_check_queued: bool,
    source_focus: Option<String>,
    source_form: bool,
    return_to_split_after_source: bool,
    provider: ui::provider_flow::Model,
    updater: updates_panel::Model,
    plan_details_for: Option<String>,
    source_label: rune::TextEdit,
    busy: bool,
    pending_quit: bool,
    render_fixture: bool,
    can_quit: bool,
    message: &'static str,
}

impl Default for State {
    fn default() -> Self {
        Self {
            screen: Screen::Rules,
            section: SettingsSection::Diagnostics,
            filter: AppFilter::Running,
            search: rune::TextEdit::new(""),
            domain_tab: false,
            browser: Default::default(),
            log_tab: false,
            log: vec![],
            engine_log: vec![],
            traffic: None,
            history: Default::default(),
            node_filter: None,
            node_filter_open: false,
            node_search: rune::TextEdit::new(""),
            telemetry_state: None,
            telemetry_in_flight: false,
            telemetry_scheduled: false,
            foreground: false,
            app: None,
            cli: None,
            tray_ready: false,
            apps: vec![],
            running_inventory: None,
            pending_app_rule: None,
            subscription: SecretInput::new(""),
            status: None,
            sources: None,
            source_selection: None,
            live_selection: Default::default(),
            live_note: "",
            live_check_queued: false,
            source_focus: None,
            source_form: false,
            return_to_split_after_source: false,
            provider: Default::default(),
            updater: Default::default(),
            plan_details_for: None,
            source_label: rune::TextEdit::new(""),
            busy: false,
            pending_quit: false,
            render_fixture: false,
            can_quit: false,
            message: "",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Update(updates_panel::Op),
    Browser(ui::browser_rules::Op),
    BrowserHandoff,
    Remote(ui::provider_flow::Operation),
    Refresh,
    Import,
    Sources,
    ImportSource,
    ImportPlan,
    SelectNode,
    Select,
    LocalStart,
    LocalStop,
    Quit,
}
struct Completion {
    primary: Result<Reply, &'static str>,
    status: Option<Result<Reply, &'static str>>,
    apps: Option<Result<Reply, &'static str>>,
    sources: Option<Result<Reply, &'static str>>,
}

impl State {
    fn ready(&self) -> bool {
        !self.busy && (self.cli.is_some() || self.render_fixture)
    }

    fn refresh(&mut self) {
        self.dispatch(Job::Refresh, Call::plain("status"));
        if self.screen == Screen::Nodes {
            self.refresh_running_exit();
        }
        self.poll_telemetry();
    }

    fn open_screen(&mut self, to: Screen) {
        if self.screen != to {
            if self.screen == Screen::Sources {
                self.return_to_split_after_source = false;
            }
            self.screen = to;
            self.traffic = None;
            self.history.clear();
            self.telemetry_state = None;
            ui::provider_flow::clear_input(self);
            self.message = "";
            self.poll_telemetry();
            if to == Screen::Rules && self.domain_tab && !self.render_fixture {
                ui::browser_rules::open(self);
            }
            if to == Screen::Nodes {
                self.refresh_running_exit();
            } else {
                self.live_selection = live_selection::Status::NotChecked;
                self.live_check_queued = false;
            }
        }
    }

    fn begin_first_source(&mut self) {
        if self.screen != Screen::Rules || !self.ready() {
            return;
        }
        self.open_screen(Screen::Sources);
        self.return_to_split_after_source = true;
        self.source_form = true;
        self.source_label = rune::TextEdit::new("");
    }

    fn open_activity_tab(&mut self, logs: bool) {
        if self.log_tab != logs {
            self.log_tab = logs;
            self.telemetry_state = None;
            self.poll_telemetry();
        }
    }

    fn telemetry_panel(&self) -> Option<telemetry::Panel> {
        if !self.foreground {
            return None;
        }
        match self.screen {
            Screen::Activity if self.log_tab => Some(telemetry::Panel::EngineLog),
            Screen::Activity => Some(telemetry::Panel::Traffic),
            _ => None,
        }
    }

    fn set_foreground(&mut self, visible: bool) {
        self.foreground = visible;
        if visible {
            self.poll_telemetry();
            if self.screen == Screen::Nodes {
                self.refresh_running_exit();
            } else if self.screen == Screen::Rules && self.domain_tab && !self.render_fixture {
                ui::browser_rules::open(self);
            }
        } else {
            self.live_selection = live_selection::Status::NotChecked;
            self.live_check_queued = false;
            ui::provider_flow::clear_input(self);
            self.traffic = None;
            self.history.clear();
            self.telemetry_state = None;
        }
    }

    fn poll_telemetry(&mut self) {
        if self.telemetry_in_flight || self.telemetry_scheduled {
            return;
        }
        let (Some(panel), Some(app), Some(cli)) =
            (self.telemetry_panel(), self.app.clone(), self.cli.clone())
        else {
            return;
        };
        self.telemetry_in_flight = true;
        thread::spawn(move || {
            let request = match panel {
                telemetry::Panel::Traffic => "diagnostics",
                telemetry::Panel::EngineLog => "diagnostic-logs",
            };
            let result = cli.call(Call::plain(request)).ok();
            let runner = app.clone();
            app.update(move |s, _| {
                s.telemetry_in_flight = false;
                if s.telemetry_panel() != Some(panel) {
                    s.poll_telemetry();
                    return;
                }
                let state = result
                    .as_ref()
                    .map(telemetry::state)
                    .unwrap_or(telemetry::State::Unavailable);
                // The CLI can stop or restart this same listener while the window is open.
                // A stale or unverified observation must not leave a green stop button.
                let mut result = result;
                if !s.busy && panel == telemetry::Panel::Traffic {
                    if let Some(status) = s.status.as_mut() {
                        status.local_listener = result
                            .as_mut()
                            .and_then(|r| r.local_listener.take())
                            .filter(|l| l.known());
                    }
                }
                s.telemetry_state = Some(state);
                if state == telemetry::State::Observed {
                    match panel {
                        telemetry::Panel::Traffic => {
                            if let Some(r) = result.as_ref().and_then(|v| v.rate.as_ref()) {
                                let now = std::time::Instant::now();
                                while s.history.front().is_some_and(|(at, _)| {
                                    now.saturating_duration_since(*at) > Duration::from_secs(60)
                                }) || s.history.len() >= 64
                                {
                                    s.history.pop_front();
                                }
                                s.history.push_back((now, r.clone()));
                            }
                            s.traffic = result;
                        }
                        telemetry::Panel::EngineLog => {
                            if let Some(reply) = result {
                                s.engine_log.extend(reply.events.into_iter().take(24));
                                if s.engine_log.len() > 72 {
                                    s.engine_log.drain(..s.engine_log.len() - 72);
                                }
                            }
                        }
                    }
                    s.telemetry_scheduled = true;
                    thread::spawn(move || {
                        // At most one outstanding request, no child process while hidden.
                        thread::sleep(Duration::from_secs(2));
                        runner.update(|s, _| {
                            s.telemetry_scheduled = false;
                            s.poll_telemetry();
                        });
                    });
                } else {
                    s.history.clear();
                    s.traffic = None;
                }
            });
        });
    }

    fn choose_source(&mut self, source: &str) {
        if !self.ready() {
            return;
        }
        let source = source.trim();
        if source.is_empty() {
            self.message = "Enter a subscription address or choose a local file.";
        } else if source.len() > 16 * 1024 || source.contains(['\n', '\r', '\0']) {
            self.message = "Use one subscription address or local file path.";
        } else {
            #[derive(serde::Serialize)]
            struct Import<'a> {
                source: &'a str,
            }
            match Call::json("import", Import { source }) {
                Ok(call) => self.dispatch(Job::Import, call),
                Err(error) => self.message = error,
            }
        }
    }

    fn import_field(&mut self) {
        // Secret input does not expose contents to accessibility, undo history or screenshots.
        // Transfer it only to the child's stdin and clear the field immediately after submission.
        let secret = self.subscription.take_secret();
        secret.expose_secret(|value| self.choose_source(value));
    }

    fn import_file(&mut self, tx: &mut Tx) {
        tx.open_file(
            FileDialogOptions {
                title: Locale::system().text("Import a Slyne subscription").into(),
                ..FileDialogOptions::default()
            }
            .add_to_recent(false),
            |s: &mut State, result, _| match result {
                Ok(Some(path)) => match path.to_str() {
                    Some(source) => s.choose_source(source),
                    None => s.message = "Use a file path that can be represented as text.",
                },
                Ok(None) => (),
                Err(_) => {
                    s.message =
                        "Could not open the file chooser. You can paste a local path instead."
                }
            },
        );
    }

    fn source_dialog(&mut self, tx: &mut Tx, source_id: Option<String>) {
        let label = source_id
            .as_ref()
            .and_then(|id| self.sources.as_ref()?.iter().find(|s| &s.id == id))
            .map(|source| source.label.clone())
            .unwrap_or_else(|| self.source_label.text.trim().to_owned());
        if !valid_source_label(&label) {
            self.message = "Use a name of up to 120 bytes: letters, numbers, spaces, -_.().";
            return;
        }
        let source_id = source_id.unwrap_or_else(|| {
            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            format!("source-{epoch:x}")
        });
        tx.open_file(
            FileDialogOptions {
                title: Locale::system().text("Choose a subscription file").into(),
                ..FileDialogOptions::default()
            }
            .add_to_recent(false),
            move |s: &mut State, result, _| match result {
                Ok(Some(path)) if path.is_absolute() => match path.to_str() {
                    Some(source) => match Call::json(
                        "source-import",
                        serde_json::json!({
                            "source_id": source_id, "label": label, "source": source
                        }),
                    ) {
                        Ok(call) => {
                            s.source_focus = Some(source_id.clone());
                            s.dispatch(Job::ImportSource, call);
                        }
                        Err(err) => s.message = err,
                    },
                    None => s.message = "Use a file path that can be represented as text.",
                },
                Ok(Some(_)) => s.message = "Choose an absolute file path.",
                Ok(None) => (),
                Err(_) => s.message = "Could not open the file chooser.",
            },
        );
    }

    fn plan_dialog(&mut self, tx: &mut Tx, source_id: String) {
        if !self.ready() {
            return;
        }
        let Some(source) = self
            .sources
            .as_ref()
            .and_then(|v| v.iter().find(|f| f.id == source_id))
        else {
            return;
        };
        if source.allowance.is_none() {
            return;
        }
        tx.open_file(
            FileDialogOptions {
                title: Locale::system()
                    .text("Choose provider plan metadata")
                    .into(),
                ..FileDialogOptions::default()
            }
            .add_to_recent(false),
            move |s: &mut State, result, _| match result {
                Ok(Some(path)) if path.is_absolute() => match path.to_str() {
                    Some(file) => match Call::json(
                        "source-allowance",
                        serde_json::json!({"source_id":source_id,"metadata_file":file}),
                    ) {
                        Ok(call) => s.dispatch(Job::ImportPlan, call),
                        Err(e) => s.message = e,
                    },
                    None => s.message = "Use a file path that can be represented as text.",
                },
                Ok(Some(_)) => s.message = "Choose an absolute file path.",
                Ok(None) => (),
                Err(_) => s.message = "Could not open the file chooser.",
            },
        );
    }

    fn refresh_running_exit(&mut self) {
        if self.screen != Screen::Nodes || !self.foreground || self.pending_quit {
            return;
        }
        if self.busy {
            self.live_check_queued = true;
            return;
        }
        self.dispatch_live(live_selection::Work::Check);
    }

    fn use_running_exit(&mut self, action: live_selection::Apply) {
        if self.screen != Screen::Nodes || !self.foreground || !self.ready() || self.pending_quit {
            return;
        }
        if self.live_selection.apply(&action.target).as_ref() != Some(&action) {
            self.live_note = "Running selection changed. Review it before trying again.";
            return;
        }
        self.dispatch_live(live_selection::Work::Apply(action));
    }

    fn dispatch_live(&mut self, work: live_selection::Work) {
        if self.busy {
            return;
        }
        let (Some(app), Some(cli)) = (self.app.clone(), self.cli.clone()) else {
            self.live_selection = live_selection::Status::Unavailable;
            return;
        };
        self.busy = true;
        self.live_check_queued = false;
        self.live_note = "";
        self.live_selection = work.pending();
        thread::spawn(move || {
            let reply = work.run(&cli);
            app.update(move |s, _| {
                s.busy = false;
                if s.pending_quit {
                    s.dispatch(Job::Quit, Call::plain("listener-stop"));
                } else if s.foreground && s.screen == Screen::Nodes {
                    s.live_selection = reply.status;
                    s.live_note = reply.note;
                    if s.live_check_queued {
                        s.refresh_running_exit();
                    }
                }
            });
        });
    }

    fn select_node(&mut self, source_id: &str, node_id: &str) {
        match Call::json(
            "node-select",
            serde_json::json!({ "source_id": source_id, "node_id": node_id }),
        ) {
            Ok(call) => self.dispatch(Job::SelectNode, call),
            Err(err) => self.message = err,
        }
    }

    fn select(&mut self, path: &str, enabled: bool) {
        if self.busy || self.app.is_none() || self.cli.is_none() {
            return;
        }
        match Call::json(
            "select",
            serde_json::json!({"path": path, "enabled": enabled}),
        ) {
            Ok(call) => {
                self.pending_app_rule = Some((path.to_owned(), enabled));
                self.dispatch(Job::Select, call);
            }
            Err(error) => self.message = error,
        }
    }

    fn dispatch(&mut self, job: Job, call: Call) {
        if self.busy {
            return;
        }
        let (Some(app), Some(cli)) = (self.app.clone(), self.cli.clone()) else {
            self.message = "The Slyne command-line companion is unavailable.";
            return;
        };
        self.busy = true;
        self.message = "Working…";
        thread::spawn(move || {
            let primary = cli.call(call);
            let status = if matches!(
                job,
                Job::Refresh
                    | Job::Quit
                    | Job::Sources
                    | Job::SelectNode
                    | Job::Select
                    | Job::Browser(ui::browser_rules::Op::Trace | ui::browser_rules::Op::Delete)
                    | Job::Update(_)
                    | Job::BrowserHandoff
            ) {
                None
            } else {
                Some(cli.call(Call::plain("status")))
            };
            let apps =
                matches!(job, Job::Refresh | Job::Select).then(|| cli.call(Call::plain("apps")));
            let sources = (job == Job::Refresh).then(|| cli.call(Call::plain("sources")));
            app.update(move |s, tx| {
                s.finish(
                    job,
                    Completion {
                        primary,
                        status,
                        apps,
                        sources,
                    },
                    tx,
                )
            });
        });
    }

    fn finish(&mut self, job: Job, outcome: Completion, tx: &mut Tx) {
        self.busy = false;
        let success = outcome.primary.as_ref().is_ok_and(|r| r.ok);
        let intent_confirmed = if job == Job::Select {
            let receipt = outcome.primary.as_ref().is_ok_and(Reply::saved_app_intent);
            let persisted = outcome.apps.as_ref().and_then(|a| a.as_ref().ok())
                .filter(|r| r.ok && r.schema == Some(1)).and_then(|r| r.apps.as_ref());
            let requested = self.pending_app_rule.take();
            receipt && requested.zip(persisted).is_some_and(|((path, enabled), apps)| {
                apps.iter().any(|a| a.selected && same_app_path(&a.path, &path)) == enabled
            })
        } else {
            false
        };
        let remote_ok = outcome
            .primary
            .as_ref()
            .ok()
            .is_some_and(|r| ui::provider_flow::confirmed(&self.provider, r));
        self.message = match (&outcome.primary, job) {
            (_, Job::Update(op)) => self
                .updater
                .finish(op, outcome.primary.as_ref().map_err(|e| *e)),
            (_, Job::Remote(op)) => {
                ui::provider_flow::result(self, op, outcome.primary.as_ref().map_err(|e| *e))
            }
            (_, Job::BrowserHandoff) => ui::browser_rules::finish_handoff(
                self,
                outcome.primary.as_ref().map_err(|e| *e),
                tx,
            ),
            (_, Job::Browser(op)) => self
                .browser
                .finish(op, outcome.primary.as_ref().map_err(|e| *e)),
            (Err(error), _) => error,
            (Ok(r), Job::LocalStart)
                if success && r.local_listener.as_ref().is_some_and(|l| l.on()) =>
            {
                "Local proxy started."
            }
            (Ok(r), Job::LocalStop)
                if success
                    && r.local_listener
                        .as_ref()
                        .is_some_and(|l| l.known() && !l.running && l.state == "stopped") =>
            {
                "Local proxy stopped."
            }
            (Ok(r), Job::LocalStart | Job::LocalStop) => match r.browser_wire.error.as_deref() {
                Some("browser_profile_changed") => {
                    "The saved browser rules changed. Read the profile again."
                }
                Some("port_busy") => "That local port is already in use.",
                Some("engine_unavailable") => {
                    "Mihomo was not found. Check the core path in your settings file."
                }
                Some("source_not_ready") => "Choose a usable exit before starting the local proxy.",
                Some("listener_session_changed") => {
                    "The local session changed. Check its status before stopping."
                }
                _ => "The local proxy change was not confirmed. Check its status.",
            },
            (Ok(_), Job::Import) if success => "Subscription imported.",
            (Ok(_), Job::Sources) if success => "",
            (Ok(_), Job::ImportSource) if success => "Source saved.",
            (Ok(_), Job::ImportPlan) if success => "Plan metadata imported.",
            (Ok(_), Job::SelectNode) if success => "Node preference saved.",
            (Ok(_), Job::Select) if intent_confirmed => "App rule saved. Existing traffic unchanged.",
            (Ok(_), Job::Select) => "Could not confirm the saved app rule. Refresh to check.",
            (Ok(_), Job::Refresh | Job::Quit) if success => "",
            (Ok(_), _) => "Slyne could not complete this request.",
        };
        if !self.message.is_empty() && self.message != "Working…" {
            if self.log.len() >= 96 {
                self.log.remove(0);
            }
            self.log.push(self.message);
        }
        let adding_source = job == Job::ImportSource
            || (job == Job::Remote(ui::provider_flow::Operation::Add) && remote_ok);
        let inventory = if matches!(
            job,
            Job::Sources | Job::ImportSource | Job::ImportPlan | Job::SelectNode | Job::Remote(_)
        ) {
            outcome.primary.as_ref().ok()
        } else {
            outcome.sources.as_ref().and_then(|v| v.as_ref().ok())
        };
        let mut first_source_ready = false;
        if let Some(reply) = inventory.filter(|r| {
            r.ok && r.sources.is_some() && (!matches!(job, Job::Remote(_)) || remote_ok)
        }) {
            self.provider.caps = reply.source_capabilities;
            self.sources = reply.sources.clone();
            self.source_selection = reply.selection.clone();
            first_source_ready = adding_source
                && reply.sources.as_ref().is_some_and(|a| a.iter().any(|s| !s.nodes.is_empty()));
            if adding_source {
                self.source_form = false;
                self.source_label = rune::TextEdit::new("");
            }
        }
        if matches!(job, Job::Remote(_)) {
            self.provider.pending = None;
        }
        if let Some(status) = outcome.status {
            self.status = status.ok();
        } else if matches!(job, Job::Refresh | Job::Quit) {
            self.status = outcome.primary.ok();
        }
        if let Some(apps) = outcome.apps {
            match apps {
                Ok(r) if r.ok && r.apps.is_some() => {
                    self.running_inventory = Some(r.running_inventory.as_deref() == Some("available"));
                    self.apps = r.apps.unwrap_or_default();
                    // Changing one preference shouldn't move any row under the pointer.
                    self.apps.sort_by_cached_key(|a| (a.name.to_lowercase(), a.path.clone()));
                }
                _ => {
                    self.running_inventory = Some(false);
                    for a in &mut self.apps {
                        a.running = false;
                    }
                    self.message = "Could not refresh the application list.";
                }
            }
        }
        if self.return_to_split_after_source && self.screen == Screen::Sources
            && (first_source_ready || (job == Job::Import && success
                && self.status.as_ref().is_some_and(|r| r.ok && r.subscription_configured)))
        {
            let receipt = self.message;
            self.domain_tab = false;
            self.open_screen(Screen::Rules);
            self.message = receipt;
        }
        if job == Job::Quit {
            self.pending_quit = false;
            if success {
                self.can_quit = true;
                tx.quit();
            } else if let Some(app) = &self.app {
                app.open();
            }
        } else if self.pending_quit {
            self.dispatch(Job::Quit, Call::plain("listener-stop"));
        } else if self.live_check_queued {
            self.refresh_running_exit();
        }
    }

    fn request_quit(&mut self) -> QuitResponse {
        if self.can_quit || self.cli.is_none() {
            return QuitResponse::Quit;
        }
        self.pending_quit = true;
        if !self.busy {
            self.dispatch(Job::Quit, Call::plain("listener-stop"));
        }
        QuitResponse::Defer
    }
}

fn same_app_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn valid_source_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 120
        && label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'))
}

fn main() {
    let packaged_preview = cfg!(target_os = "windows")
        && option_env!("RELAY_DESKTOP_WINDOWS_PACKAGE_PREVIEW").is_some();
    let (app_id, app_name) = if packaged_preview {
        ("io.relayrs.desktop.preview", "Slyne Preview")
    } else {
        ("io.relayrs.desktop", "Slyne")
    };
    let lang = Locale::system();
    let app_name = lang.text(app_name);
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let config = args
        .windows(2)
        .find(|p| p[0] == "--config")
        .map(|p| PathBuf::from(&p[1]))
        .or_else(|| {
            if packaged_preview {
                let data = std::env::var_os("LOCALAPPDATA")
                    .unwrap_or_else(|| std::env::temp_dir().into_os_string());
                Some(
                    PathBuf::from(data)
                        .join("RelayRSPreview")
                        .join("relay.toml"),
                )
            } else {
                None
            }
        });
    let headless = cfg!(feature = "preview")
        && args.iter().any(|a| {
            matches!(
                a.to_str(),
                Some("--snap" | "--tree" | "--script" | "--list-scenes")
            )
        });
    if !headless && !rune::single_instance(app_id) {
        return;
    }
    if !headless {
        brand::setup_window_icon();
    }
    let app = App::new(AppSpec::<State> {
        scenes: if headless {
            &[
                ("inactive-preview", |s| {
                    preview_fixture(s, "unavailable", false, false)
                }),
                ("routing", |s| preview_fixture(s, "app-routing", true, true)),
                ("connection", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.screen = Screen::Sources;
                }),
                ("rules", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.screen = Screen::Rules;
                }),
                ("activity", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.screen = Screen::Activity;
                }),
                ("providers", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.screen = Screen::Sources;
                    s.sources = Some(vec![
                        cli::Source {
                            allowance: None,
                            id: "work".into(),
                            label: "Work".into(),
                            nodes: vec![
                                cli::Node {
                                    id: "central".into(),
                                    label: "Central".into(),
                                },
                                cli::Node {
                                    id: "edge".into(),
                                    label: "East".into(),
                                },
                            ],
                        },
                        cli::Source {
                            allowance: None,
                            id: "personal".into(),
                            label: "Personal".into(),
                            nodes: vec![cli::Node {
                                id: "central".into(),
                                label: "Central".into(),
                            }],
                        },
                    ]);
                    s.source_selection = Some(cli::NodeSelection {
                        source_id: "work".into(),
                        node_id: "central".into(),
                        state: "available".into(),
                    });
                }),
                ("domain-rules", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.screen = Screen::Rules;
                    s.domain_tab = true;
                }),
                ("logs", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.screen = Screen::Activity;
                    s.log_tab = true;
                }),
                ("failed", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.status = None;
                    s.message = "Could not reach Slyne.";
                }),
            ]
        } else {
            &[]
        },
        min_size: Some((675.0, 480.0)),
        ..AppSpec::new(app_name, (1024.0, 680.0), State::default, ui::view)
    })
    .on_visibility(|s, visible, _| s.set_foreground(visible))
    .on_close_request(|s, tx| {
        s.set_foreground(false);
        if s.tray_ready {
            s.subscription = SecretInput::new("");
            // Closing releases the window; the process and the Slyne service remain alive.
            CloseResponse::Close
        } else {
            if s.request_quit() == QuitResponse::Quit {
                tx.quit();
            }
            CloseResponse::Defer
        }
    })
    .on_quit_request(|s, _| s.request_quit());

    if headless {
        // Integration replay opts in with an explicit fixture file and an adjacent test
        // companion. The default renderer remains disconnected; release builds omit preview.
        if args.iter().any(|a| a == "--ui-test-companion") {
            let Some(config) = config.filter(|p| p.is_absolute() && p.is_file()) else {
                eprintln!("UI replay requires an explicit, existing absolute --config fixture");
                std::process::exit(2);
            };
            let receiver = app.handle();
            let handle = receiver.clone();
            app.on_ready(move |_| {
                let config = config.clone();
                let handle = handle.clone();
                receiver.update(move |state, _| match Cli::adjacent(Some(config)) {
                    Ok(cli) => {
                        state.cli = Some(cli);
                        state.app = Some(handle);
                        state.foreground = true;
                        state.refresh();
                    }
                    Err(err) => state.message = err,
                });
            })
            .run();
        } else {
            app.run();
        }
        return;
    }
    let handle = app.handle();
    let tray_handle = handle.clone();
    let tray = Tray::new(
        TraySpec::new(app_id, app_name, brand::tray_icon())
            .tooltip(app_name)
            .menu(vec![
                TrayItem::action("open", lang.text("Open Slyne")),
                TrayItem::Separator,
                TrayItem::action("quit", lang.text("Stop local proxy and quit")),
            ]),
        move |event| match event {
            TrayEvent::Activate { token } => {
                if let Some(token) = token {
                    tray_handle.activate(token);
                } else {
                    tray_handle.open();
                }
                tray_handle.update(|s, _| s.refresh());
            }
            TrayEvent::Menu(id) if id == "open" => {
                tray_handle.open();
                tray_handle.update(|s, _| s.refresh());
            }
            TrayEvent::Menu(id) if id == "quit" => tray_handle.update(|s, tx| {
                // Force-quit bypasses quit-request hooks, and the main window may already be
                // closed. Route the stop through the retained app runtime explicitly.
                if s.request_quit() == QuitResponse::Quit {
                    tx.quit();
                }
            }),
            TrayEvent::HostChanged(shown) => tray_handle.update(move |s, _| s.tray_ready = shown),
            _ => {}
        },
    )
    .ok();
    let tray_exists = tray.is_some();
    let tray_ready = tray.as_ref().and_then(Tray::host_shown).unwrap_or(false);
    let (sender, receiver) = mpsc::sync_channel(1);
    let init_handle = handle.clone();
    thread::spawn(move || {
        if receiver.recv().is_err() {
            return;
        }
        init_handle.update(move |s, _| {
            s.tray_ready = tray_ready;
            match Cli::adjacent(config) {
                Ok(cli) => s.cli = Some(cli),
                Err(error) => s.message = error,
            }
            s.app = Some(handle);
            s.foreground = true;
            if s.cli.is_some() {
                s.refresh();
            }
        });
    });
    let app = if tray_exists {
        app.keep_running().release_gpu_when_closed()
    } else {
        app
    };
    app.args(std::iter::empty())
        .on_ready(move |_| {
            let _ = sender.try_send(());
        })
        .run();
    drop(tray);
}

fn preview_fixture(s: &mut State, mode: &str, running: bool, subscription: bool) {
    s.render_fixture = true;
    s.running_inventory = Some(true);
    s.status = Some(Reply {
        ok: true,
        running,
        mode: mode.into(),
        schema: Some(1),
        apps: None,
        subscription_configured: subscription,
        ..Reply::default()
    });
    s.apps = [
        (
            "ChatGPT.exe",
            r"C:\Program Files\WindowsApps\OpenAI.Codex_fixture\ChatGPT.exe",
            true,
            true,
        ),
        ("Firefox.exe", r"C:\Apps\Firefox.exe", true, true),
        ("Obsidian.exe", r"C:\Apps\Obsidian.exe", true, false),
        ("Windows Terminal.exe", r"C:\Apps\Terminal.exe", true, true),
        ("Linear.exe", r"C:\Apps\Linear.exe", false, true),
        ("Editor.exe", r"C:\Apps\Editor.exe", false, false),
    ]
    .into_iter()
    .map(|(name, path, selected, running)| Application {
        name: name.into(),
        path: path.into(),
        selected,
        running,
    })
    .collect();
}
