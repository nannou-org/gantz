//! Common helpers for the headless collaboration commands.

use gantz_collab::Handle;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
