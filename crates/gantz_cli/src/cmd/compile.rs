use super::{
    Output, SeedArgs, Target, compile_diagnostics, path_text, ready, run_files, target_graph,
};
use crate::Conf;
use crate::headless::Source;
use clap::{Args, ValueEnum};
use std::ops::Range;
use std::path::PathBuf;

#[derive(Args)]
pub struct CompileArgs {
    #[command(flatten)]
    seed: SeedArgs,
    /// The .gantz file defining the graph.
    file: PathBuf,
    /// The graph to compile. Defaults to the file's unique root graph, the
    /// one no other graph in the file references.
    #[arg(long, value_name = "NAME")]
    graph: Option<String>,
    /// What to print.
    #[arg(long, value_enum, default_value_t = Emit::Steel)]
    emit: Emit,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Emit {
    /// The Steel module text.
    Steel,
    /// The source map: one line per definition and identifier occurrence,
    /// with line:col positions into the Steel module text and the node path
    /// each refers to.
    SourceMap,
}

pub(crate) fn run(args: CompileArgs, conf: &Conf) -> i32 {
    run_files(conf, &args.seed, &[args.file], |s, t| {
        compile(conf, s, t.start, args.graph.as_deref(), args.emit)
    })
}

/// Compile the graph `name` names, or the target's unique root graph, and
/// emit the module text or its source map.
pub fn compile(
    conf: &Conf,
    sources: &[Source],
    target: usize,
    name: Option<&str>,
    emit: Emit,
) -> Output {
    let (ready, mut output) = ready(conf, sources, target..target + 1);
    let Target {
        label, name, graph, ..
    } = match target_graph(&ready, sources, target, name) {
        Ok(target) => target,
        Err(diagnostic) => {
            output.diagnostics.extend(diagnostic);
            return output;
        }
    };
    let env = ready.env();
    let get_node = |ca: &gantz_ca::ContentAddr| env.node(ca);
    let entrypoints = (conf.entrypoints)(&get_node, graph);
    let config = gantz_core::compile::Config::default();
    let exprs = match gantz_core::compile::module(&get_node, graph, &entrypoints, &config) {
        Ok(exprs) => exprs,
        Err(e) => {
            let e = gantz_core::vm::CompileError::Module(e);
            output
                .diagnostics
                .extend(compile_diagnostics(label, &name, &e));
            return output;
        }
    };
    let mut src = gantz_core::vm::fmt_module(&exprs);
    if !src.ends_with('\n') {
        src.push('\n');
    }
    output.stdout = match emit {
        Emit::Steel => src,
        Emit::SourceMap => source_map_text(&src),
    };
    output
}

/// The source map as text. One `def` line per top-level form and one `ref`
/// line per identifier occurrence, each with its `line:col-line:col` range
/// into `src` and the `/`-joined path of the node it refers to, or `-`.
fn source_map_text(src: &str) -> String {
    let map = gantz_core::compile::SourceMap::parse(src);
    let pos = |range: &Range<usize>| {
        let (l1, c1) = gantz_format::line_col(src, range.start);
        let (l2, c2) = gantz_format::line_col(src, range.end);
        format!("{l1}:{c1}-{l2}:{c2}")
    };
    let path = |range: &Range<usize>| match map.node_at(range.clone()) {
        Some(path) if !path.is_empty() => path_text(&path),
        _ => "-".to_string(),
    };
    let defs = map
        .defs()
        .iter()
        .map(|d| format!("def {} {}\n", pos(&d.range), path(&d.range)));
    let refs = map
        .occs()
        .iter()
        .map(|o| format!("ref {} {}\n", pos(&o.range), path(&o.range)));
    defs.chain(refs).collect()
}
