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

/// How the process was started.
pub struct Launched {
    /// The link to the launcher: `Some` only when Clatch started the app.
    pub link: Option<Link>,
    /// Started by hand for development (`CLATCH_STANDALONE=1`, in a build with the `standalone` feature): no launcher.
    pub standalone: bool,
    /// The folder the app keeps everything in: Clatch's data folder, or `CLATCH_DATA_DIR` when standalone.
    pub data_dir: Option<PathBuf>,
}

/// Arguments that answer a question and open no window. They run without Clatch, as does the update helper this program
/// starts as a copy of itself.
fn opens_window(argv: &[std::ffi::OsString]) -> bool {
    let words = argv.iter().take_while(|arg| *arg != "--");
    !words.into_iter().any(|arg| ["-h", "--help", "-V", "--version", "--finish-update"].iter().any(|word| arg == word))
}

/// Takes the launcher's `app` word off `argv`, then settles how this process runs. A window opens only under Clatch (or
/// standalone, for development): started any other way, it has the launcher start the app and ends this process, and when
/// that can't be done it says so and fails, so the ordinary app never opens. Call it before any other thread runs: the
/// token the launcher passed is taken out of the environment.
pub fn connect(argv: &mut Vec<std::ffi::OsString>) -> Result<Launched, String> {
    let launcher_word = argv.first().is_some_and(|first| first == APP_MODE);
    if launcher_word {
        argv.remove(0);
    }
    if !opens_window(argv) {
        return Ok(Launched { link: None, standalone: false, data_dir: None });
    }
    let wired = std::env::var_os("CLATCH_INSTANCE_TOKEN").is_some();
    let handed_off = clapp_pipe::clatch_init(APP_ID)
        .map_err(|e| format!("LightCraft runs under Clatch: start it from Clatch, or with `clatch run {APP_ID}` ({e})"))?;
    if handed_off {
        std::process::exit(0);
    }
    let data_dir = std::env::var_os("CLATCH_DATA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let data_dir = data_dir.filter(|dir| dir.is_absolute());
    if !wired {
        // The development hatch: no launcher to connect to.
        if let Some(dir) = &data_dir {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        return Ok(Launched { link: None, standalone: true, data_dir });
    }
    let data_dir = data_dir.ok_or("Clatch gave no data folder (CLATCH_DATA_DIR)")?;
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
    Ok(Launched { data_dir: Some(link.data_dir.clone()), link: Some(link), standalone: false })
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
        app.launcher_exit = Some(Arc::clone(&self.quit));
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

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use serde_json::{Value, json};

    fn manifest() -> Value {
        serde_json::from_str(include_str!("../../../clapp/clatch.json")).expect("clatch.json parses")
    }

    /// A signal the app sends must be declared with the same id and type, or the launcher drops it; one declared and never
    /// sent is a promise the agent waits on.
    #[test]
    fn the_signals_sent_are_the_signals_the_manifest_declares() {
        let manifest = manifest();
        let mut declared = manifest["connector"]["signals"].as_array().expect("connector.signals").clone();
        let mut sent: Vec<Value> = super::signals().iter().map(|signal| json!(signal)).collect();
        declared.sort_by_key(|signal| signal["id"].to_string());
        sent.sort_by_key(|signal| signal["id"].to_string());
        assert_eq!(sent, declared);
    }

    /// The id the app registers under, and the word it is started with, are the manifest's.
    #[test]
    fn the_app_registers_under_the_manifest_id() {
        let manifest = manifest();
        assert_eq!(manifest["id"], json!(super::APP_ID));
        assert_eq!(manifest["launch"]["args"], json!([super::APP_MODE]));
    }

    /// Only a start that opens a window has to run under Clatch: asking for the version or help, and the update helper, don't.
    #[test]
    fn only_starts_that_open_a_window_need_clatch() {
        let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        for window in [&[][..], &["photo.nef"], &["--library", "x"], &["--", "--help"]] {
            assert!(super::opens_window(&args(window)), "{window:?}");
        }
        for quiet in [&["--help"][..], &["-h"], &["--version"], &["-V"], &["--finish-update", "x"]] {
            assert!(!super::opens_window(&args(quiet)), "{quiet:?}");
        }
    }
}
