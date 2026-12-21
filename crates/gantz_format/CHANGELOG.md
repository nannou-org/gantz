# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.8.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.7.0...gantz_format-v0.8.0) - 2026-12-21

### Fixed

- *(gantz_format)* Quote map keys reserved by Steel
- *(gantz_format)* Reject malformed references and overflowing ports
- *(gantz_format)* Preserve commits that share a graph

### Other

- [**breaking**] make Datum the one data form
- [**breaking**] compose node kinds at run time

## [0.7.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.6.0...gantz_format-v0.7.0) - 2026-10-17

### Other

- [**breaking**] remove the serde-tag node codec

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.5.0...gantz_format-v0.6.0) - 2026-10-03

### Added

- [**breaking**] give each integer datum one canonical form

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.4.2...gantz_format-v0.5.0) - 2026-09-28

### Added

- *(gantz_egui)* return the node labels of a parsed .gantz document

### Other

- *(gantz_core)* move the list node into gantz_core
- *(gantz_format)* merge the datum round-trip tests into tables

## [0.4.2](https://github.com/nannou-org/gantz/compare/gantz_format-v0.4.1...gantz_format-v0.4.2) - 2026-09-26

### Added

- *(gantz_format)* read a keyword's list value in sugar
- *(gantz_pattern)* add pplot keyword sugar

### Other

- *(gantz_format)* expose line_col
- *(gantz_format)* simplify and prune comments in format, collab, pattern

## [0.4.1](https://github.com/nannou-org/gantz/compare/gantz_format-v0.4.0...gantz_format-v0.4.1) - 2026-08-26

### Added

- *(gantz_format)* add #:require expr sugar for steel module deps

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.3.0...gantz_format-v0.4.0) - 2026-07-23

### Added

- *(format,plyphon)* unit keyword sugar + datum-aware label stems
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- *(format)* node-set-free raise
- [**breaking**] flip the app stack onto the concrete data registry

### Other

- *(egui,format)* [**breaking**] registry-side helpers operate on data
- *(format)* [**breaking**] graph-addressed refs, heads and generic section forms

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.2.1...gantz_format-v0.3.0) - 2026-07-12

### Added

- *(format)* seeded name resolution for ref lowering
- *(format)* optional ext datum on ref specs
- *(gantz_plyphon)* per-ugen rate (ar/kr) on ~sinosc and ~lag
- *(gantz_format_derive)* derive macro for NodeTag
- declare node wire tags at their definition sites
- *(gantz_format)* deterministic node serde dispatch via NodeTag
- *(gantz_format)* merge-parents clause; ancestry walks follow merge parents
- *(gantz_format)* ergonomic, pluggable per-crate node sugar
- *(node)* add Hz rate mode to tick!
- *(node)* add self-driven tick! node
- *(format)* round-trip number config in the .gantz sugar
- add concise descriptions for all builtin and base nodes
- *(format)* round-trip graph descriptions via a (descriptions ...) form

### Other

- *(core,format)* relocate the Datum value tree to gantz_core
- *(license)* multi-license the repo; require explicit per-crate license
- move NodeTag into dedicated gantz_nodetag crates
- drop typetag from the workspace
- port remaining typetag usages to impl_node_set_serde!
- *(gantz_format)* stream node fields typed after a leading tag
- *(gantz_format)* prove NodeSugar/Sugar are optional for downstream types
- *(node)* rename frame! to update!
- represent graphs with plain petgraph::Graph, not StableGraph
- *(format)* drop reserved NodeDecl.index field
- *(deps)* update steel-core to 0.8.2

## [0.2.1](https://github.com/nannou-org/gantz/compare/gantz_format-v0.2.0...gantz_format-v0.2.1) - 2026-06-21

### Added

- *(format)* add inline-name export for base.gantz
- *(format)* round-trip inlet/outlet socket docs
- *(base)* add pure-primitive node library with per-category demos

### Other

- *(format)* drop private intra-doc link in to_string_named

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_format-v0.0.1...gantz_format-v0.2.0) - 2026-06-15

### Added

- *(format)* add Datum serde codec over reader-valid Steel datums

### Fixed

- *(egui)* breadcrumb labels, rename validation, nested-ref paste
- top-level gantz_format description header

### Other

- remove inline GraphNode; nested graphs are graph refs
- *(format)* cohesion pass - Datum accessor methods + shared helpers
- replace Lowerable trait alias with explicit, minimal bounds
- *(format)* cover Datum codec edge cases
- *(format)* Datum node bridge + pluggable Sugar, drop serde_json
- *(format)* extract gantz_format crate from gantz_egui
