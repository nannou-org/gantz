//! Shared fixtures for graph tests.

use gantz_core::node::{self, Node, WithPushEval};
use std::fmt::Debug;

pub trait DebugNode: Debug + Node {}

pub type Nested = node::graph::Graph<Box<dyn DebugNode>>;

impl<T: Debug + Node> DebugNode for T {}

pub fn no_lookup(_: &gantz_ca::ContentAddr) -> Option<&'static dyn Node> {
    None
}

pub fn node_push() -> node::Push<node::Expr> {
    node::expr("'()").unwrap().with_push_eval()
}

/// An integer with a `$push` input.
pub fn node_int(i: i32) -> node::Expr {
    node::expr(format!("(begin $push {i})")).unwrap()
}

pub fn node_mul() -> node::Expr {
    node::expr("(* $l $r)").unwrap()
}

pub fn node_add() -> node::Expr {
    node::expr("(+ $l $r)").unwrap()
}

pub fn node_assert_eq() -> node::Expr {
    node::expr("(assert! (equal? $l $r))").unwrap()
}

pub fn node_begin_assert_eq() -> node::Expr {
    node::expr("(begin (assert! (equal? $l $r)))").unwrap()
}

/// Stores the received number in state and returns it.
pub fn node_number() -> node::Expr {
    node::expr(
        "
        (let ((x $x))
          (set! state (if (number? x) x state))
          state)
    ",
    )
    .unwrap()
}
