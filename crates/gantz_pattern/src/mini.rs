//! Mini-notation parsing, emitting `gantz/pattern` combinator source.
//!
//! The grammar:
//!
//! - Whitespace-separated steps fill a cycle. `~` is a rest.
//! - `[a b]` nests a subsequence in one step. `[a, b]` stacks sequences.
//! - `<a b>` alternates its steps across cycles. A weight holds a step
//!   for that many cycles.
//! - `{a b c, d e}` stacks sequences as a polymeter. Each plays at the
//!   step rate of the first. `{a b c}%8` plays 8 steps per cycle instead,
//!   and `{a b c}%<4 8>` takes the step count from a pattern.
//! - `a*2` and `a/2` speed a step up or down.
//! - `a@3` weights a step and `_` extends the previous step.
//! - `a(3,8)` and `a(3,8,1)` apply a euclidean mask to the step. Each
//!   argument is an integer or a pattern of integers, as in `a(<3 5>,8)`.
//!   A negative count inverts the mask.
//! - Atoms parse as numbers when possible. `3%4` is the exact rational
//!   3/4. A `/` always slows the step before it. Other atoms are symbols.
//!   A symbol may hold a `:` after its first character, as in `bd:3`.
//!
//! Parsing happens at graph compile time in the `pat.mini` node, so the
//! runtime never tokenizes. [`steel_src`] returns combinator source for
//! the node's expr, or `None` for malformed input. The node reports that
//! as a compile error.

use num_rational::Ratio;

/// Steps per cycle, as in `pat//grid`.
pub(crate) const GRID: i64 = 1920;

/// Characters that terminate a word and stand alone as tokens.
const SPECIALS: &str = "[]<>{}(),*/@~";

/// Characters permitted inside word tokens, beyond alphanumerics. Words
/// are emitted verbatim into steel source (numbers) or quoted as symbols,
/// so the set excludes anything that could escape a symbol or literal.
const WORD_EXTRAS: &str = "-_.#!?&=^+%~$:";

#[derive(Debug, PartialEq)]
enum Tok {
    Word(String),
    Sym(char),
}

/// Combinator source for the notation string, or `None` when malformed.
pub fn steel_src(src: &str) -> Option<String> {
    let toks = tokenize(src)?;
    let (out, rest) = seq(&toks, &[])?;
    if rest.is_empty() { Some(out) } else { None }
}

fn tokenize(src: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks = Vec::new();
    let mut word = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // A % directly between the digits of a number writes an exact
        // rational. The number token holds it as `n/d`.
        let ratio_percent = c == '%'
            && word.chars().last().is_some_and(|p| p.is_ascii_digit())
            && word.chars().all(|p| p.is_ascii_digit() || p == '-')
            && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit());
        // A % directly after } sets a polymeter's steps. Elsewhere it is a
        // word character.
        let steps_percent = c == '%' && i > 0 && chars[i - 1] == '}';
        if c.is_whitespace() {
            flush(&mut word, &mut toks);
        } else if steps_percent || SPECIALS.contains(c) {
            flush(&mut word, &mut toks);
            toks.push(Tok::Sym(c));
        } else if ratio_percent {
            word.push('/');
        } else if c.is_ascii_alphanumeric() || WORD_EXTRAS.contains(c) {
            word.push(c);
        } else {
            return None;
        }
        i += 1;
    }
    flush(&mut word, &mut toks);
    Some(toks)
}

fn flush(word: &mut String, toks: &mut Vec<Tok>) {
    if !word.is_empty() {
        toks.push(Tok::Word(std::mem::take(word)));
    }
}

/// Parse terms until one of `closers`, left unconsumed, or exhaustion,
/// into one pattern.
fn seq<'t>(toks: &'t [Tok], closers: &[char]) -> Option<(String, &'t [Tok])> {
    let (pairs, toks) = steps(toks, closers)?;
    Some((assemble(pairs), toks))
}

/// Weighted steps, as `(weight, pattern-src)` pairs.
type Steps = Vec<(Ratio<i64>, String)>;

/// Parse terms until one of `closers`, left unconsumed, or exhaustion.
fn steps<'t>(mut toks: &'t [Tok], closers: &[char]) -> Option<(Steps, &'t [Tok])> {
    let mut pairs: Steps = Vec::new();
    loop {
        match toks.first() {
            None => break,
            Some(Tok::Sym(c)) if closers.contains(c) => break,
            Some(Tok::Word(w)) if w == "_" => {
                let last = pairs.last_mut()?;
                last.0 += Ratio::from_integer(1);
                toks = &toks[1..];
            }
            _ => {
                let (pair, rest) = term(toks)?;
                pairs.push(pair);
                toks = rest;
            }
        }
    }
    Some((pairs, toks))
}

/// Assemble steps with fastcat, or timecat when weighted.
fn assemble(pairs: Steps) -> String {
    let one = Ratio::from_integer(1);
    if pairs.is_empty() {
        "pat/silence".to_string()
    } else if pairs.iter().all(|(w, _)| *w == one) {
        if pairs.len() == 1 {
            pairs.into_iter().next().unwrap().1
        } else {
            let ps: Vec<String> = pairs.into_iter().map(|(_, p)| p).collect();
            format!("(pat/fastcat (list {}))", ps.join(" "))
        }
    } else {
        let ws: Vec<String> = pairs
            .into_iter()
            .map(|(w, p)| format!("(list {} {p})", ratio_lit(w)))
            .collect();
        format!("(pat/timecat (list {}))", ws.join(" "))
    }
}

fn ratio_lit(r: Ratio<i64>) -> String {
    if r.is_integer() {
        r.numer().to_string()
    } else {
        format!("{}/{}", r.numer(), r.denom())
    }
}

/// A factor with its modifiers, as a `(weight, pattern-src)` pair.
fn term(toks: &[Tok]) -> Option<((Ratio<i64>, String), &[Tok])> {
    let (mut p, mut toks) = factor(toks)?;
    let mut weight = Ratio::from_integer(1);
    loop {
        match toks.first() {
            Some(Tok::Sym('*')) => {
                let (n, rest) = number_lit(&toks[1..])?;
                p = format!("(pat/fast (pat/rationalize {n}) {p})");
                toks = rest;
            }
            Some(Tok::Sym('/')) => {
                let (n, rest) = number_lit(&toks[1..])?;
                p = format!("(pat/slow (pat/rationalize {n}) {p})");
                toks = rest;
            }
            Some(Tok::Sym('@')) => {
                let (n, rest) = ratio(&toks[1..])?;
                weight = n;
                toks = rest;
            }
            Some(Tok::Sym('(')) => {
                let (k, rest) = euclid_arg(&toks[1..])?;
                let rest = expect(rest, ',')?;
                let (n, rest) = euclid_arg(rest)?;
                let (r, rest) = match rest.first() {
                    Some(Tok::Sym(',')) => euclid_arg(&rest[1..])?,
                    _ => (EuclidArg::Int(0), rest),
                };
                let rest = expect(rest, ')')?;
                p = euclid(p, [(k, "k"), (n, "n"), (r, "r")]);
                toks = rest;
            }
            _ => break,
        }
    }
    Some(((weight, p), toks))
}

/// A euclid argument: an integer, or the source of a pattern of integers.
enum EuclidArg {
    Int(i64),
    Pat(String),
}

/// A euclid argument until `,` or `)`, left unconsumed. A lone number
/// must be an integer. Anything else parses as a sequence of integers.
fn euclid_arg(toks: &[Tok]) -> Option<(EuclidArg, &[Tok])> {
    match toks {
        [Tok::Word(w), Tok::Sym(',' | ')'), ..] if parse_number(w).is_some() => {
            int(toks).map(|(i, rest)| (EuclidArg::Int(i), rest))
        }
        _ => {
            let (p, rest) = seq(toks, &[',', ')'])?;
            let arg = &toks[..toks.len() - rest.len()];
            let ints = atoms_all(arg, |w| w == "_" || w.parse::<i64>().is_ok());
            (ints && !arg.is_empty()).then_some((EuclidArg::Pat(p), rest))
        }
    }
}

/// Whether each atom of the tokens passes `ok`. A word is an atom unless
/// it is the operand of a modifier.
fn atoms_all(toks: &[Tok], ok: impl Fn(&str) -> bool) -> bool {
    toks.iter().enumerate().all(|(i, t)| match t {
        Tok::Word(w) => (i > 0 && matches!(toks[i - 1], Tok::Sym('*' | '/' | '@' | '%'))) || ok(w),
        Tok::Sym(_) => true,
    })
}

/// Apply the euclidean mask to `p`. An integer argument goes in as it is.
/// A pattern argument rebuilds the mask for each of its values, so the
/// structure comes from whichever mask is current.
fn euclid(p: String, args: [(EuclidArg, &str); 3]) -> String {
    let [k, n, r] = args.each_ref().map(|(arg, var)| match arg {
        EuclidArg::Int(i) => i.to_string(),
        EuclidArg::Pat(_) => var.to_string(),
    });
    let mut out = format!("(pat/euclid-with {p} {k} {n} {r})");
    for (arg, var) in args.into_iter().rev() {
        if let EuclidArg::Pat(src) = arg {
            out = format!("(pat/inner-join (pat/map (lambda ({var}) {out}) {src}))");
        }
    }
    out
}

fn factor(toks: &[Tok]) -> Option<(String, &[Tok])> {
    match toks.first()? {
        Tok::Sym('~') => Some(("pat/silence".to_string(), &toks[1..])),
        Tok::Sym('[') => group(&toks[1..]),
        Tok::Sym('<') => alt(&toks[1..]),
        Tok::Sym('{') => poly(&toks[1..]),
        Tok::Word(w) if w != "_" => Some((atom(w)?, &toks[1..])),
        _ => None,
    }
}

fn atom(word: &str) -> Option<String> {
    if parse_number(word).is_some() {
        Some(format!("(pat/pure {word})"))
    } else if word
        .chars()
        .all(|c| c.is_ascii_digit() || "./-".contains(c))
    {
        // Number-shaped but unparseable, for example a zero denominator.
        // Quoting it as a symbol would emit an invalid steel literal.
        None
    } else if word.starts_with(':') {
        // A `:` joins a name to what follows it. It does not start one.
        None
    } else {
        Some(format!("(pat/pure '{word})"))
    }
}

/// Comma-separated sequences until `]`, stacked when there are several.
fn group(mut toks: &[Tok]) -> Option<(String, &[Tok])> {
    let mut seqs = Vec::new();
    loop {
        let (s, rest) = seq(toks, &[',', ']'])?;
        seqs.push(s);
        match rest.first()? {
            Tok::Sym(',') => toks = &rest[1..],
            Tok::Sym(']') => {
                let out = if seqs.len() == 1 {
                    seqs.into_iter().next().unwrap()
                } else {
                    format!("(pat/stack (list {}))", seqs.join(" "))
                };
                return Some((out, &rest[1..]));
            }
            _ => return None,
        }
    }
}

/// Comma-separated sequences until `}`, stacked as a polymeter. Each
/// sequence plays at `base` steps per cycle, where `base` is the number
/// or the pattern of numbers after `}%`, or the step count of the first
/// sequence.
fn poly(mut toks: &[Tok]) -> Option<(String, &[Tok])> {
    // Each sequence with its step count, the sum of its weights.
    let mut seqs = Vec::new();
    loop {
        let (pairs, rest) = steps(toks, &[',', '}'])?;
        let count: Ratio<i64> = pairs.iter().map(|(w, _)| *w).sum();
        seqs.push((count, assemble(pairs)));
        let closer = rest.first()?;
        toks = &rest[1..];
        if *closer == Tok::Sym('}') {
            break;
        }
    }
    let zero = Ratio::from_integer(0);
    let mut base = seqs[0].0;
    // The source of a pattern of step counts, when `%` has more than one
    // number after it.
    let mut rate = None;
    if toks.first() == Some(&Tok::Sym('%')) {
        // The step counts take all terms up to the end of the sequence.
        let (src, rest) = seq(&toks[1..], &[']', '>', '}', ',', ')'])?;
        let arg = &toks[1..toks.len() - rest.len()];
        toks = rest;
        match arg {
            [Tok::Word(w)] => base = parse_number(w).filter(|n| *n > zero)?,
            _ if !arg.is_empty() && atoms_all(arg, |w| parse_number(w).is_some()) => {
                rate = Some(src)
            }
            _ => return None,
        }
    }
    let mut ps: Vec<String> = seqs
        .into_iter()
        .map(|(count, p)| {
            let count_lit = ratio_lit(count);
            match &rate {
                _ if count == zero || (rate.is_none() && count == base) => p,
                Some(_) => format!("(pat/fast (/ (pat/rationalize s) {count_lit}) {p})"),
                None => format!("(pat/fast {} {p})", ratio_lit(base / count)),
            }
        })
        .collect();
    let mut out = if ps.len() == 1 {
        ps.remove(0)
    } else {
        format!("(pat/stack (list {}))", ps.join(" "))
    };
    if let Some(src) = rate {
        out = format!("(pat/inner-join (pat/map (lambda (s) {out}) {src}))");
    }
    Some((out, toks))
}

/// Terms until `>`, alternated one per cycle. A weighted step holds for
/// that many cycles.
fn alt(toks: &[Tok]) -> Option<(String, &[Tok])> {
    let (pairs, rest) = steps(toks, &['>'])?;
    let rest = expect(rest, '>')?;
    let one = Ratio::from_integer(1);
    let out = if pairs.is_empty() {
        return None;
    } else if pairs.iter().all(|(w, _)| *w == one) {
        let ps: Vec<String> = pairs.into_iter().map(|(_, p)| p).collect();
        format!("(pat/slowcat (list {}))", ps.join(" "))
    } else {
        let total: Ratio<i64> = pairs.iter().map(|(w, _)| *w).sum();
        format!("(pat/slow {} {})", ratio_lit(total), assemble(pairs))
    };
    Some((out, rest))
}

fn expect(toks: &[Tok], sym: char) -> Option<&[Tok]> {
    match toks.first()? {
        Tok::Sym(c) if *c == sym => Some(&toks[1..]),
        _ => None,
    }
}

/// The next token as a verbatim number literal for emission.
fn number_lit(toks: &[Tok]) -> Option<(String, &[Tok])> {
    match toks.first()? {
        Tok::Word(w) if parse_number(w).is_some() => Some((w.clone(), &toks[1..])),
        _ => None,
    }
}

/// The next token as an exact ratio. Weights need arithmetic for `_`.
fn ratio(toks: &[Tok]) -> Option<(Ratio<i64>, &[Tok])> {
    match toks.first()? {
        Tok::Word(w) => Some((parse_number(w)?, &toks[1..])),
        _ => None,
    }
}

/// The next token as an integer, for euclid parameters.
fn int(toks: &[Tok]) -> Option<(i64, &[Tok])> {
    let (r, rest) = ratio(toks)?;
    if r.is_integer() {
        Some((r.to_integer(), rest))
    } else {
        None
    }
}

/// Parse a word as an exact ratio. An integer, an `n/d` rational, or a
/// float snapped to the 1/1920 grid, mirroring `pat/rationalize`.
pub(crate) fn parse_number(word: &str) -> Option<Ratio<i64>> {
    if let Ok(i) = word.parse::<i64>() {
        return Some(Ratio::from_integer(i));
    }
    if let Some((n, d)) = word.split_once('/') {
        let (n, d) = (n.parse::<i64>().ok()?, d.parse::<i64>().ok()?);
        if d == 0 {
            return None;
        }
        return Some(Ratio::new(n, d));
    }
    let f = word.parse::<f64>().ok()?;
    snap(f)
}

/// Snap a float to the nearest 1/1920 of a cycle, mirroring
/// `pat/rationalize`. `None` for a non-finite float.
pub(crate) fn snap(f: f64) -> Option<Ratio<i64>> {
    f.is_finite()
        .then(|| Ratio::new((f * GRID as f64).round() as i64, GRID))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emission_shapes() {
        assert_eq!(steel_src("bd").unwrap(), "(pat/pure 'bd)");
        assert_eq!(
            steel_src("bd sn").unwrap(),
            "(pat/fastcat (list (pat/pure 'bd) (pat/pure 'sn)))",
        );
        assert_eq!(steel_src("~").unwrap(), "pat/silence");
        assert_eq!(steel_src("0.5").unwrap(), "(pat/pure 0.5)");
        assert_eq!(steel_src("3%4").unwrap(), "(pat/pure 3/4)");
        // A / always slows the step before it.
        assert_eq!(
            steel_src("3/4").unwrap(),
            "(pat/slow (pat/rationalize 4) (pat/pure 3))",
        );
        assert_eq!(
            steel_src("bd*2").unwrap(),
            "(pat/fast (pat/rationalize 2) (pat/pure 'bd))",
        );
        assert_eq!(
            steel_src("[a b]/2").unwrap(),
            "(pat/slow (pat/rationalize 2) (pat/fastcat (list (pat/pure 'a) (pat/pure 'b))))",
        );
        assert_eq!(
            steel_src("<c d>").unwrap(),
            "(pat/slowcat (list (pat/pure 'c) (pat/pure 'd)))",
        );
        assert_eq!(
            steel_src("[a, b]").unwrap(),
            "(pat/stack (list (pat/pure 'a) (pat/pure 'b)))",
        );
        assert_eq!(
            steel_src("a@3 b").unwrap(),
            "(pat/timecat (list (list 3 (pat/pure 'a)) (list 1 (pat/pure 'b))))",
        );
        assert_eq!(steel_src("a@3 b").unwrap(), steel_src("a _ _ b").unwrap());
        assert_eq!(
            steel_src("bd(3,8)").unwrap(),
            "(pat/euclid-with (pat/pure 'bd) 3 8 0)",
        );
        assert_eq!(
            steel_src("bd(3,8,1)").unwrap(),
            "(pat/euclid-with (pat/pure 'bd) 3 8 1)",
        );
        // Fractional weights stay exact.
        assert_eq!(
            steel_src("a@1%2 b").unwrap(),
            "(pat/timecat (list (list 1/2 (pat/pure 'a)) (list 1 (pat/pure 'b))))",
        );
        // A lone polymeter sequence at its own step rate is the sequence.
        assert_eq!(steel_src("{a b}").unwrap(), steel_src("[a b]").unwrap());
        // A weight counts as that many steps.
        assert_eq!(
            steel_src("{a@3 b}%2").unwrap(),
            "(pat/fast 1/2 (pat/timecat (list (list 3 (pat/pure 'a)) (list 1 (pat/pure 'b)))))",
        );
        // Outside a polymeter, % stays a word character.
        assert_eq!(steel_src("a%b").unwrap(), "(pat/pure 'a%b)");
        assert_eq!(
            steel_src("bd(<3 5>,8)").unwrap(),
            "(pat/inner-join (pat/map (lambda (k) (pat/euclid-with (pat/pure 'bd) k 8 0)) \
             (pat/slowcat (list (pat/pure 3) (pat/pure 5)))))",
        );
    }

    #[test]
    fn malformed_is_none() {
        for src in [
            "bd [",
            "*2",
            "<a",
            "bd(3",
            ")",
            "_ bd",
            "<>",
            "bd(3.5,8)",
            "1%0",
            "bd\"quote",
            "bd(3,8",
            "[a,",
            "{a b",
            "{a b}%",
            "{a b}%0",
            "a b}",
            "bd(,8)",
            "bd(3,)",
            // A euclid argument holds integers only.
            "bd(<3 x>,8)",
            "bd(<3 2.5>,8)",
            ":3",
            // A polymeter's step counts are numbers.
            "{a b c}%4 x",
        ] {
            assert!(steel_src(src).is_none(), "{src:?} should fail");
        }
        // Empty and whitespace-only inputs are silence, not failures.
        assert_eq!(steel_src("").unwrap(), "pat/silence");
        assert_eq!(steel_src("   ").unwrap(), "pat/silence");
    }
}
