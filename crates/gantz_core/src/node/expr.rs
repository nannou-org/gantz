use crate::node::{self, Node};
use gantz_nodetag::NodeTag;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fmt, str::FromStr};
use steel::{
    parser::{ast::Begin, lexer::TokenStream, parser::SyntaxObject, tokens::TokenType},
    steel_vm::engine::Engine,
};
use thiserror::Error;

/// A simple node that allows for representing expressions as nodes.
///
/// For example, the following expression:
///
/// ```ignore
/// (+ $foo $bar)
/// ```
///
/// results in a single node with two inputs, `$foo` and `$bar`, and a single
/// output which is the result of the expression.
///
/// Variables are identified by unique names. If the same `$var` appears
/// multiple times in the expression, it refers to the same inlet.
///
/// ## Trigger input
///
/// An expression always has at least one input. When it contains no `$vars`,
/// for example `(list 1 2 3)`, it still exposes a single trigger input whose
/// value is ignored. A push into it forces the expression to evaluate. This
/// makes it easy to author constant values that fire on demand without a
/// dummy `$bang` variable.
///
/// ## Optional inputs
///
/// Variables prefixed with `$?` are treated as optional inputs. When
/// connected, the value is wrapped as `(Some value)`. When unconnected,
/// `(None)` is substituted. This uses Steel's built-in Option type, so
/// `Some?`, `None?`, and `Some->value` are available.
///
/// ```ignore
/// (+ $a (if (Some? $?b) (Some->value $?b) 0))
/// ```
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, NodeTag)]
pub struct Expr {
    src: String,
    #[serde(skip_serializing_if = "is_default_outputs")]
    outputs: u8,
    /// The registered Steel modules the expression depends on. Omitted from
    /// serialization when empty so pre-existing nodes keep their content
    /// addresses.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    requires: Vec<String>,
    /// Cached unique `$` variable names in order of first appearance.
    /// Skipped during serialization and recomputed on deserialization.
    #[serde(skip)]
    vars: Vec<String>,
}

impl<'de> Deserialize<'de> for Expr {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct ExprData {
            src: String,
            #[serde(default = "default_outputs")]
            outputs: u8,
            #[serde(default)]
            requires: Vec<String>,
        }
        let data = ExprData::deserialize(deserializer)?;
        if data.outputs < 1 || data.outputs > 16 {
            return Err(serde::de::Error::custom(format!(
                "outputs must be in 1..=16, got {}",
                data.outputs,
            )));
        }
        let vars = vars_from_src(&data.src);
        Ok(Expr {
            src: data.src,
            outputs: data.outputs,
            requires: data.requires,
            vars,
        })
    }
}

/// An error occurred while constructing the `Expr` node.
#[derive(Debug, Error)]
pub enum ExprNewError {
    /// Failed to parse a valid expression.
    #[error("failed to parse a valid expr: {err}")]
    InvalidExpr {
        #[from]
        err: steel::rerrs::SteelErr,
    },
    /// The parsed result contained no expression.
    #[error("parsed result contains no expression")]
    Empty,
}

impl Expr {
    /// Construct an `Expr` node from the given Steel expression.
    ///
    /// Returns an `Err` if the given string is not a valid expression when
    /// interpolated with valid sub-expressions.
    ///
    /// ```rust
    /// fn main() {
    ///     let _node = gantz_core::node::Expr::new("(+ $foo $bar)").unwrap();
    /// }
    /// ```
    pub fn new(src: impl Into<String>) -> Result<Self, ExprNewError> {
        let src: String = src.into();
        let vars = vars_from_src(&src);
        // Validate that the source parses successfully.
        let exprs = Engine::emit_ast(&src)?;
        if exprs.is_empty() {
            return Err(ExprNewError::Empty);
        }
        Ok(Expr {
            src,
            outputs: 1,
            requires: vec![],
            vars,
        })
    }

    /// Set the number of outputs for this expression node.
    ///
    /// When `n > 1`, the expression must evaluate to `(list v1 v2 ...)`.
    ///
    /// # Panics
    ///
    /// Panics if `n` is 0 or greater than 16.
    pub fn with_outputs(mut self, n: u8) -> Self {
        assert!(n >= 1 && n <= 16, "outputs must be in 1..=16, got {n}");
        self.outputs = n;
        self
    }

    /// The number of outputs for this expression node.
    pub fn outputs(&self) -> u8 {
        self.outputs
    }

    /// Set the number of outputs in place.
    ///
    /// # Panics
    ///
    /// Panics if `n` is 0 or greater than 16.
    pub fn set_outputs(&mut self, n: u8) {
        assert!(n >= 1 && n <= 16, "outputs must be in 1..=16, got {n}");
        self.outputs = n;
    }

    /// The source string that was used to create this node.
    pub fn src(&self) -> &str {
        &self.src
    }

    /// Set the registered Steel modules the expression depends on. See
    /// [`Node::required_modules`].
    ///
    /// Compilation emits a `(require ...)` for each named module, making
    /// its provided bindings available to the expression.
    pub fn with_requires<I>(mut self, requires: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.requires = requires.into_iter().map(Into::into).collect();
        self
    }

    /// The names of the registered Steel modules the expression depends on.
    pub fn requires(&self) -> &[String] {
        &self.requires
    }

    /// The unique `$` variable names, in order of first appearance.
    ///
    /// Each name maps to the input at the same index. The name includes the
    /// `$` or optional `$?` prefix.
    pub fn vars(&self) -> &[String] {
        &self.vars
    }
}

fn default_outputs() -> u8 {
    1
}

fn is_default_outputs(outputs: &u8) -> bool {
    *outputs == default_outputs()
}

/// Collect unique `$var` names in order of first appearance.
pub(crate) fn collect_unique_vars(tts: TokenStream) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut vars = Vec::new();
    for token in tts {
        // `TokenStream` yields `Result`s. Both the clean and the lex-error
        // token carry a `source` field, so every token's text is visible.
        let src = match &token {
            Ok(t) => t.source,
            Err(e) => e.source,
        };
        if src.starts_with("$") {
            let var_name = src.to_string();
            if seen.insert(var_name.clone()) {
                vars.push(var_name);
            }
        }
    }
    vars
}

/// Extract unique vars from a source string.
pub(crate) fn vars_from_src(src: &str) -> Vec<String> {
    collect_unique_vars(TokenStream::new(src, true, None))
}

/// Whether the source names the `state` binding, as a token of its own. A
/// longer identifier or a string with the word in it does not count.
pub(crate) fn names_state(src: &str) -> bool {
    let state = crate::compile::names::STATE;
    // Most sources have no such text at all, and need no lexing.
    src.contains(state)
        && TokenStream::new(src, true, None).any(|token| match &token {
            Ok(token) => token.source == state,
            Err(error) => error.source == state,
        })
}

/// Replace each `$var` with the corresponding input expression based on variable name.
///
/// Variables with a `$?` prefix are optional inputs. When connected,
/// `(Some <binding>)` is substituted. When unconnected, `(None)` is
/// substituted.
///
/// Regular `$var` variables substitute the binding name when connected and
/// `'()` when unconnected.
fn interpolate_tokens(tts: TokenStream, vars: &[String], inputs: &[Option<String>]) -> String {
    let var_to_index: std::collections::HashMap<&str, usize> = vars
        .iter()
        .enumerate()
        .map(|(i, v)| (v.as_str(), i))
        .collect();

    let tokens = tts.map(|token| {
        // See `collect_unique_vars`. Reconstruct from the `source` field of
        // every token.
        let src = match &token {
            Ok(t) => t.source,
            Err(e) => e.source,
        };
        if src.starts_with("$?") {
            let index = var_to_index.get(src).unwrap();
            match inputs.get(*index).and_then(|o| o.as_ref()) {
                None => "(None)".to_string(),
                Some(in_expr) => format!("(Some {in_expr})"),
            }
        } else if src.starts_with("$") {
            let index = var_to_index.get(src).unwrap();
            match inputs.get(*index).and_then(|o| o.as_ref()) {
                None => "'()".to_string(),
                Some(in_expr) => in_expr.clone(),
            }
        } else {
            src.to_string()
        }
    });
    tokens.collect::<Vec<_>>().join(" ")
}

/// Substitute inputs and wrap multiple forms in a single `begin`.
pub(super) fn interpolated_expr(
    src: &str,
    vars: &[String],
    inputs: &[Option<String>],
) -> node::ExprResult {
    let tokens = TokenStream::new(src, true, None);
    let source = interpolate_tokens(tokens, vars, inputs);
    let mut forms = Engine::emit_ast(&source).map_err(node::ExprError::custom)?;
    if forms.len() == 1 {
        return Ok(forms.remove(0));
    }
    Ok(Begin::new(forms, SyntaxObject::default(TokenType::Begin)).into())
}

impl Node for Expr {
    fn n_inputs(&self, _ctx: node::MetaCtx) -> usize {
        // Always expose at least one input. With no `$vars`, the single input
        // is a trigger whose value is ignored. See the type docs.
        self.vars.len().max(1)
    }

    fn n_outputs(&self, _ctx: node::MetaCtx) -> usize {
        self.outputs as usize
    }

    fn expr(&self, ctx: node::ExprCtx<'_, '_>) -> node::ExprResult {
        interpolated_expr(&self.src, &self.vars, ctx.inputs())
    }

    /// Only generate the state binding if the expr references `state`.
    fn stateful(&self, _ctx: node::MetaCtx) -> bool {
        names_state(self.src())
    }

    /// Registers a state slot in case the expr references `state`.
    fn register(&self, ctx: node::RegCtx<'_, '_>) {
        let (_, path, vm) = ctx.into_parts();
        node::state::init_value_if_absent(vm, path, || steel::SteelVal::Void).unwrap();
    }

    fn required_modules(&self, _ctx: node::MetaCtx) -> Vec<String> {
        self.requires.clone()
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.src)
    }
}

impl FromStr for Expr {
    type Err = ExprNewError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

#[test]
fn test_collect_unique_vars() {
    // All unique vars.
    let vars = vars_from_src("(+ $l $r)");
    assert_eq!(vars, vec!["$l", "$r"]);

    // Duplicate vars appear only once.
    let vars = vars_from_src("(+ $x $x)");
    assert_eq!(vars, vec!["$x"]);

    // Mixed with duplicates, in order of first appearance.
    let vars = vars_from_src("(+ $x $y $x $z $y)");
    assert_eq!(vars, vec!["$x", "$y", "$z"]);

    // No vars.
    let vars = vars_from_src("(+ 1 2)");
    assert_eq!(vars, Vec::<String>::new());

    // Single var.
    let vars = vars_from_src("$foo");
    assert_eq!(vars, vec!["$foo"]);

    // Multiple unique vars.
    let vars = vars_from_src("($a $b $c $d $e)");
    assert_eq!(vars, vec!["$a", "$b", "$c", "$d", "$e"]);

    // Optional vars are captured with $? prefix.
    let vars = vars_from_src("(+ $?a $b)");
    assert_eq!(vars, vec!["$?a", "$b"]);

    // Duplicate optional vars deduplicate.
    let vars = vars_from_src("(if $?x $?x 0)");
    assert_eq!(vars, vec!["$?x"]);

    // Mixed required and optional.
    let vars = vars_from_src("(+ $a $?b $?c)");
    assert_eq!(vars, vec!["$a", "$?b", "$?c"]);
}

// A parse or lex error must surface as an `Err`, never be silently accepted.
// `emit_ast` is the parse gate in both `Expr::new` and `Expr::expr`. The
// token reconstruction in `collect_unique_vars` and `interpolate_tokens` only
// copies each token's source, including `Err` tokens. It cannot swallow an
// error, because `emit_ast` re-lexes the result and propagates it.
#[test]
fn invalid_expr_source_is_rejected() {
    // The construction gate, `Expr::new`.
    assert!(Expr::new("(+ $a").is_err(), "unbalanced paren");
    assert!(
        Expr::new("\"unterminated").is_err(),
        "lex error: unterminated string"
    );
    assert!(Expr::new("").is_err(), "no expression");

    // The compile gate, `Expr::expr`. A malformed source can reach `expr` via
    // deserialization, which does not re-validate. Compilation itself must
    // therefore error rather than emit broken Steel.
    let bad: Expr = serde_json::from_str(r#"{"src":"(+ 1","outputs":1}"#).unwrap();
    let outputs = node::Conns::try_from([true]).unwrap();
    let connected = node::Conns::unconnected(1).unwrap();
    let ctx = node::ExprCtx::new(&|_| None, &[], &[None], &connected, &outputs);
    assert!(bad.expr(ctx).is_err(), "malformed src must fail to compile");
}

#[cfg(test)]
fn no_lookup(_: &gantz_ca::ContentAddr) -> Option<&'static dyn Node> {
    None
}

#[test]
fn multi_form_nodes_share_input_substitution_and_begin() {
    let outputs = node::Conns::try_from([true]).unwrap();
    let src = "(set! state $x) (list 0 state)";
    let expr = Expr::new(src).unwrap();
    let branch = node::Branch::new(src, vec![outputs]).unwrap();
    let inputs = [Some("value".to_owned())];
    for node in [&expr as &dyn Node, &branch] {
        let ctx = node::ExprCtx::new(&no_lookup, &[], &inputs, &outputs, &outputs);
        assert_eq!(
            node.expr(ctx).unwrap().to_string(),
            "(begin (set! state value) (list 0 state))"
        );
    }
}

#[test]
fn test_n_inputs_min_one() {
    let ctx = || node::MetaCtx::new(&no_lookup);
    // No `$vars`. Still exposes a single trigger input.
    assert_eq!(Expr::new("(list 1 2 3)").unwrap().n_inputs(ctx()), 1);
    assert_eq!(Expr::new("42").unwrap().n_inputs(ctx()), 1);
    // A single var.
    assert_eq!(Expr::new("$foo").unwrap().n_inputs(ctx()), 1);
    // Multiple vars are unaffected.
    assert_eq!(Expr::new("(+ $l $r)").unwrap().n_inputs(ctx()), 2);
}

#[test]
fn test_outputs() {
    let e = Expr::new("(+ $a $b)").unwrap();
    assert_eq!(e.outputs(), 1, "default");

    let e = Expr::new("(values $a $b)").unwrap().with_outputs(2);
    assert_eq!(e.outputs(), 2, "with_outputs");

    let mut e = Expr::new("(values $a $b $c)").unwrap();
    e.set_outputs(3);
    assert_eq!(e.outputs(), 3, "set_outputs");
}

// An `Expr` without requires must serialize without the field, since content
// addresses hash the serialized form. The requires round-trip when present.
#[test]
fn test_requires_serde() {
    let e = Expr::new("(+ $a 1)").unwrap();
    let json = serde_json::to_string(&e).unwrap();
    assert!(!json.contains("requires"));
    let de: Expr = serde_json::from_str(&json).unwrap();
    assert_eq!(e, de);

    let e = Expr::new("(unwrap-or $?a 0)")
        .unwrap()
        .with_requires(["gantz/option"]);
    assert_eq!(e.requires(), ["gantz/option"]);
    let json = serde_json::to_string(&e).unwrap();
    let de: Expr = serde_json::from_str(&json).unwrap();
    assert_eq!(e, de);
}

#[test]
#[should_panic]
fn test_outputs_zero_panics() {
    Expr::new("$a").unwrap().with_outputs(0);
}

#[test]
#[should_panic]
fn test_outputs_exceeds_max_panics() {
    Expr::new("$a").unwrap().with_outputs(17);
}

#[test]
fn test_interpolate_tokens() {
    let input0 = || Some("input0".to_string());
    // Each case lists the substrings the result must and must not contain.
    let cases: [(&str, &str, Vec<Option<String>>, &[&str], &[&str]); 4] = [
        (
            "optional unconnected",
            "(if $?a $?a 0)",
            vec![None],
            &["(None)"],
            &[],
        ),
        (
            "optional connected",
            "(if $?a $?a 0)",
            vec![input0()],
            &["(Some input0)"],
            &[],
        ),
        // $a connected, $?b unconnected.
        (
            "mixed required and optional",
            "(+ $a (unwrap-or $?b 0))",
            vec![input0(), None],
            &["input0", "(None)"],
            &[],
        ),
        // No Option wrapping for required vars.
        (
            "required unconnected",
            "(+ $a $b)",
            vec![input0(), None],
            &["input0", "'()"],
            &["(None)", "(Some"],
        ),
    ];
    for (label, src, inputs, must, must_not) in cases {
        let vars = vars_from_src(src);
        let tts = TokenStream::new(src, true, None);
        let result = interpolate_tokens(tts, &vars, &inputs);
        for s in must {
            assert!(result.contains(s), "{label}: expected {s} in: {result}");
        }
        for s in must_not {
            assert!(!result.contains(s), "{label}: unexpected {s} in: {result}");
        }
    }
}

#[test]
fn test_names_state() {
    for src in [
        "state",
        "(+ state 1)",
        "(begin (set! state $x) state)",
        "'state",
    ] {
        assert!(names_state(src), "{src}");
    }
    for src in [
        "(+ $x 1)",
        "(estate $x)",
        "(my-state $x)",
        "(state-of $x)",
        "\"state\"",
    ] {
        assert!(!names_state(src), "{src}");
    }
}
