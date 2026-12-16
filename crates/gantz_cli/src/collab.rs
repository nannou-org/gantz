//! Common helpers for the headless collaboration commands.

use crate::Conf;
use gantz_collab::Handle;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

pub(crate) enum Shutdown<'a> {
    /// Let the caller finish sending commands for the current tick.
    AfterTick,
    /// Close commands to wake a caller blocked on runtime events.
    WakeReceiver(&'a Handle),
}

pub(crate) fn stop_on_interrupt(shutdown: Shutdown<'_>) -> Result<Arc<AtomicBool>, String> {
    let (interrupted, handler) = interrupt_handler(shutdown);
    ctrlc::set_handler(handler).map_err(|e| format!("cannot handle interrupts: {e}"))?;
    Ok(interrupted)
}

pub(crate) fn interrupt_handler(shutdown: Shutdown<'_>) -> (Arc<AtomicBool>, impl Fn() + use<>) {
    let interrupted = Arc::new(AtomicBool::new(false));
    // The process-wide handler outlives the command that installed it.
    let active = Arc::downgrade(&interrupted);
    let wake = match shutdown {
        Shutdown::AfterTick => None,
        Shutdown::WakeReceiver(handle) => Some(handle.cmds.downgrade()),
    };
    // ctrlc runs callbacks in sequence. Logging to a full pipe here would
    // block the next interrupt.
    let handler = move || {
        let Some(interrupted) = active.upgrade() else {
            return;
        };
        if interrupted.swap(true, Ordering::Relaxed) {
            std::process::exit(130);
        }
        if let Some(cmds) = wake.as_ref().and_then(|cmds| cmds.upgrade()) {
            cmds.close();
        }
    };
    (interrupted, handler)
}

pub(crate) fn data_dir(conf: &Conf, subdir: &str) -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", conf.org, conf.app)?;
    Some(dirs.data_dir().join(subdir))
}

/// The current time as a registry timestamp.
pub(crate) fn now() -> gantz_ca::Timestamp {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
}
