# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.10.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.9.0...gantz_core-v0.10.0) - 2026-12-21

### Added

- *(gantz_core)* let fn bind its connected inputs
- keep node state only for graphs that opt in
- carry node state through copy and paste
- add a keep toggle and a reset for node state
- keep node state across sessions
- give the nodes of open heads entities

### Fixed

- *(core)* compare wide outlet signatures in native Steel words
- *(core)* pack Conns into 32 bytes and hash all 256 ports
- *(gantz_core)* Respect false keep flags and handle scalar replacement
- *(gantz_core)* [**breaking**] Fix four defects in the graph compiler
- *(gantz_core)* Run a node fed from outside a branch on every arm
- *(gantz_core)* Keep the arity of a fn lambda the same in every eval
- *(bevy_gantz)* load a head into a tab with its own state

### Other

- *(core)* share graph fixtures across integration tests
- *(gantz_core)* Index nodes once and collect outgoing refs in one walk
- *(gantz_core)* Share Steel expression lowering and mask checks
- *(gantz_core)* Run only the changed definitions on a recompile
- *(gantz_core)* Store node state back in place, and only after a write
- *(gantz_core)* Emit fewer calls for nested graph calls
- [**breaking**] make Datum the one data form

## [0.9.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.8.0...gantz_core-v0.9.0) - 2026-10-17

### Fixed

- *(gantz_core)* report a graph that fails to reify only once

### Other

- *(gantz_core)* [**breaking**] remove the unused EvalFn and graph::hash
- *(gantz_core)* split compile.rs into order and link modules
- *(gantz_core)* [**breaking**] replace the inlet, outlet and delay bools with a role
- [**breaking**] remove the serde-tag node codec

## [0.8.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.7.0...gantz_core-v0.8.0) - 2026-10-03

### Added

- [**breaking**] give each integer datum one canonical form

### Fixed

- keep unknown node data through automatic edits

## [0.7.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.6.1...gantz_core-v0.7.0) - 2026-09-28

### Added

- *(gantz_core)* add the gantz/list steel module
- *(gantz_core)* [**breaking**] let a steel module carry a rust builtin module

### Fixed

- *(gantz_egui)* gate trace_view behind the tracing feature

### Other

- *(gantz_core)* move the list node into gantz_core
- *(gantz_core)* run list/map, filter, fold and zip on transducers
- *(gantz_core)* remove the unused env_logger dev-dependency
- *(gantz_core)* merge and trim near-identical unit tests
- *(gantz_core)* delete the closure and define-values integration tests
- *(gantz_core)* trim and merge redundant nested.rs tests
- *(gantz_core)* trim redundant graph.rs integration tests
- *(gantz_core)* replace the IR pipeline tests with their unique cases
- build each crate's integration tests as one binary

## [0.6.1](https://github.com/nannou-org/gantz/compare/gantz_core-v0.6.0...gantz_core-v0.6.1) - 2026-09-26

### Other

- apply review fixes to the comment cleanup
- fix residual wording in graph index and heads digest docs
- *(gantz_core)* simplify and prune test comments
- *(gantz_core)* simplify and prune src comments

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.5.0...gantz_core-v0.6.0) - 2026-08-26

### Added

- *(gantz_core)* declare steel module deps on the expr node
- *(gantz_core)* emit requires for node-declared steel modules
- *(gantz_core)* add a lazily-compiled steel module seam to the VM

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.4.1...gantz_core-v0.5.0) - 2026-07-23

### Added

- [**breaking**] builtins are data
- *(core,egui)* the node codec seam
- *(plyphon)* DSP-graph discovery as a pure data walk
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- [**breaking**] flip the app stack onto the concrete data registry
- *(core)* ensure_all + erase_with_addr codec helpers
- canonical dehydration gate + skip-if-default serde sweep
- *(core)* dehydrate/hydrate codec + HydratedGraphs cache
- *(ca)* add erased node representation, move Edge into gantz_ca
- *(ca)* datum, name and section foundations

### Other

- [**breaking**] purge typed-node CaHash
- [**breaking**] concrete Env, N-free plugins, app node trait retired
- *(core)* rename dehydrate/hydrate to erase/reify
- *(core)* [**breaking**] Ref pins content, reachability goes graph-centric

## [0.4.1](https://github.com/nannou-org/gantz/compare/gantz_core-v0.4.0...gantz_core-v0.4.1) - 2026-07-12

### Added

- *(core)* AsRefNode reference probe
- *(egui)* ref ext integration
- *(core)* ext slot on Ref
- *(core)* CaHash for Datum
- *(core)* Datum value semantics and Serialize
- *(core)* add composable builtin specs
- *(compile)* debug-log each compile step with its duration
- *(gantz_core)* %args entrypoint input map with a time key
- *(gantz_egui)* merge candidates, previews and the merge_head op
- *(core)* add state::move_value to rekey a node's state subtree
- *(expr)* always expose at least one (trigger) input

### Fixed

- *(docs)* Various grammatical cleanup in comments
- *(gantz_core)* don't panic ordering a pull over a subset of inputs
- *(state,log)* register VM helpers once to stop per-recompile leak

### Other

- *(core,format)* relocate the Datum value tree to gantz_core
- *(gantz_core)* fix broken intra-doc links failing the doc gate
- *(gantz_plyphon)* reuse gantz_core pull-eval order for synthdef ordering
- *(license)* multi-license the repo; require explicit per-crate license
- move NodeTag into dedicated gantz_nodetag crates
- drop typetag from the workspace
- port remaining typetag usages to impl_node_set_serde!
- *(node)* rename frame! to update!
- represent graphs with plain petgraph::Graph, not StableGraph
- *(expr)* assert parse/lex errors propagate as Err
- *(deps)* update steel-core to 0.8.2

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.3.0...gantz_core-v0.4.0) - 2026-06-21

### Added

- *(gui)* inlet/outlet hover docs

### Other

- *(gui)* store inlet/outlet docs on the nodes

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_core-v0.2.0...gantz_core-v0.3.0) - 2026-06-15

### Added

- *(gui)* thread module artifact and diagnostics to frontends
- *(core)* structured node diagnostics from compile and runtime errors
- *(core)* run module as one steel program; map steel errors to nodes
- *(core)* source map over emitted steel module text
- *(compile)* introduce a compile config
- *(vm)* render the full error cause chain on compile failure
- *(compile)* [**breaking**] cut over to the IR pipeline; delete the flow codegen
- *(compile)* delay-cell feedback (pd-style cross-evaluation cycles)
- *(compile)* call-based nested graphs in the IR pipeline (Phase 2)
- *(compile)* lower single-level graphs through the IR (module_v2)
- *(compile)* add the join-point IR and its Steel emitter
- branch-aware push-through-outlet propagation
- implement Node::branches for GraphNode (nested-graph branching)
- consolidate frame! nodes into a single multi-source entrypoint ([#201](https://github.com/nannou-org/gantz/pull/201))
- implement nested entrypoint outlet propagation ([#208](https://github.com/nannou-org/gantz/pull/208))
- add $?var syntax for optional inputs in Expr and Branch nodes
- emit list bindings for unconditional multi-edge inputs
- add Branch node for conditional output activation
- add configurable output count to expr node
- support nested entrypoints in compilation pipeline
- set-based entrypoints with content-addressed IDs
- add core entrypoint types and CaHash collection impls
- add typed visitor support for downcasting during node traversal
- add demo graph associations, reset, and UI polish

### Fixed

- *(tests)* adapt the config test to the Compiled module api
- *(compile)* validate IR in every build; prune dead RoseTree helpers
- propagate active-input-set into nested graph compilation
- hoist root-level outlet vars so subgraphs open as roots
- order multi-root flow graphs so a branch-join's predecessors precede it
- recurse into nested graphs when discovering default entrypoints
- handle branch nodes with dead branches in codegen
- preserve distinct branch edges when outputs share a target
- skip destructuring for nodes with no connected outputs
- use `list` over `values` for multi-output nested graphs
- Address unused code warnings in rosetree
- Amend entrypoint docs to remove same-level source assumption
- Use correct Display fmt for thiserror errors

### Other

- *(core)* drop dead graph_partial_eq, refresh nested-test wording
- remove inline GraphNode; nested graphs are graph refs
- apply cargo fmt
- *(gui)* merge CompiledModule into Module; render errors separately
- *(core)* consolidate emitted-name format/parse in compile::names
- *(compile)* note IR validation runs in every build
- *(compile)* [**breaking**] analyse outlet activation over the IR; delete flow.rs
- drop the Node::graph marker; graph nodes compile uniformly
- *(compile)* rename V2 to ModuleBuilder
- pin Steel target semantics the IR emitter relies on
- fold reduced-inner-conf collection into one top-down builder
- drop intra-doc link from public nested_expr to private graph_branches
- apply cargo fmt to nested-branching changes
- port additional nested-branching edge cases
- replace outlet-activation bool with an OutletActivity enum
- build flow graphs after child recursion in build_flow_tree
- add branch codegen edge-case tests
- unify input bindings with before-target approach
- replace DFS reconvergence with post-dominator tree
- handle branch-join reconvergence via phi variables in codegen
- align eval/entry terminology in event and codegen pipeline
- rename eval-fn to entry-fn with shortened hash
- guard empty EvalSource path, add nested outlet propagation test
- clean up entrypoint API and consolidate eval command pipeline
- add multi-source entrypoint and naming consistency tests
