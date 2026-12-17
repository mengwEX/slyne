#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod brand;
mod cli;
mod ui;
mod updates_panel;
use cli::{Application, Call, Cli, Reply};
use rune::{
    App, AppHandle, AppSpec, CloseResponse, FileDialogOptions, QuitResponse, SecretInput, Tray,
    TrayEvent, TrayItem, TraySpec, Tx,
};
use std::{path::PathBuf, sync::mpsc, thread};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Overview,
    Settings,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    Connection,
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
    app: Option<AppHandle<Self>>,
    cli: Option<Cli>,
    tray_ready: bool,
    apps: Vec<Application>,
    subscription: SecretInput,
    status: Option<Reply>,
    busy: bool,
    pending_quit: bool,
    render_fixture: bool,
    can_quit: bool,
    message: &'static str,
}

impl Default for State {
    fn default() -> Self {
        Self {
            screen: Screen::Overview,
            section: SettingsSection::Connection,
            filter: AppFilter::Selected,
            search: rune::TextEdit::new(""),
            app: None,
            cli: None,
            tray_ready: false,
            apps: vec![],
            subscription: SecretInput::new(""),
            status: None,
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
    Refresh,
    Import,
    Select,
    Start,
    Stop,
    Quit,
}
struct Completion {
    primary: Result<Reply, &'static str>,
    status: Option<Result<Reply, &'static str>>,
    apps: Option<Result<Reply, &'static str>>,
}

impl State {
    fn ready(&self) -> bool {
        !self.busy && (self.cli.is_some() || self.render_fixture)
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
            let status = if job == Job::Refresh || job == Job::Quit {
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
                    s.screen = Screen::Settings;
                }),
                ("failed", |s| {
                    preview_fixture(s, "unavailable", false, false);
                    s.status = None;
                    s.message = "Could not reach Relay.";
                }),
            ]
        } else {
            &[]
        },
        min_size: Some((410.0, 470.0)),
        ..AppSpec::new(app_name, (690.0, 505.0), State::default, ui::view)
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
        TraySpec::new(app_id, app_name, brand::tray_icon())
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

fn preview_fixture(s: &mut State, mode: &str, running: bool, subscription: bool) {
    s.render_fixture = true;
    s.status = Some(Reply {
        ok: true,
        running,
        mode: mode.into(),
        apps: None,
        subscription_configured: subscription,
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
