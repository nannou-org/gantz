# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.6.0...bevy_gantz_plyphon-v0.7.0) - 2026-12-21

### Added

- [**breaking**] define the DSP nodes as data
- meter each output channel in the status line
- open panes and settings from the status line
- show save time, links, audio and vm history in the status line
- [**breaking**] move base graphs into dot namespaces
- [**breaking**] rename old base graph names on load and import

### Fixed

- *(bevy_gantz_plyphon)* reclaim unused child templates after edits and closures
- *(bevy_gantz_plyphon)* retry rejected control values within budget
- *(bevy_gantz_plyphon)* reuse one engine block for audio output
- *(bevy_gantz_plyphon)* hold private buses until the last synth retires
- *(bevy_gantz_plyphon)* run silently when AudioWorklet is unavailable
- *(bevy_gantz_plyphon)* start fade deadlines after sending gain commands

### Other

- *(bevy_gantz_plyphon)* cover private bus ownership through failed swaps and fades
- *(bevy_gantz_plyphon)* split synth updates into focused passes
- *(bevy_gantz_plyphon)* unify part rollback and retirement
- *(bevy_gantz_plyphon)* separate audio, UI and allocation from the synth driver
- [**breaking**] compose node kinds at run time
- [**breaking**] move the format, export and base modules to gantz_edit

## [0.6.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.5.0...bevy_gantz_plyphon-v0.6.0) - 2026-10-17

### Other

- *(gantz_core)* [**breaking**] replace the inlet, outlet and delay bools with a role

## [0.5.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.4.0...bevy_gantz_plyphon-v0.5.0) - 2026-10-03

### Added

- [**breaking**] give each integer datum one canonical form

### Fixed

- keep unknown node data through automatic edits

## [0.4.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.3.0...bevy_gantz_plyphon-v0.4.0) - 2026-09-28

### Fixed

- *(bevy_gantz_plyphon)* spawn synths with their bound params' values
- *(gantz_egui)* gate trace_view behind the tracing feature

### Other

- [**breaking**] move the pure base source items into gantz_egui
- *(bevy_gantz_plyphon)* trim spawn, buffer and fade tests
- move small integration test files into unit test modules

## [0.3.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.2.1...bevy_gantz_plyphon-v0.3.0) - 2026-09-26

### Added

- *(bevy_gantz_plyphon)* write the table of a ~buffer into its buffers
- *(gantz_plyphon)* fill a ~buffer from a list on its control input
- *(bevy_gantz_plyphon)* load a WAV file into a ~sample
- *(gantz_plyphon)* add buffer delay and delay tap rows
- *(gantz_plyphon)* add buffer writer rows
- *(gantz_plyphon)* [**breaking**] replace the bespoke ~playbuf with a table row fed by ~sample
- *(bevy_gantz_plyphon)* allocate refcounted scratch buffers per head and node path
- *(bevy_gantz_plyphon)* mute a head's out writes from its tab

### Fixed

- *(bevy_gantz_plyphon)* respawn a part when its buffer bindings change
- *(bevy_gantz_plyphon)* allocate every buffer table index from one allocator
- *(bevy_gantz_plyphon)* anchor web audio clock to the eval epoch

### Other

- simplify the buffer unit doc comments
- *(gantz_plyphon)* [**breaking**] bind buffers by source and scale playback rate in the def
- trim the per-tab mute comments
- apply review fixes to the comment cleanup
- *(bevy_gantz_egui)* simplify comments in bevy egui and plyphon crates

## [0.2.1](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.2.0...bevy_gantz_plyphon-v0.2.1) - 2026-08-26

### Fixed

- *(bevy_gantz_plyphon)* bound timestamped param sends per frame

## [0.2.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.1.1...bevy_gantz_plyphon-v0.2.0) - 2026-07-23

### Added

- *(app,plyphon)* [**breaking**] register unit nodes, migrate ~sinosc/~lag to the table
- *(plyphon)* [**breaking**] keyed multi-param state + ParamBinding keys
- [**breaking**] the working graph is data
- [**breaking**] builtins are data
- *(plyphon)* DSP-graph discovery as a pure data walk
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- [**breaking**] flip the app stack onto the concrete data registry
- *(bevy_gantz_plyphon)* resident buffer table + refcount for ~playbuf
- *(gantz_plyphon)* thread BufferBinding through the compile pipeline
- *(plyphon)* style dsp signal edges in the graph view
- *(bevy_gantz_plyphon)* persist derived port shapes on DspHead
- *(bevy_gantz_egui)* EdgeStyles provider resource
- *(bevy_gantz_plyphon)* surface per-head derive status via DspHead and a DSP pane
- *(gantz_plyphon)* record per-port width/rate shapes during derivation

### Other

- *(bevy_gantz_plyphon)* audible unit-chain e2e with keyed control
- [**breaking**] purge typed-node CaHash
- [**breaking**] concrete Env, N-free plugins, app node trait retired
- *(gantz,bevy_gantz_plyphon)* end-to-end ~playbuf playback + reachability
- *(plyphon,gantz)* graph-addr resolution and app-crate port
- Merge pull request #332 from mitchmindtree/feat/hybrid-dsp-inputs

## [0.1.1](https://github.com/nannou-org/gantz/compare/bevy_gantz_plyphon-v0.1.0...bevy_gantz_plyphon-v0.1.1) - 2026-07-12

### Added

- *(plyphon,bevy)* retry transient spawn failures next frame
- *(plyphon,bevy)* instancing is the default lowering for DSP refs
- *(bevy)* drive synths from the template pipeline
- *(plyphon)* flatten markers for instanced refs and root boundaries
- *(plyphon)* compile prep for instanced derivation
- *(dsp)* driver refcounted shared defs (install once, spawn many)
- *(dsp)* param-based bus/scope/fade wiring
- *(plyphon)* egui cargo feature gating the GUI impls
- *(core)* AsRefNode reference probe
- *(plyphon)* the plyphon base source
- *(bevy,plyphon)* DSP inline flag on refs
- *(compile)* debug-log each compile step with its duration
- *(dsp)* flatten nested graphs before synthdef derivation
- *(web)* AudioWorklet audio for the gantz website
- *(gantz_plyphon)* ~bus synthdef boundaries with per-region synths
- *(bevy_gantz_plyphon)* crossfade synth replacement instead of a hard cut
- *(gantz_plyphon)* multichannel signals as channel-group edges
- *(gantz_plyphon)* ~scopeout branches gating + configurable channels
- *(gantz_plyphon)* full-resolution ~tap capture via plyphon ScopeOut
- *(gantz_plyphon)* DSP->control monitor return-path infra
- Settings -> Audio tab (status + scheduling lead + mute)
- *(bevy_gantz_plyphon)* hook to register custom plyphon units
- *(bevy_gantz_plyphon)* schedule control updates ahead of the audio clock
- *(gantz_plyphon)* DSP param values as node state + combined inspector row
- *(gantz_plyphon)* clickless param updates via plyphon Params + set_control
- *(bevy_gantz_plyphon)* cpal audio runtime driving derived synths

### Fixed

- *(plyphon)* construct the DSP engine in Plugin::finish
- *(docs)* Various grammatical cleanup in comments
- *(bevy_gantz_plyphon)* free-run the engine clock on the web audio thread
- *(bevy_gantz_plyphon)* drive the audio clock with web_time::Instant

### Other

- *(bevy,gantz)* instancing runtime coverage
- *(bevy)* parts data model + BusKey-keyed bus allocation
- *(bevy)* move DSP settings onto the domain seam
- *(dsp)* rename the Audio* abstraction to Dsp*
- *(web)* drop the legacy web build, promote AudioWorklet to canonical
- *(gantz_plyphon)* name dsp nodes after their ugens
- *(bevy_gantz_plyphon)* headless custom-unit example
