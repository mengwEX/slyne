#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod cli;
use cli::{Application, Call, Cli, Reply};
use rune::{
    App, AppHandle, AppSpec, CloseResponse, Cx, El, FileDialogOptions, QuitResponse, ScrollSpec,
    SecretInput, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, col, el, oklch, row,
    secret_input, text,
    tok::{self, Theme, type_},
};
use std::{path::PathBuf, sync::mpsc, thread};

struct State {
    app: Option<AppHandle<Self>>,
    cli: Option<Cli>,
    tray_ready: bool,
    apps: Vec<Application>,
    subscription: SecretInput,
    status: Option<Reply>,
    busy: bool,
    pending_quit: bool,
    can_quit: bool,
    message: &'static str,
    update_message: String,
    update_available: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            app: None,
            cli: None,
            tray_ready: false,
            apps: vec![],
            subscription: SecretInput::new(""),
            status: None,
            busy: false,
            pending_quit: false,
            can_quit: false,
            message: "",
            update_message: String::new(),
            update_available: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Refresh,
    Import,
    Select,
    Start,
    Stop,
    Quit,
    UpdateCheck,
    UpdateStage,
}
struct Completion {
    primary: Result<Reply, &'static str>,
    status: Option<Result<Reply, &'static str>>,
    apps: Option<Result<Reply, &'static str>>,
}

impl State {
    fn ready(&self) -> bool {
        !self.busy && self.cli.is_some()
    }

    fn refresh(&mut self) {
        self.dispatch(Job::Refresh, Call::plain("status"));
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
                title: "Import a Relay subscription".into(),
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

    fn choose_installer(&mut self, tx: &mut Tx) {
        tx.open_file(
            FileDialogOptions {
                title: "Verify a Relay Preview installer".into(),
                ..FileDialogOptions::default()
            }.add_to_recent(false),
            |s: &mut State, value, _| match value {
                Ok(Some(path)) => match path.to_str() {
                    Some(path) => match Call::json("update-stage", serde_json::json!({"path": path})) {
                        Ok(call) => s.dispatch(Job::UpdateStage, call),
                        Err(e) => s.message = e,
                    },
                    None => s.message = "Choose an installer with a text-compatible path.",
                },
                Ok(None) => (),
                Err(_) => s.message = "Could not open the installer picker.",
            },
        );
    }

    fn describe_update(&mut self, reply: &Result<Reply, &'static str>) {
        self.update_available = false;
        self.update_message = match reply {
            Ok(r) if r.ok => {
                let current = r.current_version.as_deref().unwrap_or("unknown");
                let available = r.available_version.as_deref().unwrap_or("unknown");
                match r.update_state.as_deref() {
                    Some("not_configured") =>
                        "No trusted update source configured. No network request was made.".into(),
                    Some("unsupported_install") =>
                        "Verified update staging is not available for this installer.".into(),
                    Some("current") => format!("You're on the current version ({current})."),
                    Some("feed_is_older") => format!("Installed {current}; the source is older ({available})."),
                    Some("available") => {
                        self.update_available = true;
                        format!("Version {available} is available. Choose its installer to verify.")
                    }
                    Some("verified") => {
                        self.update_available = true;
                        format!("Verified. Open the installer manually: {}",
                            r.staged_installer.as_deref().unwrap_or("verified-updates"))
                    }
                    _ => "The update response was unavailable.".into(),
                }
            }
            _ => "Update information or installer verification failed.".into(),
        };
    }

    fn select(&mut self, path: &str, enabled: bool) {
        match Call::json(
            "select",
            serde_json::json!({"path": path, "enabled": enabled}),
        ) {
            Ok(call) => self.dispatch(Job::Select, call),
            Err(error) => self.message = error,
        }
    }

    fn dispatch(&mut self, job: Job, call: Call) {
        if self.busy {
            return;
        }
        let (Some(app), Some(cli)) = (self.app.clone(), self.cli.clone()) else {
            self.message = "The Relay command-line companion is unavailable.";
            return;
        };
        self.busy = true;
        self.message = "Working…";
        thread::spawn(move || {
            let primary = cli.call(call);
            let status = if matches!(job, Job::Refresh | Job::Quit | Job::UpdateCheck | Job::UpdateStage) {
                None
            } else {
                Some(cli.call(Call::plain("status")))
            };
            let apps =
                matches!(job, Job::Refresh | Job::Select).then(|| cli.call(Call::plain("apps")));
            app.update(move |s, tx| {
                s.finish(
                    job,
                    Completion {
                        primary,
                        status,
                        apps,
                    },
                    tx,
                )
            });
        });
    }

    fn finish(&mut self, job: Job, outcome: Completion, tx: &mut Tx) {
        self.busy = false;
        let success = outcome.primary.as_ref().is_ok_and(|r| r.ok);
        if matches!(job, Job::UpdateCheck | Job::UpdateStage) {
            self.message = "";
            self.describe_update(&outcome.primary);
            if self.pending_quit {
                self.dispatch(Job::Quit, Call::plain("stop"));
            }
            return;
        }
        self.message = match (&outcome.primary, job) {
            (Err(error), _) => error,
            (Ok(r), Job::Start) if r.mode == "unavailable" => {
                "App routing is unavailable on this installation."
            }
            (Ok(_), Job::Start) if success => "App routing was requested.",
            (Ok(_), Job::Stop) if success => "App routing stopped.",
            (Ok(_), Job::Import) if success => "Subscription imported.",
            (Ok(_), Job::Select) if success => "Selection saved.",
            (Ok(_), Job::Refresh | Job::Quit) if success => "",
            (Ok(_), _) => "Relay could not complete this request.",
        };
        if let Some(status) = outcome.status {
            self.status = status.ok();
        } else if matches!(job, Job::Refresh | Job::Quit) {
            self.status = outcome.primary.ok();
        }
        if let Some(apps) = outcome.apps {
            match apps {
                Ok(r) if r.ok && r.apps.is_some() => {
                    self.apps = r.apps.unwrap_or_default();
                    self.apps
                        .sort_by_key(|a| (!a.selected, !a.running, a.name.to_lowercase()));
                }
                _ => self.message = "Could not refresh the application list.",
            }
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
            self.dispatch(Job::Quit, Call::plain("stop"));
        }
    }

    fn request_quit(&mut self) -> QuitResponse {
        if self.can_quit || self.cli.is_none() {
            return QuitResponse::Quit;
        }
        self.pending_quit = true;
        if !self.busy {
            self.dispatch(Job::Quit, Call::plain("stop"));
        }
        QuitResponse::Defer
    }
}

fn button(
    id: &'static str,
    title: &'static str,
    t: Theme,
    enabled: bool,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let base = row()
        .key(id)
        .role("button")
        .label(title)
        .focusable(enabled)
        .disabled(!enabled)
        .h(36.0)
        .px(12.0)
        .center()
        .radius(9.0)
        .fill(t.control_off)
        .border(1.0, t.card_border)
        .child(text(title).font(type_::LABEL).color(if enabled {
            t.text
        } else {
            t.text_secondary
        }));
    if enabled {
        base.hover(t.hover).on_press(action)
    } else {
        base
    }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let green = oklch(if dark { 0.77 } else { 0.49 }, 0.14, 164.0);
    let active = s.status.as_ref().is_some_and(Reply::active);
    let status = if active {
        "Routing selected applications"
    } else {
        match &s.status {
            None => "Routing status unknown",
            Some(r) if !r.ok => "Routing status unavailable",
            Some(r) if r.mode == "unavailable" => "App routing unavailable",
            Some(_) => "Routing stopped",
        }
    };
    let ready = s.ready();
    let caption = |label: &'static str| text(label).font(type_::LABEL).color(t.text_secondary);
    let header = row()
        .w_full()
        .justify_between()
        .center_y()
        .child(
            col()
                .gap(5.0)
                .child(text("Relay RS").font(type_::TITLE).color(t.text))
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(el().size(7.0, 7.0).radius(4.0).fill(if active {
                            green
                        } else {
                            t.text_secondary
                        }))
                        .child(text(status).font(type_::BODY).color(if active {
                            green
                        } else {
                            t.text_secondary
                        })),
                ),
        )
        .child(button(
            "power",
            if active {
                "Stop routing"
            } else {
                "Start routing"
            },
            t,
            ready,
            move |s, _| {
                if active {
                    s.dispatch(Job::Stop, Call::plain("stop"));
                } else {
                    s.dispatch(Job::Start, Call::plain("start"));
                }
            },
        ));
    let subscription = col()
        .w_full()
        .gap(8.0)
        .child(caption("SUBSCRIPTION"))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    el().grow(1.0)
                        .min_w(0.0)
                        .h(36.0)
                        .px(12.0)
                        .center_y()
                        .radius(9.0)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .child(
                            secret_input(&s.subscription, type_::BODY)
                                .key("subscription")
                                .label("Subscription address or local path")
                                .placeholder("Subscription address", t.text_secondary)
                                .color(t.text)
                                .on_secret_edit(|s: &mut State| &mut s.subscription),
                        ),
                )
                .child(button("import", "Import", t, ready, |s, _| {
                    s.import_field()
                }))
                .child(button(
                    "choose-subscription",
                    "Choose file…",
                    t,
                    ready,
                    State::import_file,
                )),
        );

    let mut apps = col().key("app-list").w_full().gap(4.0);
    if s.apps.is_empty() {
        apps = apps.child(
            text("No applications listed. Choose an app file or refresh.")
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    }
    for (i, app) in s.apps.iter().enumerate() {
        let path = app.path.clone();
        let selected = app.selected;
        let name = app.name.clone();
        let meta = if app.running {
            "Running"
        } else {
            "Not running"
        };
        let mut item = row()
            .key(format!("app-{i}"))
            .w_full()
            .h(45.0)
            .px(12.0)
            .gap(10.0)
            .center_y()
            .radius(9.0)
            .fill(t.card)
            .border(1.0, t.card_border)
            .role("switch")
            .label(name.clone())
            .checked(selected)
            .focusable(ready)
            .disabled(!ready)
            .child(
                row()
                    .size(30.0, 18.0)
                    .radius(9.0)
                    .center_y()
                    .fill(if selected { green } else { t.control_off })
                    .child(
                        el().size(12.0, 12.0)
                            .radius(6.0)
                            .fill(t.knob)
                            .absolute(if selected { 15.0 } else { 3.0 }, 3.0),
                    ),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(name).font(type_::BODY).color(t.text).truncate_fade())
                    .child(
                        text(app.path.clone())
                            .font(type_::LABEL)
                            .color(t.text_secondary)
                            .truncate_fade(),
                    ),
            )
            .child(text(meta).font(type_::LABEL).color(t.text_secondary));
        if ready {
            item = item
                .hover(t.hover)
                .on_press(move |s: &mut State| s.select(&path, !selected));
        }
        apps = apps.child(item);
    }
    let applications = col().key("apps").w_full().grow(1.0).min_h(0.0).gap(7.0)
        .child(row().w_full().gap(8.0).center_y()
            .child(caption("APPLICATIONS").grow(1.0))
            .child(button("add-app", "Choose app…", t, ready, |_, tx| {
                tx.open_file(FileDialogOptions { title: "Select an application".into(), ..FileDialogOptions::default() }, |s: &mut State, answer, _| match answer {
                    Ok(Some(path)) => match path.to_str() {
                        Some(path) => s.select(path, true),
                        None => s.message = "Use an application path that can be represented as text.",
                    },
                    Ok(None) => (),
                    Err(_) => s.message = "Could not open the application picker. Select from the running list.",
                });
            }))
            .child(button("refresh", "Refresh", t, ready, |s, _| s.refresh())))
        .child(caption("Changes apply to new connections. Relay skips unselected apps."))
        .child(apps.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0));
    let updates = col()
        .w_full()
        .gap(7.0)
        .child(row().w_full().gap(8.0).center_y()
            .child(caption("UPDATES").grow(1.0))
            .child(button("check-update", "Check for updates", t, ready, |s, _| {
                s.dispatch(Job::UpdateCheck, Call::plain("update-check"));
            }))
            .child(button("stage-update", "Verify installer…", t, ready && s.update_available, |s, tx| {
                s.choose_installer(tx);
            })))
        .child(text(s.update_message.clone()).font(type_::LABEL).color(t.text_secondary).truncate_fade());
    col()
        .key("relay-root")
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(16.0)
        .fill(t.bg)
        .child(header)
        .child(subscription)
        .child(applications)
        .child(updates)
        .child(
            text(if s.message.is_empty() {
                "Relay RS  ·  "
            } else {
                s.message
            })
            .key("message")
            .font(type_::BODY)
            .color(t.text_secondary),
        )
}

fn main() {
    let packaged_preview = cfg!(target_os = "windows")
        && option_env!("RELAY_DESKTOP_WINDOWS_PACKAGE_PREVIEW").is_some();
    let (app_id, app_name) = if packaged_preview {
        ("io.relayrs.desktop.preview", "Relay RS Preview")
    } else {
        ("io.relayrs.desktop", "Relay RS")
    };
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let config = args
        .windows(2)
        .find(|p| p[0] == "--config")
        .map(|p| PathBuf::from(&p[1]))
        .or_else(|| {
            if packaged_preview {
                let data = std::env::var_os("LOCALAPPDATA")
                    .unwrap_or_else(|| std::env::temp_dir().into_os_string());
                Some(PathBuf::from(data).join("RelayRSPreview").join("relay.toml"))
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
    let app = App::new(AppSpec::<State> {
        scenes: if headless {
            &[("routing", |s| {
                s.status = Some(Reply {
                    ok: true,
                    running: true,
                    mode: "app-routing".into(),
                    apps: None,
                    ..Reply::default()
                });
                s.apps = vec![Application {
                    name: "Example editor".into(),
                    path: "C:\\Apps\\Editor.exe".into(),
                    selected: true,
                    running: true,
                }];
            })]
        } else {
            &[]
        },
        ..AppSpec::new(app_name, (560.0, 550.0), State::default, view)
    })
    .on_close_request(|s, tx| {
        if s.tray_ready {
            s.subscription = SecretInput::new("");
            // Closing releases the window; the process and the Relay service remain alive.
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
        app.run();
        return;
    }
    let handle = app.handle();
    let tray_handle = handle.clone();
    let tray = Tray::new(
        TraySpec::new(app_id, app_name, relay_icon())
            .tooltip(app_name)
            .menu(vec![
                TrayItem::action("open", "Open Relay RS"),
                TrayItem::Separator,
                TrayItem::action("quit", "Stop routing and quit"),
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

fn relay_icon() -> TrayIcon {
    const D: u32 = 32;
    let mut rgba = vec![0; (D * D * 4) as usize];
    for y in 0..D {
        for x in 0..D {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let ring = (1.8 - ((dx * dx + dy * dy).sqrt() - 10.0).abs()).clamp(0.0, 1.0);
            let mark =
                (2.0 - (dy + dx * 0.65).abs()).clamp(0.0, 1.0) * (7.5 - dx.abs()).clamp(0.0, 1.0);
            let idx = ((y * D + x) * 4) as usize;
            rgba[idx..idx + 4].copy_from_slice(&[56, 185, 150, (ring.max(mark) * 255.0) as u8]);
        }
    }
    TrayIcon::rgba(D, D, rgba).template(true)
}
