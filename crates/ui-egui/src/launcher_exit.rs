//! The launcher's request to end the app (Clatch's `app.shutdown`, or its pipe dropping): the app wraps up on its own and
//! exits, without a question to answer, because nobody may be there to answer it.
//!
//! Running imports and exports are told to stop and given a moment to finish; then the library is saved the way quitting
//! saves it. If that fails, nothing is thrown away and the app does not exit: the person sees the same notice about the
//! changes that couldn't be written as when they close the window. The person closing the window is not affected.

use std::sync::atomic::Ordering;
use std::time::Duration;

use web_time::Instant;

use crate::LightcraftApp;
use crate::panels::notices::save_before_close;

/// How long running tasks have to stop after they are told to. The launcher gives an app only a few seconds.
pub(crate) const GRACE: Duration = Duration::from_secs(3);

/// Each frame: starts the wrap-up when the launcher asked for it, and finishes it once the tasks have stopped.
pub(crate) fn tick(app: &mut LightcraftApp, ctx: &egui::Context) {
    let Some(asked) = app.launcher_exit.as_ref() else { return };
    let since = match app.launcher_exit_since {
        Some(since) => since,
        None => {
            if !asked.swap(false, Ordering::Relaxed) {
                return;
            }
            app.session.activity.cancel_all();
            app.launcher_exit_since = Some(Instant::now());
            Instant::now()
        }
    };
    if !app.session.activity.list().is_empty() && Instant::now().saturating_duration_since(since) < GRACE {
        ctx.request_repaint_after(Duration::from_millis(50));
        return;
    }
    app.launcher_exit_since = None;
    app.quit_prompt = None;
    if save_before_close(app) {
        // the window's close then finds nothing left to ask
        app.quit_confirmed = true;
        app.ui.quit = true;
        ctx.request_repaint();
    } else {
        log::error!("the launcher asked the app to end, but the library could not be saved: staying open");
    }
}
