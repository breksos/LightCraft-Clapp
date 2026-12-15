//! LightCraft as a clapp: started by the Clatch launcher (`lightcraft app`), beside the person's agent.
//!
//! The launcher's control pipe tells the app when to end, and carries to the agent what the person does in the window
//! (`lightcraft_ui_egui::person`). The agent works on the open window through `lightcraft-agent`, which finds its control
//! channel by the connection file the app keeps in the data folder the launcher gives it.
//!
//! Everything the app keeps (settings, logs, models and its default library) lives in that data folder, so an installed
//! LightCraft is left alone. The control channel is the app's own for agents in the open window, with its owner-only token.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use clapp_pipe::{Client, SignalDecl, SignalType};
use craft::automation::agents::{AgentLink, AgentSwitch, remove_stale_connection};
use lightcraft_ui_egui::LightcraftApp;
use lightcraft_ui_egui::agents::Agents;
use lightcraft_ui_egui::person::{EDITED, VIEW};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The app's name in `clatch.json`.
const APP_ID: &str = "com.breksos.lightcraft";
/// The argument `clatch.json` starts the app with.
const APP_MODE: &str = "app";
/// How long the launcher may take to answer before the window opens.
const HANDSHAKE: Duration = Duration::from_secs(10);

/// The link to the launcher, while the app runs.
#[derive(Clone)]
pub struct Link {
    data_dir: PathBuf,
    reports: UnboundedSender<(&'static str, Value)>,
    /// The launcher asked the app to end, or is gone.
    quit: Arc<AtomicBool>,
    /// Wakes the window, once there is one.
    window: Arc<OnceLock<egui::Context>>,
}

/// Connects to the launcher when `argv` says the app was started for it: `None` for an ordinary launch. Started that way by
/// anyone else, it has the launcher start the app and ends this process. Call it before any other thread runs: the token
/// the launcher passed is taken out of the environment.
pub fn connect(argv: &[std::ffi::OsString]) -> Result<Option<Link>, String> {
    if argv.first().is_none_or(|first| first != APP_MODE) {
        return Ok(None);
    }
    if clapp_pipe::clatch_init(APP_ID).map_err(|e| e.to_string())? {
        std::process::exit(0);
    }
    let data_dir = std::env::var_os("CLATCH_DATA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let data_dir = data_dir.filter(|dir| dir.is_absolute()).ok_or("Clatch gave no data folder (CLATCH_DATA_DIR)")?;
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("{}: {e}", data_dir.display()))?;
    let identity = clapp_pipe::Identity::from_env().ok_or("Clatch gave no address to connect to")?;
    let (reports, outgoing) = unbounded_channel();
    let link = Link { data_dir, reports, quit: Arc::default(), window: Arc::default() };
    let (connected, handshake) = sync_channel(1);
    let pipe = link.clone();
    std::thread::Builder::new()
        .name("clatch".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(e) => return drop(connected.send(Err(e.to_string()))),
            };
            runtime.block_on(async {
                match Client::connect(identity, &signals()).await {
                    Ok(client) => {
                        let _ = connected.send(Ok(()));
                        serve(client, outgoing).await;
                        pipe.ask_to_quit();
                    }
                    Err(e) => drop(connected.send(Err(e.to_string()))),
                }
            });
        })
        .map_err(|e| e.to_string())?;
    handshake.recv_timeout(HANDSHAKE).map_err(|_| "Clatch didn't answer".to_string())??;
    Ok(Some(link))
}

/// The signals `clatch.json` declares.
fn signals() -> [SignalDecl; 2] {
    let signal = |id: &str, signal_type| SignalDecl { id: id.into(), signal_type };
    [signal(VIEW, SignalType::Buffered), signal(EDITED, SignalType::Context)]
}

/// Answers the launcher and passes the reports on, until the launcher ends the app or is gone.
async fn serve(mut client: Client, mut outgoing: UnboundedReceiver<(&'static str, Value)>) {
    loop {
        tokio::select! {
            ended = client.serve() => {
                if let Err(e) = ended {
                    log::warn!("Clatch: {e}");
                }
                return;
            }
            Some((signal, report)) = outgoing.recv() => {
                if let Err(e) = client.signal(signal, report).await {
                    log::warn!("Clatch: the {signal} signal wasn't sent: {e}");
                }
            }
        }
    }
}

impl Link {
    /// The folder for everything the app keeps.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The control channel for the person's agent: on for as long as the app runs, on a free port, its token and
    /// connection file in the settings folder `dir`.
    pub fn agents(&self, dir: Option<PathBuf>) -> Agents {
        if let Some(dir) = &dir {
            remove_stale_connection(dir);
        }
        let link = AgentLink::new(dir.clone(), format!("LightCraft {}", env!("CARGO_PKG_VERSION")));
        Agents::new(link, AgentSwitch::fixed(true, true), dir)
    }

    /// Joins the window to the launcher.
    pub fn attach(&self, ctx: &egui::Context, app: &mut LightcraftApp) {
        let _ = self.window.set(ctx.clone());
        app.quit_asked = Some(Arc::clone(&self.quit));
        let reports = self.reports.clone();
        app.listen_to_person(Box::new(move |signal, report| {
            // The pipe's end is gone only once the app has been asked to end.
            let _ = reports.send((signal, report));
        }));
    }

    /// Asks the window to close as the person would: it asks about unsaved work and running tasks first.
    fn ask_to_quit(&self) {
        self.quit.store(true, Ordering::Relaxed);
        if let Some(ctx) = self.window.get() {
            ctx.request_repaint();
        }
    }
}
