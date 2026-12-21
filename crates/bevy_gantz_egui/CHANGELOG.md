# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.10.0...bevy_gantz_egui-v0.11.0) - 2026-12-21

### Added

- keep node state only for graphs that opt in
- carry node state through copy and paste
- add a keep toggle and a reset for node state
- keep node state across sessions
- [**breaking**] define the DSP nodes as data
- keep a graph running from the command line with run --live
- give the nodes of open heads entities
- *(gantz_egui)* describe a node on a hover of its frame
- draw bang, number, expr and inspect nodes flat
- *(bevy_gantz_egui)* follow the system's light or dark preference
- *(gantz_egui)* refine the window's decorations
- *(gantz_egui)* draw the window's own decorations
- show save time, links, audio and vm history in the status line
- *(gantz_egui)* save, reset and export palettes
- *(gantz_egui)* add palette presets and base16 import
- [**breaking**] move base graphs into dot namespaces
- [**breaking**] rename old base graph names on load and import

### Fixed

- *(gantz_egui)* Focus the graph when clicking its empty hint
- *(gantz_egui)* Route navigation and keyboard edits to the intended graph
- *(gantz_egui)* Return focus changes from popped-out graph panes
- *(bevy_gantz_egui)* Cache new graphs before opening them
- *(bevy_gantz_egui)* Resolve base graph names in an imported file
- *(bevy_gantz_egui)* Drop missed ticks while an eval is slower than a tick
- *(bevy_gantz)* load a head into a tab with its own state
- *(gantz)* reify the store after the base loads and the prune
- *(bevy_gantz_egui)* drop nested names that the base does not define
- *(bevy_gantz_egui)* commit layouts only after a layout edit

### Other

- *(bevy_gantz_egui)* Share rendering for main and pop-out windows
- [**breaking**] compose node kinds at run time
- [**breaking**] move the format, export and base modules to gantz_edit
- *(gantz_edit)* [**breaking**] make the node codec generic over the node type
- *(bevy_gantz_egui)* index driven nodes per graph
- *(gantz_ca)* [**breaking**] tidy the registry API
- *(bevy_gantz_egui)* share the file dialog tasks

## [0.10.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.9.0...bevy_gantz_egui-v0.10.0) - 2026-10-17

### Added

- *(bevy_gantz_collab)* [**breaking**] link the app to a vault

### Fixed

- *(gantz_core)* report a graph that fails to reify only once

### Other

- [**breaking**] move sections, ref resync and NamedRef into gantz_edit
- [**breaking**] add the gantz_edit crate with the view model
- *(gantz_egui)* [**breaking**] keep the graph tabs in GantzState
- remove dead GUI state and session storage, fix stale docs
- share one fixpoint loop for base sources
- *(bevy_gantz_egui)* build the widget once for docked and pop-out panes
- *(bevy_gantz_egui)* share the head edit and resync passes
- *(bevy_gantz_egui)* split lib.rs into modules
- [**breaking**] report every widget action as a response payload

## [0.9.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.8.0...bevy_gantz_egui-v0.9.0) - 2026-10-03

### Added

- discard unrecognised node settings
- *(gantz_egui)* add a replace action to the node context menu
- show VM perf samples for the focused head only

### Fixed

- *(gantz)* move stores to canonical integer addresses
- *(bevy_gantz_egui)* resync references after undo, redo and fast-forward

### Other

- [**breaking**] move the store layer into a bevy-free gantz_store crate

## [0.8.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.7.0...bevy_gantz_egui-v0.8.0) - 2026-09-28

### Added

- *(bevy_gantz_egui)* add the load! node
- *(gantz_io)* add the main! node
- *(gantz_core)* [**breaking**] let a steel module carry a rust builtin module

### Fixed

- *(gantz_egui)* gate trace_view behind the tracing feature

### Other

- *(bevy_gantz)* move heads through one MoveHeadEvent
- *(bevy_gantz_egui)* share one typed node finder
- *(bevy_gantz_egui)* expose the entrypoint providers as one fn
- [**breaking**] move the pure base source items into gantz_egui
- *(bevy_gantz_egui)* fold the await driver test into the replace test
- move small integration test files into unit test modules

## [0.7.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.6.0...bevy_gantz_egui-v0.7.0) - 2026-09-26

### Added

- *(gantz_egui)* add section::seed_view and sync::named_refs
- *(bevy_gantz_egui)* provide the audible heads to the tab bar
- *(bevy_gantz_egui)* handle style export/import

### Other

- write socket, node and unit descriptions without semicolons
- trim the per-tab mute comments
- apply review fixes to the comment cleanup
- *(bevy_gantz_egui)* simplify comments in bevy egui and plyphon crates

## [0.6.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.5.0...bevy_gantz_egui-v0.6.0) - 2026-08-26

### Added

- *(bevy_gantz)* add the SteelModules domain-contribution resource
- *(bevy_gantz_egui)* eagerly refresh gui marker state
- *(bevy_gantz_egui)* add await and sleep nodes with task driver
- *(bevy_gantz_egui)* handle NestNodes payloads

### Fixed

- *(bevy_gantz_egui)* pending await tasks survive node reindexing
- *(bevy_gantz_egui)* register the NestNodes response dispatcher

## [0.5.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.4.0...bevy_gantz_egui-v0.5.0) - 2026-07-23

### Added

- *(gantz_egui,bevy_gantz_egui)* join popup polish
- *(gantz_egui)* action module - wire-encodable node interactions
- *(bevy_gantz_egui,bevy_gantz_collab)* session undo/redo mints revert commits
- *(collab)* joining opens the session tab immediately with progress
- *(collab)* sync node layouts between session peers
- *(gantz_egui)* collab UI - session row, Settings subtab, payloads
- *(bevy_gantz_collab)* session plugin bridging the collab runtime
- *(egui,bevy)* [**breaking**] remove_nodes migrates the instance cache
- *(egui,bevy)* plumb NodeInstances through HeadDataMut
- [**breaking**] the working graph is data
- [**breaking**] builtins are data
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- [**breaking**] flip the app stack onto the concrete data registry
- canonical dehydration gate + skip-if-default serde sweep
- *(bevy_gantz_egui)* EdgeStyles provider resource
- *(bevy_gantz_egui)* plumb the ExtPanes provider resource to both render paths

### Fixed

- *(bevy_gantz_egui,bevy_gantz_collab)* announce sessions after view persistence
- *(gantz_egui,bevy_gantz_egui,bevy_gantz_collab)* seed merge-commit views at mint
- *(egui,app)* [**breaking**] session-restored heads missed the instance cache component

### Other

- *(bevy_gantz_egui)* shared finish for locally-minted merge commits
- remove dead code left by superseded iterations
- [**breaking**] purge typed-node CaHash
- [**breaking**] concrete Env, N-free plugins, app node trait retired
- *(egui,format)* [**breaking**] registry-side helpers operate on data
- *(bevy)* graph-addr resolution and generalized incremental persistence

## [0.4.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.3.1...bevy_gantz_egui-v0.4.0) - 2026-07-12

### Added

- *(egui,gantz)* base source selector in the graph config pane
- *(egui)* cross-source base refs
- *(gantz,egui)* per-source update-base write-back
- *(egui)* multi-source base loading
- *(bevy,plyphon)* DSP inline flag on refs
- *(egui)* ref ext integration
- *(std,egui,bevy)* export per-domain builtins() lists
- persist pop-out window size across sessions
- *(gantz)* pop panes out into native OS windows (#271, part 1)
- Settings -> Audio tab (status + scheduling lead + mute)
- *(bevy_gantz)* stamp entrypoint firing time into %args
- *(gantz_format_derive)* derive macro for NodeTag
- declare node wire tags at their definition sites
- *(gantz_egui)* conflict resolution strategy selector on the merge row
- *(gantz_format)* merge-parents clause; ancestry walks follow merge parents
- *(bevy_gantz_egui)* merge observer and demo arm
- *(bevy_gantz_egui)* own its node sugar via BevySugar
- *(gantz_egui)* add Select all, Cut and Duplicate command shortcuts
- *(node)* add Hz rate mode to tick!
- *(node)* add self-driven tick! node
- *(egui)* persist graph camera as centre + zoom, not a rect
- *(bevy_gantz)* drive recompiles from committed CA; commit at edit sites ([#159](https://github.com/nannou-org/gantz/pull/159))
- *(bevy_gantz)* persist and apply graph descriptions
- *(palette)* place new nodes under the pointer and select them
- *(layout-undo)* record settled layout changes in undo history

### Fixed

- *(gantz_egui,bevy_gantz_egui)* carry live layout forward on viewless navigation
- *(bevy,egui)* order-insensitive EntrypointFns seeding
- *(bevy_gantz_egui)* pop-out windows inherit primary present mode
- *(bevy_gantz_egui)* spawn pop-out contexts in PreUpdate to load fonts
- *(docs)* Various grammatical cleanup in comments
- *(demo)* key demo associations by graph name instead of commit

### Other

- *(bevy)* move DSP settings onto the domain seam
- fix private intra-doc links so `cargo doc` passes
- native pop-out windows as unbounded single-pass egui contexts
- *(dsp)* rename the Audio* abstraction to Dsp*
- *(license)* multi-license the repo; require explicit per-crate license
- move NodeTag into dedicated gantz_nodetag crates
- drop typetag from the workspace
- *(node)* rename frame! to update!
- *(persist)* serialize egui memory with bincode, not RON
- *(persist)* persist views incrementally, one key per commit
- house NodeUi response types in response.rs; rename ValidateCommitted
- *(gantz_egui)* NodeUi methods return changed-aware responses

## [0.3.1](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.3.0...bevy_gantz_egui-v0.3.1) - 2026-06-21

### Added

- *(named-ref)* extend the reference-cycle guard to paste
- *(named-ref)* guard against reference cycles when adding a NamedRef
- *(egui)* sidebar hamburger + tabbed pane layout
- *(format)* add inline-name export for base.gantz
- *(gui)* inlet/outlet hover docs

### Fixed

- *(egui)* don't restore stale persisted egui zoom_factor
- *(base)* stamp base graphs with a fixed timestamp so reset keeps refs valid

### Other

- *(deps)* bump bevy 0.18->0.19 and adopt the published egui 0.34 stack
- *(gui)* store inlet/outlet docs on the nodes
- *(gui)* address socket-doc review feedback

## [0.3.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_egui-v0.2.0...bevy_gantz_egui-v0.3.0) - 2026-06-15

### Added

- *(egui)* repoint parent refs when a nested graph is renamed to root
- *(egui)* resync propagation + fork cascade for nested graphs
- *(egui)* in-place descent + name breadcrumb for nested graphs
- *(egui)* create nested graphs as synced NamedRefs
- *(format)* add human/LLM-readable .gantz text format
- *(gui)* thread module artifact and diagnostics to frontends
- *(gui)* surface the compile config in the Graph Config pane
- consolidate frame! nodes into a single multi-source entrypoint ([#201](https://github.com/nannou-org/gantz/pull/201))
- move FrameBang from gantz_egui to bevy_gantz_egui, drive eval from Bevy system
- add demo graph associations, reset, and UI polish
- paste nodes at mouse position from context menu
- add right-click context menus to graph scene nodes and background
- add right-click context menus to graph scene
- deterministic HashMap serialization via sorted keys

### Fixed

- *(egui)* capture response payload type identity at emission
- branch named nodes with independent commits

### Other

- *(egui)* collapse per-head views to a single egui_graph::View
- remove inline GraphNode; nested graphs are graph refs
- replace Lowerable trait alias with explicit, minimal bounds
- *(egui)* remove RON from export/import; clipboard uses .gantz text
- *(bevy)* input-addressed VM sync replaces scattered recompile paths
- *(egui)* rename response::Payload to DynResponse; fix doc link
- *(egui)* replace Cmd queue with dynamic response channel
- *(egui)* extract shared frontend ops into gantz_egui::ops
- *(gui)* merge CompiledModule into Module; render errors separately
- align eval/entry terminology in event and codegen pipeline
- clean up entrypoint API and consolidate eval command pipeline
