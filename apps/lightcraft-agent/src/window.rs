//! The open LightCraft window, found by the connection file it keeps in its data folder.

use std::net::SocketAddr;
use std::path::PathBuf;

use craft_automation::args::{EnvNames, FlagNames};
use craft_automation::client::{ConnectError, ControlClient};
use craft_automation::security::client_token;
use craft_control::agents::read_connection;
use serde_json::{Value, json};

/// The app's name in `clatch.json`, which names its data folder.
const APP_ID: &str = "com.breksos.lightcraft";
const NOT_RUNNING: &str = "LightCraft is not running: start it with `clatch run com.breksos.lightcraft`, or ask the person to open it in Clatch";

pub struct Window(ControlClient);

impl Window {
    pub fn connect() -> Result<Self, String> {
        let dir = data_dir().ok_or("no home folder to look for LightCraft's data in")?.join("Settings");
        let connection = read_connection(&dir).map_err(|e| e.to_string())?.ok_or(NOT_RUNNING)?;
        let token =
            client_token(None, Some(&connection.token_file), &FlagNames::default(), &EnvNames::for_app("LIGHTCRAFT")).map_err(|e| e.to_string())?;
        match ControlClient::connect(SocketAddr::from(([127, 0, 0, 1], connection.port)), &token) {
            Ok(client) => Ok(Self(client)),
            // A file a crashed window left: nothing listens there now.
            Err(ConnectError::Transport(_)) => Err(NOT_RUNNING.into()),
            Err(e) => Err(format!("LightCraft refused the connection: {e}")),
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params)
    }

    /// Runs one of LightCraft's commands on the window.
    pub fn run(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.call("engine.execute", json!({ "command": command, "params": params }))
    }
}

/// The folder the launcher gives the app. An agent's shell has no variable for it, and looks where the launcher keeps it.
fn data_dir() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    set("CLATCH_DATA_DIR").or_else(|| {
        let home = if cfg!(windows) { set("USERPROFILE") } else { set("HOME") };
        home.map(|home| home.join(".clatch").join("appdata").join(APP_ID))
    })
}
