use super::{
    Output, Ready, SeedArgs, Target, compile_diagnostics, diagnostic_line, path_text, ready,
    report, run_files, target_graph, with_sources,
};
use crate::headless::Source;
use crate::{Conf, Live};
use clap::Args;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Args)]
pub struct RunArgs {
    #[command(flatten)]
    seed: SeedArgs,
    /// The .gantz file defining the graph.
    file: PathBuf,
    /// The graph to run. Defaults to the file's unique root graph, the one
    /// no other graph in the file references.
    #[arg(long, value_name = "NAME")]
    graph: Option<String>,
    /// Fire this push source instead of the main! nodes. A node label in the
    /// graph, or a `/`-joined path of node ids such as `2/1`.
    #[arg(long, value_name = "NODE")]
    push: Option<String>,
    /// Print the main! nodes and push sources, one per line, and run
    /// nothing. Each line holds the kind, the node path and the node label,
    /// or `-` for a node with no label.
    #[arg(long, conflicts_with = "push")]
    list: bool,
    /// Keep the graph running with the systems of the app, so that nodes
    /// such as `tick!` and the nodes of plugin domains run. Log values print
    /// as they come. It runs until interrupted, or for the `--for` time.
    #[arg(long, conflicts_with = "list")]
    live: bool,
    /// With `--live`, stop after this many seconds.
    #[arg(long = "for", value_name = "SECS", requires = "live")]
    duration: Option<f64>,
    /// The program arguments. Each main! node outputs them as a list of
    /// strings.
    #[arg(last = true, value_name = "ARGS")]
    args: Vec<String>,
}

/// The graph that `run` runs, and the evaluation that it fires.
struct Run<'a> {
    target: Target<'a>,
    /// The main! nodes, or the push source of `--push`. `None` when the
    /// graph has neither and the run allows it.
    entry: Option<gantz_core::compile::Entrypoint>,
    /// The main! nodes, whose state takes the program arguments.
    main: Option<gantz_core::compile::Entrypoint>,
}

pub(crate) fn run(args: RunArgs, conf: &Conf) -> i32 {
    if args.live {
        return run_live(conf, args);
    }
    run_files(conf, &args.seed, &[args.file], |s, t| {
        let name = args.graph.as_deref();
        if args.list {
            list(conf, s, t.start, name)
        } else {
            run_graph(conf, s, t.start, name, args.push.as_deref(), &args.args)
        }
    })
}

/// Print the root `main!` nodes and the push sources of the graph `name`
/// names, or the target's unique root graph. One line per node holds its
/// kind, its path and its label, or `-` for a node with no label.
pub fn list(conf: &Conf, sources: &[Source], target: usize, name: Option<&str>) -> Output {
    let (ready, mut output) = ready(conf, sources, target..target + 1);
    let Target { labels, graph, .. } = match target_graph(&ready, sources, target, name) {
        Ok(target) => target,
        Err(diagnostic) => {
            output.diagnostics.extend(diagnostic);
            return output;
        }
    };
    let env = ready.env();
    let get_node = |ca: &gantz_ca::ContentAddr| env.node(ca);
    let line = |kind: &str, path: &[gantz_core::node::Id]| {
        let node_label = node_label(labels, path).unwrap_or("-");
        format!("{kind} {} {node_label}\n", path_text(path))
    };
    let main = gantz_io::main_bang::entrypoint(graph);
    let mains = main
        .iter()
        .flat_map(|ep| &ep.0)
        .map(|s| line("main!", &s.path));
    let pushes = push_sources(&get_node, graph);
    let pushes = pushes.iter().map(|(path, _)| line("push", path));
    output.stdout = mains.chain(pushes).collect();
    output
}

/// Run the graph `name` names, or the target's unique root graph.
///
/// Fires the root `main!` nodes together, each with `args` as its output.
/// With `push`, fires that push source instead. Each value that the graph's
/// `log` nodes emit becomes one line of stdout, in firing order.
pub fn run_graph(
    conf: &Conf,
    sources: &[Source],
    target: usize,
    name: Option<&str>,
    push: Option<&str>,
    args: &[String],
) -> Output {
    let (ready, mut output) = ready(conf, sources, target..target + 1);
    let Run {
        target: Target {
            label, name, graph, ..
        },
        entry,
        main,
    } = match resolve_run(&ready, sources, target, name, push, true) {
        Ok(run) => run,
        Err(diagnostics) => {
            output.diagnostics.extend(diagnostics);
            return output;
        }
    };
    let Some(entry) = entry else {
        let diagnostic = format!("{label}: graph `{name}`: nothing to fire");
        output.diagnostics.push(diagnostic);
        return output;
    };
    let env = ready.env();
    let get_node = |ca: &gantz_ca::ContentAddr| env.node(ca);

    // Compile as the app does, plus the entry if the app does not compile it.
    let mut entrypoints = (conf.entrypoints)(&get_node, graph);
    if !entrypoints.contains(&entry) {
        entrypoints.push(entry.clone());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let mut vm = gantz_core::vm::new_engine(&conf.steel_modules);
    gantz_io::log::register_sink(&mut vm, move |_level, _path, val| {
        let _ = tx.send(val.to_string());
    });
    gantz_core::graph::register(&get_node, graph, &[], &mut vm);
    let head = gantz_ca::Head::Branch(name.clone());
    if let Err(e) = gantz_core::node::state::restore_head(&ready.loaded.registry, &head, &mut vm) {
        let warning = format!("{label}: graph `{name}`: cannot restore node state: {e}");
        output.warnings.push(warning);
    }
    let config = gantz_core::compile::Config::default();
    let compiled = match gantz_core::vm::compile(&get_node, graph, &mut vm, &entrypoints, &config) {
        Ok(compiled) => compiled,
        Err(e) => {
            output
                .diagnostics
                .extend(compile_diagnostics(label, &name, &e));
            return output;
        }
    };

    for source in main.iter().flat_map(|ep| &ep.0) {
        if let Err(e) = gantz_core::node::state::update(&mut vm, &source.path, args.to_vec()) {
            let node = path_text(&source.path);
            output
                .diagnostics
                .push(format!("{label}: graph `{name}`: node {node}: {e}"));
            return output;
        }
    }
    let entry_fn = gantz_core::compile::entry_fn_name(&entry.id());
    let result = vm.call_function_by_name_with_args(&entry_fn, vec![]);
    output.stdout = rx.try_iter().map(|line| line + "\n").collect();
    if let Err(e) = result {
        let diagnostic = gantz_core::diagnostic::from_eval_error(&e, &vm, &compiled);
        output
            .diagnostics
            .push(diagnostic_line(label, &name, &diagnostic));
    }
    output
}

/// Keep the graph of `args` running through [`Conf::live`], and give the
/// exit code.
fn run_live(conf: &Conf, args: RunArgs) -> i32 {
    let Some(live) = conf.live else {
        eprintln!("this app runs no graph live");
        return 2;
    };
    let duration = match args.duration.map(std::time::Duration::try_from_secs_f64) {
        None => None,
        Some(Ok(duration)) => Some(duration),
        Some(Err(_)) => {
            eprintln!("--for takes a number of seconds");
            return 2;
        }
    };
    let mut given = None;
    let output = with_sources(conf, &args.seed, &[args.file], |sources, targets| {
        let target = targets.start;
        let (ready, mut output) = ready(conf, sources, targets);
        let (graph, push) = (args.graph.as_deref(), args.push.as_deref());
        match resolve_run(&ready, sources, target, graph, push, false) {
            Ok(run) => {
                let main = run.main.iter().flat_map(|ep| &ep.0);
                given = Some(Live {
                    registry: ready.loaded.registry.clone(),
                    name: run.target.name.clone(),
                    entry: run.entry,
                    main: main.map(|source| source.path.clone()).collect(),
                    args: args.args,
                    duration,
                });
            }
            Err(diagnostics) => output.diagnostics.extend(diagnostics),
        }
        output
    });
    report(&output);
    match given {
        Some(given) if output.diagnostics.is_empty() => live(given),
        _ => 1,
    }
}

/// The graph that the target of `run` names, and the evaluation to fire: the
/// push source `push`, else the main! nodes. With `need_entry`, a graph with
/// neither is an error.
fn resolve_run<'a>(
    ready: &'a Ready,
    sources: &'a [Source],
    target: usize,
    name: Option<&str>,
    push: Option<&str>,
    need_entry: bool,
) -> Result<Run<'a>, Vec<String>> {
    let target = target_graph(ready, sources, target, name).map_err(Vec::from_iter)?;
    let Target {
        label,
        name,
        labels,
        graph,
    } = &target;
    let env = ready.env();
    let get_node = |ca: &gantz_ca::ContentAddr| env.node(ca);
    let main = gantz_io::main_bang::entrypoint(graph);
    let pushes = push_sources(&get_node, graph);
    let entry = match (push, &main) {
        (Some(node), _) => {
            let path = node_path(*labels, node);
            match pushes.iter().find(|(p, _)| Some(p) == path.as_ref()) {
                Some((_, ep)) => Some(ep.clone()),
                None => {
                    return Err(vec![format!(
                        "{label}: graph `{name}`: no push source `{node}`. Push sources: {}",
                        push_sources_text(&pushes, *labels),
                    )]);
                }
            }
        }
        (None, Some(main)) => Some(main.clone()),
        (None, None) if !need_entry => None,
        (None, None) => {
            return Err(vec![format!(
                "{label}: graph `{name}`: no main! node, pass --push <NODE>. Push sources: {}",
                push_sources_text(&pushes, *labels),
            )]);
        }
    };
    Ok(Run {
        target,
        entry,
        main,
    })
}

/// The push sources of the graph and its nested graphs, as each node's path
/// and push entrypoint, in path order.
fn push_sources(
    get_node: gantz_core::node::GetNode<'_>,
    graph: &gantz_core::node::graph::Graph<gantz_egui::node::DynNode>,
) -> Vec<(Vec<gantz_core::node::Id>, gantz_core::compile::Entrypoint)> {
    let push = gantz_core::compile::EvalKind::Push;
    let mut sources: Vec<_> = gantz_core::compile::push_pull_entrypoints(get_node, graph)
        .into_iter()
        .filter_map(|ep| {
            let source = ep.0.first().filter(|s| s.kind == push)?;
            Some((source.path.clone(), ep))
        })
        .collect();
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    sources.dedup_by(|a, b| a.0 == b.0);
    sources
}

/// The path of the node that `node` names. That is a node label at the
/// graph's root, or else a `/`-joined path of node ids.
fn node_path(
    labels: Option<&HashMap<String, usize>>,
    node: &str,
) -> Option<Vec<gantz_core::node::Id>> {
    match labels.and_then(|labels| labels.get(node)) {
        Some(&ix) => Some(vec![ix]),
        None => node.split('/').map(|id| id.parse().ok()).collect(),
    }
}

/// The label of the node at `path`, if the node is at the graph's root and
/// the file labels it.
fn node_label<'a>(
    labels: Option<&'a HashMap<String, usize>>,
    path: &[gantz_core::node::Id],
) -> Option<&'a str> {
    let [id] = path else {
        return None;
    };
    let (label, _) = labels?.iter().find(|(_, ix)| *ix == id)?;
    Some(label)
}

/// The push sources as `--push` accepts them, by label or else by path.
fn push_sources_text(
    pushes: &[(Vec<gantz_core::node::Id>, gantz_core::compile::Entrypoint)],
    labels: Option<&HashMap<String, usize>>,
) -> String {
    let names: Vec<String> = pushes
        .iter()
        .map(|(path, _)| node_label(labels, path).map_or_else(|| path_text(path), str::to_string))
        .collect();
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    }
}
