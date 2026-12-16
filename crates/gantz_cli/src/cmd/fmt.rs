use super::{Output, SeedArgs, load, run_files};
use crate::Conf;
use crate::headless::Source;
use clap::Args;
use std::ops::Range;
use std::path::PathBuf;

#[derive(Args)]
pub struct FmtArgs {
    #[command(flatten)]
    seed: SeedArgs,
    /// Report files that are not canonical and write nothing.
    #[arg(long)]
    check: bool,
    /// The .gantz files to rewrite.
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

pub(crate) fn run(args: FmtArgs, conf: &Conf) -> i32 {
    run_files(conf, &args.seed, &args.files, |s, t| {
        fmt(conf, s, t, args.check)
    })
}

/// Whether the document carries `(commits ...)` or `(names ...)` tables, as
/// GUI exports do, rather than naming its graphs inline.
pub(crate) fn is_address_mode(text: &str) -> bool {
    use gantz_format::sexpr;
    sexpr::read(text).is_ok_and(|forms| {
        forms.iter().any(|form| {
            sexpr::list_args(form)
                .and_then(|args| args.first())
                .and_then(sexpr::as_symbol)
                .is_some_and(|head| head == "commits" || head == "names")
        })
    })
}

/// Rewrite each target to its canonical form, keeping the mode the file is
/// in. Under `check`, targets that differ are diagnostics and nothing is
/// written.
pub fn fmt(conf: &Conf, sources: &[Source], targets: Range<usize>, check: bool) -> Output {
    let codec = &conf.codec;
    let (loaded, mut output) = load(conf, sources, targets.clone());
    for ix in targets {
        let Ok(parsed) = &loaded.parsed[ix] else {
            continue;
        };
        let label = &sources[ix].label;
        // The parse succeeded, so the bytes are UTF-8.
        let Ok(text) = std::str::from_utf8(&sources[ix].bytes) else {
            continue;
        };
        let canonical = if is_address_mode(text) {
            gantz_edit::format::to_string(&parsed.registry, codec.data())
        } else {
            gantz_edit::format::to_string_named(&parsed.registry, codec.data())
        };
        let canonical = match canonical {
            Ok(canonical) => canonical,
            Err(e) => {
                output.diagnostics.push(format!("{label}: {e}"));
                continue;
            }
        };
        if canonical == text {
            continue;
        }
        if check {
            output.diagnostics.push(format!("{label}: not formatted"));
        } else {
            output.writes.push((ix, canonical));
        }
    }
    output
}
