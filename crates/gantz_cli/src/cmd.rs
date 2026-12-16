//! Loading sources, selecting a graph and reporting results for file commands.

use crate::Conf;
use crate::headless::{self, Source};
use clap::Args;
use gantz_edit::base::BASE_TIMESTAMP;
use gantz_edit::export::ParseExportError;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

pub(crate) mod check;
pub(crate) mod compile;
pub(crate) mod fmt;
pub(crate) mod run;

/// How names a file does not define are resolved.
#[derive(Args)]
struct SeedArgs {
    /// Do not resolve names through the embedded base sources.
    #[arg(long)]
    no_base: bool,
    /// Extra .gantz files parsed only for the names they define.
    #[arg(long = "dep", value_name = "FILE")]
    deps: Vec<PathBuf>,
}

/// What a subcommand core produced.
#[derive(Default)]
pub struct Output {
    /// Text for stdout.
    pub stdout: String,
    /// Lines for stderr. Any means a non-zero exit.
    pub diagnostics: Vec<String>,
    /// Non-fatal lines for stderr.
    pub warnings: Vec<String>,
    /// Text to write back to a target, by source index.
    pub writes: Vec<(usize, String)>,
}

/// A loaded and reified source set, ready to compile.
struct Ready {
    codec: gantz_egui::node::NodeCodec,
    loaded: headless::Loaded,
    reified: headless::Reified,
    builtins: headless::Builtins,
}

/// The one graph that a `compile` or `run` target names.
struct Target<'a> {
    /// The target source's label.
    label: &'a str,
    /// The graph's name.
    name: gantz_ca::Name,
    /// The node index of each node label in the graph, if the source labels
    /// its nodes.
    labels: Option<&'a HashMap<String, usize>>,
    /// The typed graph.
    graph: &'a gantz_core::node::graph::Graph<gantz_egui::node::DynNode>,
}

impl Ready {
    fn env(&self) -> gantz_egui::Env<'_> {
        headless::env(
            &self.loaded.registry,
            &self.reified,
            &self.builtins,
            &self.codec,
        )
    }
}

fn run_files(
    conf: &Conf,
    seed: &SeedArgs,
    files: &[PathBuf],
    core: impl FnOnce(&[Source], Range<usize>) -> Output,
) -> i32 {
    let mut output = with_sources(conf, seed, files, core);
    for (ix, text) in output.writes.drain(..) {
        if let Err(e) = std::fs::write(&files[ix], text) {
            output
                .diagnostics
                .push(format!("{}: {e}", files[ix].display()));
        }
    }
    print!("{}", output.stdout);
    report(&output);
    if output.diagnostics.is_empty() { 0 } else { 1 }
}

fn report(output: &Output) {
    for line in &output.warnings {
        eprintln!("warning: {line}");
    }
    for line in &output.diagnostics {
        eprintln!("{line}");
    }
}

/// Read the base sources unless omitted, then the deps, then the target
/// files, and run the core over them with the targets' index range.
///
/// Writes in the output are re-keyed from source index to target index.
/// A file that cannot be read is a diagnostic and the core does not run.
fn with_sources(
    conf: &Conf,
    seed: &SeedArgs,
    files: &[PathBuf],
    core: impl FnOnce(&[Source], Range<usize>) -> Output,
) -> Output {
    let mut sources = if seed.no_base {
        vec![]
    } else {
        headless::base_sources(conf)
    };
    let mut diagnostics = vec![];
    for path in seed.deps.iter().chain(files) {
        match std::fs::read(path) {
            Ok(bytes) => sources.push(Source {
                label: path.display().to_string(),
                bytes: Cow::Owned(bytes),
            }),
            Err(e) => diagnostics.push(format!("{}: {e}", path.display())),
        }
    }
    if !diagnostics.is_empty() {
        return Output {
            diagnostics,
            ..Default::default()
        };
    }
    let start = sources.len() - files.len();
    let mut output = core(&sources, start..sources.len());
    for (ix, _) in &mut output.writes {
        *ix -= start;
    }
    output
}

/// Parse every source to a fixpoint.
///
/// Parse failures are returned as diagnostics. A target that redefines a
/// name an earlier source defined is a warning. A base graph's old name
/// resolves to the graph, so a file written before a rename still loads.
fn load(conf: &Conf, sources: &[Source], targets: Range<usize>) -> (headless::Loaded, Output) {
    let renames = gantz_edit::base::renames(&conf.base_sources);
    let loaded = headless::load_sources(sources, &renames, BASE_TIMESTAMP, &conf.codec);
    let mut output = Output::default();
    for (source, parsed) in sources.iter().zip(&loaded.parsed) {
        if let Err(e) = parsed {
            output.diagnostics.push(parse_diagnostic(&source.label, e));
        }
    }
    for ix in targets {
        let Ok(parsed) = &loaded.parsed[ix] else {
            continue;
        };
        // Redefining a name with the same content, as checking a base file
        // does, is not a redefinition.
        for (name, ca) in parsed.registry.heads() {
            let earlier = sources[..ix]
                .iter()
                .zip(&loaded.parsed[..ix])
                .filter_map(|(s, p)| p.as_ref().ok().map(|p| (s, &p.registry)))
                .find(|(_, p)| p.heads().any(|(n, c)| n == name && c != ca));
            if let Some((earlier, _)) = earlier {
                output.warnings.push(format!(
                    "{}: graph `{name}` redefines a name from {}",
                    sources[ix].label, earlier.label,
                ));
            }
        }
    }
    (loaded, output)
}

/// Load every source and reify the merged registry, ready to compile.
///
/// Reify failures join the parse diagnostics.
fn ready(conf: &Conf, sources: &[Source], targets: Range<usize>) -> (Ready, Output) {
    let codec = conf.codec.clone();
    let (loaded, mut output) = load(conf, sources, targets);
    let (reified, errs) = headless::reify_all(&loaded.registry, &codec);
    output
        .diagnostics
        .extend(errs.iter().map(|e| gantz_core::vm::error_chain(e)));
    let ready = Ready {
        codec,
        loaded,
        reified,
        builtins: headless::builtins_with_instances(conf),
    };
    (ready, output)
}

/// Render a parse failure as `label:line:col: message` when the error has a
/// location, else `label: message`.
pub(crate) fn parse_diagnostic(label: &str, err: &ParseExportError) -> String {
    match err {
        ParseExportError::Format(e) => match (e.line, e.col) {
            (Some(line), Some(col)) => format!("{label}:{line}:{col}: {}", e.kind),
            _ => format!("{label}: {}", e.kind),
        },
        ParseExportError::Utf8(_) => format!("{label}: {err}"),
    }
}

/// Render a compile failure for the named graph, one line per diagnostic.
///
/// Steel spans are not rendered. They index the generated module, not the
/// file.
fn compile_diagnostics(
    label: &str,
    name: &gantz_ca::Name,
    err: &gantz_core::vm::CompileError,
) -> Vec<String> {
    let diags = gantz_core::diagnostic::from_compile_error(err);
    if diags.is_empty() {
        let chain = gantz_core::vm::error_chain(err);
        return vec![format!("{label}: graph `{name}`: {chain}")];
    }
    diags
        .iter()
        .map(|d| diagnostic_line(label, name, d))
        .collect()
}

/// Render a diagnostic for the named graph as one line, prefixed by the
/// path of the node it concerns, if any.
fn diagnostic_line(label: &str, name: &gantz_ca::Name, d: &gantz_core::Diagnostic) -> String {
    let node = if d.path.is_empty() {
        String::new()
    } else {
        format!("node {}: ", path_text(&d.path))
    };
    format!("{label}: graph `{name}`: {node}{}", d.message)
}

/// A node path as `/`-joined ids.
fn path_text(path: &[gantz_core::node::Id]) -> String {
    path.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("/")
}

/// The graph `name` names in the target, or else the target's unique root
/// graph.
///
/// An `Err` holds the diagnostic, or `None` when the target failed to parse.
/// [`ready`] reports that failure.
fn target_graph<'a>(
    ready: &'a Ready,
    sources: &'a [Source],
    target: usize,
    name: Option<&str>,
) -> Result<Target<'a>, Option<String>> {
    let label = &sources[target].label;
    let Ok(parsed) = &ready.loaded.parsed[target] else {
        return Err(None);
    };
    let registry = &parsed.registry;
    let name = match name {
        Some(name) => {
            let name: gantz_ca::Name = name.parse().expect("infallible");
            if !registry.heads().any(|(n, _)| *n == name) {
                return Err(Some(format!("{label}: no graph named `{name}`")));
            }
            name
        }
        None => gantz_edit::export::unique_root_name(registry).ok_or_else(|| {
            let names: Vec<String> = registry.heads().map(|(n, _)| n.to_string()).collect();
            Some(format!(
                "{label}: no unique root graph, pass --graph <NAME>. Graphs: {}",
                names.join(", "),
            ))
        })?,
    };
    let head = gantz_ca::Head::Branch(name.clone());
    let Some(graph) = headless::head_graph(&ready.reified, &ready.loaded.registry, &head) else {
        return Err(Some(format!("{label}: graph `{name}`: no head graph")));
    };
    let labels = parsed.labels.get(&name);
    Ok(Target {
        label,
        name,
        labels,
        graph,
    })
}
