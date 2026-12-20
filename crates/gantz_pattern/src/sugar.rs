//! `.gantz` keyword sugar for the pattern node set.
//!
//! [`PatternSugar`] provides `(pat.mini "notation")`, the keyed nodes such as
//! `(pat.key "key")`, `(sched.split "key" n)`, `(pat.plot <keyword>...)` and
//! `(pat.timeline <keyword>...)`. Compose it with the
//! other crates' sugars via [`gantz_format::Sugars`]. The keywords from
//! before the `pat.` namespace, `pmini` and `pplot`, still read.

use crate::plot as pplot;
use crate::timeline as ptimeline;
use crate::{
    Pget, Pkey, Plensecs, Pmini, Pplot, Ptimeline, Pwindow, SchedGate, SchedPick, SchedSplit,
};
use gantz_format::{Datum, FormatError, Sugar, SugarArgs, node_datum};
use gantz_nodedef::NodeDef;

/// Keyword sugar for [`Pmini`], the keyed nodes, [`Pplot`] and [`Ptimeline`].
#[derive(Clone, Copy, Debug, Default)]
pub struct PatternSugar;

/// The [`Pmini`] keyword, also its builtin name.
pub const MINI: &str = "pat.mini";

/// The [`Pkey`] keyword, also its builtin name.
pub const KEY: &str = "pat.key";

/// The [`SchedPick`] keyword, also its builtin name.
pub const PICK: &str = "sched.pick";

/// The [`Pget`] keyword, also its builtin name.
pub const GET: &str = "pat.get";

/// The [`Plensecs`] keyword, also its builtin name.
pub const LENSECS: &str = "pat.lensecs";

/// The [`SchedGate`] keyword, also its builtin name.
pub const GATE: &str = "sched.gate";

/// The [`SchedSplit`] keyword, also its builtin name.
pub const SPLIT: &str = "sched.split";

/// The [`Pwindow`] keyword, also its builtin name.
pub const WINDOW: &str = "pat.window";

/// The nodes with a key and no other field, as their keywords and tags.
const KEYED: &[(&str, &str)] = &[
    (KEY, Pkey::TAG),
    (PICK, SchedPick::TAG),
    (GET, Pget::TAG),
    (LENSECS, Plensecs::TAG),
    (GATE, SchedGate::TAG),
];

/// The count of outputs of a [`SchedSplit`] written without one.
const SPLIT_DEFAULT: u64 = 2;

/// The [`Pmini`] keyword from before the `pat.` namespace.
const OLD_MINI: &str = "pmini";

impl Sugar for PatternSugar {
    fn read_spec(&self, head: &str, args: SugarArgs<'_>) -> Result<Option<Datum>, FormatError> {
        match head {
            MINI | OLD_MINI => {
                let src = args.str_at(0).unwrap_or_default();
                Ok(Some(node_datum(Pmini::TAG, vec![("src", Datum::Str(src))])))
            }
            SPLIT => {
                let n = match args.int_at(1)? {
                    Some(n) => {
                        u64::try_from(n).map_err(|_| args.malformed_at(1, "a negative count"))?
                    }
                    None => SPLIT_DEFAULT,
                };
                Ok(Some(split_datum(args.str_at(0), n)))
            }
            WINDOW => Ok(Some(node_datum(Pwindow::TAG, vec![]))),
            pplot::KEYWORD | pplot::OLD_KEYWORD => pplot::read_spec(args).map(Some),
            ptimeline::KEYWORD => ptimeline::read_spec(args).map(Some),
            head => Ok(keyed_tag(head).map(|tag| key_datum(tag, args.str_at(0)))),
        }
    }

    fn read_bare(&self, keyword: &str) -> Option<Datum> {
        match keyword {
            MINI | OLD_MINI => Some(node_datum(
                Pmini::TAG,
                vec![("src", Datum::Str(String::new()))],
            )),
            SPLIT => Some(split_datum(None, SPLIT_DEFAULT)),
            WINDOW => Some(node_datum(Pwindow::TAG, vec![])),
            pplot::KEYWORD | pplot::OLD_KEYWORD => pplot::read_bare(),
            ptimeline::KEYWORD => ptimeline::read_bare(),
            keyword => keyed_tag(keyword).map(|tag| key_datum(tag, None)),
        }
    }

    fn write_spec(&self, tag: &str, node: &Datum) -> Option<String> {
        if tag == Pmini::TAG {
            let src = node.get("src").and_then(Datum::as_str).unwrap_or("");
            return Some(format!("({MINI} {src:?})"));
        }
        let key = || node.get("key").and_then(Datum::as_str).unwrap_or("");
        if tag == SchedSplit::TAG {
            let n = node.get("n").and_then(Datum::as_i64).unwrap_or(0);
            return Some(format!("({SPLIT} {:?} {n})", key()));
        }
        if let Some(keyword) = keyed_keyword(tag) {
            return Some(format!("({keyword} {:?})", key()));
        }
        if tag == Pplot::TAG {
            return pplot::write_spec(node);
        }
        if tag == Ptimeline::TAG {
            return ptimeline::write_spec(node);
        }
        if tag == Pwindow::TAG {
            return Some(WINDOW.to_string());
        }
        None
    }

    fn keyword_for_tag(&self, tag: &str) -> Option<&str> {
        if tag == Pmini::TAG {
            return Some(MINI);
        }
        if tag == SchedSplit::TAG {
            return Some(SPLIT);
        }
        if let Some(keyword) = keyed_keyword(tag) {
            return Some(keyword);
        }
        if tag == Pplot::TAG {
            return Some(pplot::KEYWORD);
        }
        if tag == Ptimeline::TAG {
            return Some(ptimeline::KEYWORD);
        }
        if tag == Pwindow::TAG {
            return Some(WINDOW);
        }
        None
    }
}

/// The tag of the keyed node with the given keyword.
fn keyed_tag(keyword: &str) -> Option<&'static str> {
    KEYED
        .iter()
        .find(|(k, _)| *k == keyword)
        .map(|(_, tag)| *tag)
}

/// The keyword of the keyed node with the given tag.
fn keyed_keyword(tag: &str) -> Option<&'static str> {
    KEYED
        .iter()
        .find(|(_, t)| *t == tag)
        .map(|(keyword, _)| *keyword)
}

/// The stored form of a keyed node.
fn key_datum(tag: &str, key: Option<String>) -> Datum {
    let key = Datum::Str(key.unwrap_or_default());
    node_datum(tag, vec![("key", key)])
}

/// The stored form of a [`SchedSplit`] node.
fn split_datum(key: Option<String>, n: u64) -> Datum {
    let key = Datum::Str(key.unwrap_or_default());
    node_datum(
        SchedSplit::TAG,
        vec![("key", key), ("n", Datum::from_u64(n))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gantz_format::sexpr;

    fn read(text: &str) -> Datum {
        let exprs = sexpr::read(text).expect("read");
        let args = sexpr::list_args(&exprs[0]).expect("list");
        let head = sexpr::as_symbol(&args[0]).expect("head");
        PatternSugar
            .read_spec(&head, SugarArgs::new(&args[1..], text))
            .expect("read_spec")
            .expect("recognised")
    }

    // `(pat.mini "notation")` round-trips through read and write, escaping
    // quotes in the notation.
    #[test]
    fn pm_round_trips() {
        let d = read(r#"(pat.mini "bd(3,8) ~ [sn sn]")"#);
        assert_eq!(
            d.get("src").and_then(Datum::as_str),
            Some("bd(3,8) ~ [sn sn]")
        );
        assert_eq!(
            PatternSugar.write_spec(Pmini::TAG, &d).as_deref(),
            Some(r#"(pat.mini "bd(3,8) ~ [sn sn]")"#),
        );
        // Bare `pat.mini` reads as an empty notation.
        let empty = node_datum(Pmini::TAG, vec![("src", Datum::Str(String::new()))]);
        assert_eq!(PatternSugar.read_bare("pat.mini"), Some(empty.clone()));
        assert_eq!(PatternSugar.keyword_for_tag(Pmini::TAG), Some("pat.mini"));
        // The old keyword still reads.
        assert_eq!(read(r#"(pmini "bd(3,8) ~ [sn sn]")"#), d);
        assert_eq!(PatternSugar.read_bare("pmini"), Some(empty));
    }

    #[test]
    fn stored_spans_round_trip_without_snapping_or_clamping() {
        for (keyword, tag) in [
            (pplot::KEYWORD, Pplot::TAG),
            (ptimeline::KEYWORD, Ptimeline::TAG),
        ] {
            let text = format!("({keyword} #:start -1/7 #:end 8/7)");
            assert_eq!(PatternSugar.write_spec(tag, &read(&text)), Some(text));
        }
    }

    // The keyed nodes round-trip through read and write, and read bare as
    // an empty key.
    #[test]
    fn keyed_nodes_round_trip() {
        for &(keyword, tag) in KEYED {
            let text = format!(r#"({keyword} "freq")"#);
            let d = read(&text);
            assert_eq!(d.get("key").and_then(Datum::as_str), Some("freq"));
            assert_eq!(PatternSugar.write_spec(tag, &d), Some(text));
            assert_eq!(PatternSugar.keyword_for_tag(tag), Some(keyword));
            let empty = node_datum(tag, vec![("key", Datum::Str(String::new()))]);
            assert_eq!(PatternSugar.read_bare(keyword), Some(empty));
        }
    }

    // `(sched.split "key" n)` round-trips through read and write. Without a
    // count, and bare, it reads with two outputs.
    #[test]
    fn split_round_trips() {
        let d = read(r#"(sched.split "voice" 4)"#);
        assert_eq!(d.get("key").and_then(Datum::as_str), Some("voice"));
        assert_eq!(d.get("n").and_then(Datum::as_i64), Some(4));
        assert_eq!(
            PatternSugar.write_spec(SchedSplit::TAG, &d).as_deref(),
            Some(r#"(sched.split "voice" 4)"#),
        );
        assert_eq!(PatternSugar.keyword_for_tag(SchedSplit::TAG), Some(SPLIT));
        let two = split_datum(Some("voice".into()), 2);
        assert_eq!(read(r#"(sched.split "voice")"#), two);
        assert_eq!(PatternSugar.read_bare(SPLIT), Some(split_datum(None, 2)));
    }
}
