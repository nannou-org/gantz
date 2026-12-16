//! Common helpers for the headless collaboration commands.

use crate::Conf;
use gantz_collab::Handle;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;
use tracing::info;

/// Close the command channel on Ctrl-C. The runtime closes its event channel
/// after it has disconnected the peers.
pub(crate) fn stop_on_interrupt(handle: &Handle) -> Result<Arc<AtomicBool>, String> {
    let (interrupted, handler) = interrupt_handler(handle);
    ctrlc::set_handler(handler).map_err(|e| format!("cannot handle interrupts: {e}"))?;
    Ok(interrupted)
}

pub(crate) fn interrupt_handler(handle: &Handle) -> (Arc<AtomicBool>, impl Fn() + use<>) {
    let interrupted = Arc::new(AtomicBool::new(false));
    let on_interrupt = Arc::clone(&interrupted);
    // The process-wide handler must not keep a failed command running.
    let cmds = handle.cmds.downgrade();
    let handler = move || {
        if on_interrupt.swap(true, Ordering::Relaxed) {
            std::process::exit(130);
        }
        info!("stopping. Interrupt again to exit at once");
        if let Some(cmds) = cmds.upgrade() {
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
