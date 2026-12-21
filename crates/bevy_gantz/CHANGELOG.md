# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.8.0...bevy_gantz-v0.9.0) - 2026-12-21

### Added

- add a keep toggle and a reset for node state
- keep node state across sessions
- keep a graph running from the command line with run --live
- give the nodes of open heads entities

### Fixed

- *(bevy_gantz)* Debounce short taps and flush pending input on focus loss
- *(bevy_gantz)* load a head into a tab with its own state

### Other

- *(gantz_ca)* [**breaking**] tidy the registry API

## [0.8.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.7.0...bevy_gantz-v0.8.0) - 2026-10-17

### Other

- [**breaking**] move sections, ref resync and NamedRef into gantz_edit
- remove dead GUI state and session storage, fix stale docs
- *(bevy_gantz)* share one retarget between replace and move

## [0.7.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.6.0...bevy_gantz-v0.7.0) - 2026-10-03

### Added

- *(bevy_gantz)* stamp the store format

### Fixed

- migrate VM state only between nodes of the same type

### Other

- [**breaking**] move the store layer into a bevy-free gantz_store crate

## [0.6.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.5.2...bevy_gantz-v0.6.0) - 2026-09-28

### Added

- *(bevy_gantz_egui)* add the load! node

### Other

- *(bevy_gantz)* move heads through one MoveHeadEvent
- *(bevy_gantz)* trim the duplicate storage, task and vm tests

## [0.5.2](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.5.1...bevy_gantz-v0.5.2) - 2026-09-26

### Other

- apply review fixes to the comment cleanup
- *(bevy_gantz)* simplify comments in bevy_gantz, collab and the app

## [0.5.1](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.5.0...bevy_gantz-v0.5.1) - 2026-08-26

### Added

- *(bevy_gantz)* add the SteelModules domain-contribution resource
- *(bevy_gantz)* add task module for async graph values

### Fixed

- *(bevy_gantz_egui)* pending await tasks survive node reindexing

## [0.5.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.4.0...bevy_gantz-v0.5.0) - 2026-07-23

### Added

- *(egui)* [**breaking**] graph_scene retains node instances via the cache
- [**breaking**] the working graph is data
- [**breaking**] builtins are data
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- [**breaking**] flip the app stack onto the concrete data registry

### Other

- [**breaking**] concrete Env, N-free plugins, app node trait retired
- *(bevy)* graph-addr resolution and generalized incremental persistence

## [0.4.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.3.1...bevy_gantz-v0.4.0) - 2026-07-12

### Added

- Settings -> Audio tab (status + scheduling lead + mute)
- *(bevy_gantz)* stamp entrypoint firing time into %args
- *(storage)* add BatchWriter, a buffering Save impl
- *(persist)* log persist duration and on-disk counts
- *(bevy_gantz)* drive recompiles from committed CA; commit at edit sites ([#159](https://github.com/nannou-org/gantz/pull/159))
- *(bevy_gantz)* persist and apply graph descriptions
- *(head)* preserve VM state across same-graph navigation

### Fixed

- *(bevy_gantz)* ChangedEvent carries old/new commit addrs
- *(bevy_gantz)* preserve node state across undo/redo and navigation
- *(gantz)* order-insensitive log layer, document assembly
- *(bevy,egui)* order-insensitive EntrypointFns seeding
- *(docs)* Various grammatical cleanup in comments

### Other

- *(bevy)* move DSP settings onto the domain seam
- *(dsp)* rename the Audio* abstraction to Dsp*
- *(license)* multi-license the repo; require explicit per-crate license
- *(node)* rename frame! to update!
- *(persist)* stagger egui memory onto a separate debounce
- *(persist)* persist registry incrementally
- house NodeUi response types in response.rs; rename ValidateCommitted

## [0.3.1](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.3.0...bevy_gantz-v0.3.1) - 2026-06-21

### Other

- *(deps)* bump bevy 0.18->0.19 and adopt the published egui 0.34 stack

## [0.3.0](https://github.com/nannou-org/gantz/compare/bevy_gantz-v0.2.0...bevy_gantz-v0.3.0) - 2026-06-15

### Added

- *(gui)* thread module artifact and diagnostics to frontends
- *(core)* run module as one steel program; map steel errors to nodes
- *(gui)* surface the compile config in the Graph Config pane
- *(compile)* introduce a compile config
- *(vm)* render the full error cause chain on compile failure
- consolidate frame! nodes into a single multi-source entrypoint ([#201](https://github.com/nannou-org/gantz/pull/201))
- set-based entrypoints with content-addressed IDs

### Fixed

- hoist root-level outlet vars so subgraphs open as roots
- branch named nodes with independent commits
- create new commit on graph rename/branch

### Other

- *(bevy)* input-addressed VM sync replaces scattered recompile paths
- apply cargo fmt
- *(gui)* merge CompiledModule into Module; render errors separately
- align eval/entry terminology in event and codegen pipeline
- rename eval-fn to entry-fn with shortened hash
- clean up entrypoint API and consolidate eval command pipeline
