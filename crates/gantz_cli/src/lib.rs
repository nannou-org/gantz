//! The gantz command line, as a library.
//!
//! The file commands work on `.gantz` files without a window, store or
//! network. An app passes its node set in a [`Conf`] to parse and compile
//! graphs exactly as it does in the editor. The optional `collab` feature
//! adds commands to join a session or manage a vault.
//!
//! Each file command takes in-memory [`headless::Source`]s and returns an
//! [`Output`]. [`run`] handles file IO and maps the result to an exit code.
//! Names a file does not define resolve through the configured base sources
//! unless `--no-base` is given, and through any `--dep` files.
//!
//! An app puts [`Command`] in its own parser, so `--version` reports the
//! app's version:
//!
//! ```no_run
//! use clap::Parser;
//!
//! #[derive(Parser)]
//! #[command(version, about)]
//! struct Cli {
//!     #[command(subcommand)]
//!     command: Option<gantz_cli::Command>,
//! }
//!
//! fn conf() -> gantz_cli::Conf {
//!     todo!("the app's node set")
//! }
//!
//! fn main() {
//!     if let Some(command) = Cli::parse().command {
//!         std::process::exit(gantz_cli::run(command, &conf()));
//!     }
//!     // With no subcommand, start the app.
//! }
//! ```
//!
//! To add its own subcommands, an app puts `#[command(flatten)]` on a
//! [`Command`] variant of its own `clap::Subcommand` enum.
//!
//! # Vault access
//!
//! A vault keeps named graphs in sync between devices. Start one with `gantz
//! vault serve`. For a personal device, run `gantz vault ticket` on the host
//! and paste the ticket into the app. Keep the pairing ticket private. It
//! can enrol more devices with full two-way sync.
//!
//! For a script or another client, grant access to its public key instead.
//! On the client, create an identity and send just the printed ID to the
//! vault operator:
//!
//! ```sh
//! gantz vault client --identity client.key id
//! ```
//!
//! On the host, as the vault user, grant read access and send the client
//! `vault.addr`. This locator includes address hints but no pairing secret.
//! With the NixOS service, use `sudo gantz-vault` in place of `gantz vault`
//! for these administrative commands.
//!
//! ```sh
//! gantz vault grant "$id" read
//! gantz vault locator > vault.addr
//! gantz vault grants
//! ```
//!
//! A reader can see all names and fetch their histories and assets. Check
//! out one graph and its dependencies as editable text:
//!
//! ```sh
//! client() { gantz vault client --identity client.key --locator vault.addr "$@"; }
//! client list
//! client checkout jam > jam.gantz
//! ```
//!
//! Add `--direct` to the client options before the subcommand if the
//! vault is directly reachable and you want to skip relays and discovery.
//! A locator never publishes local edits automatically. The vault checks the
//! permission of the authenticated peer on each request.
//!
//! To allow publishing, replace the grant on the host with `gantz vault
//! grant "$id" write`. Either grant accepts `--until` with an expiry in
//! Unix seconds. A writer can create or update any name, including its
//! description, but cannot delete names or administer access. Treat write
//! access as permission to share executable code with every linked device.
//!
//! ```sh
//! # Use the full revision from the list taken before checkout.
//! client push jam --base "$revision" < jam.gantz
//! # Or publish a new name defined in the file.
//! client push variation --base new < variation.gantz
//! ```
//!
//! A push moves only the requested name. Include any new dependencies in the
//! file. If a graph pins two versions under one name, checkout cannot express
//! both in a named file. You can still push a replacement. Define the
//! dependency in the file if you still refer to it by that name.
//!
//! A stale revision means the graph or its metadata changed. Check out
//! the latest version to a separate file and reconcile the edits before
//! pushing again. The client transfers data without evaluating it. Run
//! `gantz check` or `gantz run` only where you trust the code to run.
//!
//! Use `gantz vault revoke "$id"` to withdraw a managed grant even when the
//! vault is stopped. Revocation and expiry close open watches. Clients keep
//! any data they already downloaded. For paired devices, use `gantz vault
//! devices` and `gantz vault revoke` with the vault stopped.

use clap::Subcommand;
pub use cmd::Output;
pub use cmd::check::{CheckArgs, check};
pub use cmd::compile::{CompileArgs, Emit, compile};
pub use cmd::fmt::{FmtArgs, fmt};
pub use cmd::run::{RunArgs, list, run_graph};
#[cfg(feature = "collab")]
pub use join::JoinArgs;
use std::io::IsTerminal;
#[cfg(feature = "collab")]
pub use vault::{DirArgs, RevokeArgs, ServeArgs, VaultArgs, VaultCommand};

mod cmd;
#[cfg(feature = "collab")]
mod collab;
pub mod headless;
#[cfg(feature = "collab")]
mod join;
#[cfg(feature = "collab")]
mod mirror;
#[cfg(test)]
mod tests;
#[cfg(feature = "collab")]
mod vault;

/// The CLI configuration: the node set to parse and compile with, the names
/// that locate the default data directories, and the build.
pub struct Conf {
    /// The node set's codec. Its sugar reads and writes `.gantz` text.
    pub codec: gantz_egui::node::NodeCodec,
    /// The builtin node palette.
    pub builtins: gantz_core::Builtins,
    /// The Steel modules that every graph's VM registers beyond the core set.
    pub steel_modules: Vec<gantz_core::vm::SteelModule>,
    /// The embedded base sources, in load order.
    pub base_sources: Vec<gantz_edit::base::BaseSource>,
    /// Every entrypoint to compile for a graph.
    pub entrypoints: fn(
        gantz_core::node::GetNode<'_>,
        &gantz_core::node::graph::Graph<gantz_egui::node::DynNode>,
    ) -> Vec<gantz_core::compile::Entrypoint>,
    /// The organisation name that locates the default data directories.
    pub org: &'static str,
    /// The app name that locates the default data directories.
    pub app: &'static str,
    /// This build: the app and its version, such as `gantz 0.4.0`. Peers see
    /// it for display.
    pub build: &'static str,
    /// Keeps a graph running with the systems of the app, for `run --live`,
    /// and gives the exit code. `None` when the app runs no graph live.
    pub live: Option<fn(Live) -> i32>,
}

/// A graph to keep running, for [`Conf::live`].
pub struct Live {
    /// Every loaded graph: the base graphs, the dependencies and the file.
    pub registry: gantz_ca::Registry,
    /// The graph to run.
    pub name: gantz_ca::Name,
    /// The evaluation to fire once the graph compiles: the main! nodes, or
    /// the push source of `--push`. `None` for a graph with neither, which
    /// its own nodes drive, such as `tick!`.
    pub entry: Option<gantz_core::compile::Entrypoint>,
    /// The paths of the main! nodes, whose state takes `args`.
    pub main: Vec<Vec<gantz_core::node::Id>>,
    /// The program arguments.
    pub args: Vec<String>,
    /// How long to run, else until interrupted.
    pub duration: Option<std::time::Duration>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Rewrite .gantz files to their canonical form.
    ///
    /// The canonical form regenerates node labels, orders forms and drops
    /// comments. A file with commits and names tables keeps them.
    Fmt(FmtArgs),
    /// Parse and compile every named graph in .gantz files.
    ///
    /// Each graph's module is compiled and loaded into a fresh VM exactly as
    /// the app does on open, so its top-level forms are evaluated.
    Check(CheckArgs),
    /// Print the Steel module compiled from one named graph.
    Compile(CompileArgs),
    /// Run one named graph and print the values its log nodes emit.
    ///
    /// Fire the main! nodes at the root together or use --push to fire one
    /// push source instead. By default, exit when that evaluation returns.
    /// Each log node prints one line to stdout in firing order.
    ///
    /// Use --live to keep the graph running and enable update!, tick!, audio
    /// and await. In this mode a graph can run without a main! node or --push.
    Run(RunArgs),
    /// Join a collaborative session and mirror its graphs to a directory.
    ///
    /// Each top-level graph in the session becomes a .gantz file named after
    /// it in the directory, holding it and its nested graphs. Saved edits
    /// become commits announced to the session, and remote changes rewrite
    /// the files.
    ///
    /// Press Ctrl-C to disconnect. Press it again to exit immediately.
    /// A clean shutdown does not guarantee that peers received your last edit.
    #[cfg(feature = "collab")]
    Join(JoinArgs),
    /// Run or manage a vault that syncs all your named graphs between your
    /// devices.
    #[cfg(feature = "collab")]
    Vault(VaultArgs),
}

/// The log filter unless `RUST_LOG` sets one. Warnings from every crate show.
/// iroh's network reports are the exception. They run every few seconds and
/// warn about routine NAT behaviour each time, so only their errors show.
const DEFAULT_LOG_FILTER: &str = "warn,gantz_cli=info,iroh::net_report=error";

/// Run a subcommand and return the process exit code.
///
/// `join` and `vault serve` install a process-wide Ctrl-C handler that
/// cannot be removed. Run only one of these commands per process and exit
/// on return. On Unix this replaces any existing handlers for SIGINT,
/// SIGTERM and SIGHUP.
pub fn run(command: Command, conf: &Conf) -> i32 {
    init_logs(&command);
    match command {
        Command::Fmt(args) => cmd::fmt::run(args, conf),
        Command::Check(args) => cmd::check::run(args, conf),
        Command::Compile(args) => cmd::compile::run(args, conf),
        Command::Run(args) => cmd::run::run(args, conf),
        #[cfg(feature = "collab")]
        Command::Join(args) => join::run(args, conf),
        #[cfg(feature = "collab")]
        Command::Vault(args) => vault::run(args, conf),
    }
}

/// Log to stderr.
///
/// Library warnings, such as an unrecognised form a rewrite would drop,
/// must reach the user. Libraries log through `log` and `tracing`, and the
/// subscriber bridges both. `RUST_LOG` overrides [`DEFAULT_LOG_FILTER`]. A
/// host that installed its own subscriber keeps it.
fn init_logs(command: &Command) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(DEFAULT_LOG_FILTER));
    let logs = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr);
    // A vault serves for days, so its lines carry the time, unless the
    // journal stamps them already.
    let timed = match command {
        #[cfg(feature = "collab")]
        Command::Vault(_) => !stderr_is_journal(),
        _ => false,
    };
    let _ = if timed {
        logs.try_init()
    } else {
        logs.without_time().try_init()
    };
}

/// Whether stderr is a stream to the systemd journal. systemd names that
/// stream in `JOURNAL_STREAM` as `device:inode`.
#[cfg(all(feature = "collab", unix))]
fn stderr_is_journal() -> bool {
    use std::os::fd::AsFd;
    use std::os::unix::fs::MetadataExt;
    let Ok(stream) = std::env::var("JOURNAL_STREAM") else {
        return false;
    };
    let Ok(fd) = std::io::stderr().as_fd().try_clone_to_owned() else {
        return false;
    };
    std::fs::File::from(fd)
        .metadata()
        .is_ok_and(|meta| stream == format!("{}:{}", meta.dev(), meta.ino()))
}

#[cfg(all(feature = "collab", not(unix)))]
fn stderr_is_journal() -> bool {
    false
}
