use super::{Output, SeedArgs, compile_diagnostics, ready, run_files};
use crate::Conf;
use crate::headless::{self, Source};
use clap::Args;
use std::ops::Range;
use std::path::PathBuf;

#[derive(Args)]
pub struct CheckArgs {
    #[command(flatten)]
    seed: SeedArgs,
    /// The .gantz files to check.
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

pub(crate) fn run(args: CheckArgs, conf: &Conf) -> i32 {
    run_files(conf, &args.seed, &args.files, |s, t| check(conf, s, t))
}

/// Compile every named graph the targets define.
pub fn check(conf: &Conf, sources: &[Source], targets: Range<usize>) -> Output {
    let (ready, mut output) = ready(conf, sources, targets.clone());
    let env = ready.env();
    let get_node = |ca: &gantz_ca::ContentAddr| env.node(ca);
    for ix in targets {
        let Ok(parsed) = &ready.loaded.parsed[ix] else {
            continue;
        };
        let label = &sources[ix].label;
        for (name, _) in parsed.registry.heads() {
            let head = gantz_ca::Head::Branch(name.clone());
            let Some(graph) = headless::head_graph(&ready.reified, &ready.loaded.registry, &head)
            else {
                output
                    .diagnostics
                    .push(format!("{label}: graph `{name}`: no head graph"));
                continue;
            };
            if let Err(e) = headless::init(conf, &get_node, graph) {
                output
                    .diagnostics
                    .extend(compile_diagnostics(label, name, &e));
            }
        }
    }
    output
}
