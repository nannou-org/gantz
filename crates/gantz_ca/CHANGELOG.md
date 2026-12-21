# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.0](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.6.0...gantz_ca-v0.7.0) - 2026-12-21

### Added

- *(gantz_ca)* rename a head with its name-keyed metadata

### Fixed

- *(gantz_ca_derive)* infer bounds from hashed field types and reject invalid attributes

### Other

- [**breaking**] make Datum the one data form
- *(gantz_ca)* [**breaking**] tidy the registry API

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.5.0...gantz_ca-v0.6.0) - 2026-10-17

### Other

- [**breaking**] remove the serde-tag node codec

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.4.2...gantz_ca-v0.5.0) - 2026-10-03

### Added

- *(gantz_ca)* replace a name's prefix
- *(gantz_ca)* find the content a receiver lacks
- *(gantz_ca)* find stored node data a round trip loses
- *(gantz_ca)* re-address a registry in canonical form
- [**breaking**] give each integer datum one canonical form

### Fixed

- migrate VM state only between nodes of the same type

## [0.4.2](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.4.1...gantz_ca-v0.4.2) - 2026-09-28

### Fixed

- *(gantz_egui)* gate trace_view behind the tracing feature

### Other

- *(gantz_ca)* remove registry, reach and node_data tests others cover
- *(gantz_ca)* merge the three-way merge cases into one table
- *(gantz_ca)* remove convergence sims that only test the harness
- *(gantz_ca)* merge the sync, history and diff unit tests into tables
- move small integration test files into unit test modules

## [0.4.1](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.4.0...gantz_ca-v0.4.1) - 2026-09-26

### Other

- apply review fixes to the comment cleanup
- *(gantz_ca)* simplify and prune comments in ca, nodetag and std

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.3.0...gantz_ca-v0.4.0) - 2026-07-23

### Added

- *(gantz_egui,gantz_ca)* session revert ops
- *(bevy_gantz_collab)* session plugin bridging the collab runtime
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- *(ca)* concrete data-graph registry surface
- *(ca)* add erased node representation, move Edge into gantz_ca
- *(ca)* [**breaking**] rewrite Registry around content columns + sections
- *(ca)* datum, name and section foundations

### Other

- *(collab)* [**breaking**] serve store is the registry with blob-at-rest graphs
- *(format)* [**breaking**] graph-addressed refs, heads and generic section forms
- *(core)* [**breaking**] Ref pins content, reachability goes graph-centric

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.2.1...gantz_ca-v0.3.0) - 2026-07-12

### Added

- *(gantz_ca)* recursive virtual-base merging for criss-cross histories
- *(gantz_ca)* sync convergence primitives
- *(gantz_ca)* last-edit-wins merge resolution
- *(gantz_ca)* selectable merge conflict resolutions
- *(gantz_ca)* three-way graph merge
- *(gantz_ca)* node matching and structural graph diff
- *(gantz_ca)* commit history utilities
- *(gantz_ca)* add merge_parents to Commit for merge commits
- *(gantz_ca)* impl CaHash for [T; N]; relax content_addr to ?Sized
- *(ca)* add name-keyed graph descriptions to Registry

### Fixed

- *(ca)* content-address graphs by canonical node rank
- *(named-ref)* include `sync` in the content address so toggles persist

### Other

- *(gantz_ca)* one base_graph helper owns the merge-base ladder
- *(license)* multi-license the repo; require explicit per-crate license

## [0.2.1](https://github.com/nannou-org/gantz/compare/gantz_ca-v0.2.0...gantz_ca-v0.2.1) - 2026-06-15

### Added

- *(format)* add human/LLM-readable .gantz text format
- add core entrypoint types and CaHash collection impls
- deterministic HashMap serialization via sorted keys

### Fixed

- *(ca)* clear an absent parent in Registry::add_commit
