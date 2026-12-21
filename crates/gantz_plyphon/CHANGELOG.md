# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.0](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.6.0...gantz_plyphon-v0.7.0) - 2026-12-21

### Added

- *(gantz_plyphon)* report acceptance of the final scheduled control
- *(gantz_plyphon)* name the schedule in the param socket docs
- *(gantz_plyphon)* head the b row of ~mul as factor
- *(gantz_plyphon)* add mtof, a note to frequency graph
- [**breaking**] define the DSP nodes as data
- *(gantz_plyphon)* give ~scopeplot the plot node's settings
- *(gantz_plyphon)* add a ~scopeplot node
- give numbers a start value and a steady width
- *(gantz_plyphon)* load a sample from the ~sample context menu
- open panes and settings from the status line
- rework the demos for the new nodes and edges
- [**breaking**] move base graphs into dot namespaces

### Fixed

- *(gantz_plyphon)* reject negative lags before narrowing edits to f32
- *(bevy_gantz_plyphon)* reclaim unused child templates after edits and closures
- *(gantz_plyphon)* reject invalid UnitNode smoothing lags
- *(gantz_plyphon)* display the fastest rate on summed reference outlets
- *(gantz_plyphon)* reject invalid sample rates in audio blobs
- *(gantz_plyphon)* validate audio sample counts and frame alignment
- *(gantz_plyphon)* Use radian constants for inspector limits
- *(gantz_plyphon)* Resolve the canonical unit row at construction
- *(gantz_plyphon)* style a passthrough reference output as dsp
- *(gantz_plyphon)* widen the sampler speed and pluck period
- *(gantz_egui)* keep cards, logs and window drags in bounds

### Other

- *(gantz_plyphon)* move synth bindings together across derivation stages
- *(gantz_plyphon)* Distinguish pure bus loops from instance feedback
- *(gantz_plyphon)* Walk shared bus mixes once for write order
- *(gantz_plyphon)* Share DSP region analysis and emission
- *(gantz_plyphon)* Pin region order and bus identities across template boundaries
- *(gantz_plyphon)* Drop unused egui dependencies
- *(gantz_plyphon)* Keep the descriptor on each UnitNode
- *(gantz_plyphon)* say plainly what the inline toggle does
- *(nix)* bump nixpkgs

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.5.0...gantz_plyphon-v0.6.0) - 2026-10-17

### Other

- *(gantz_core)* [**breaking**] replace the inlet, outlet and delay bools with a role
- [**breaking**] remove the serde-tag node codec
- [**breaking**] move sections, ref resync and NamedRef into gantz_edit

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.4.1...gantz_plyphon-v0.5.0) - 2026-10-03

### Added

- [**breaking**] give each integer datum one canonical form
- *(gantz_egui)* use label toggles in the plot display row

## [0.4.1](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.4.0...gantz_plyphon-v0.4.1) - 2026-09-28

### Fixed

- *(gantz_egui)* gate trace_view behind the tracing feature

### Other

- Improve layout of several of the demo graphs
- *(gantz_plyphon)* merge push_ring and control input tests into tables
- *(gantz_plyphon)* trim region, buffer and flatten tests
- *(gantz_plyphon)* trim derive_synthdef tests that others cover
- build each crate's integration tests as one binary

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.3.0...gantz_plyphon-v0.4.0) - 2026-09-26

### Added

- *(gantz_plyphon)* add a kick drum demo
- *(gantz_plyphon)* edit a ~envgen envelope in the node body
- *(gantz_plyphon)* add the ~envgen node
- *(gantz_plyphon)* add an envelope type with shapes and presets
- *(gantz_plyphon)* add a wavetable demo
- *(gantz_plyphon)* fill a ~buffer from a list on its control input
- *(gantz_plyphon)* add a sample player demo
- *(gantz_plyphon)* add a load button to the ~sample inspector
- *(gantz_plyphon)* decode WAV files into audio assets
- *(gantz_plyphon)* add a looper demo
- *(gantz_plyphon)* add granular rows
- *(gantz_plyphon)* add buffer delay and delay tap rows
- *(gantz_plyphon)* add wavetable and table lookup rows
- *(gantz_plyphon)* add buffer writer rows
- *(gantz_plyphon)* [**breaking**] replace the bespoke ~playbuf with a table row fed by ~sample
- *(gantz_plyphon)* list buffer bindings in the part description
- *(gantz_plyphon)* add the ~sample and ~buffer source nodes
- *(gantz_plyphon)* add buffer sockets and emit modes to the unit table
- *(gantz_plyphon)* keep buffer sources local to each part
- Improve layout of recently introduced demo graphs
- *(gantz_plyphon)* add freeverb, pluck and sample-hold demos
- *(gantz_plyphon)* add engine info rows
- *(gantz_plyphon)* add amplitude compensation rows
- *(gantz_plyphon)* add diagnostic rows
- *(gantz_plyphon)* add range test and unwrap rows
- *(gantz_plyphon)* add multichannel and ambisonic pan rows
- *(gantz_plyphon)* add physical model rows
- *(gantz_plyphon)* add compander and silence detector rows
- *(gantz_plyphon)* add reverb, pitch shift, pluck and shift effect rows
- *(gantz_plyphon)* add chaos generator rows
- *(gantz_plyphon)* add dynamic noise, gauss and logistic rows
- *(gantz_plyphon)* add asymmetric lag and ramp rows
- *(gantz_plyphon)* add fixed-coefficient and section filter rows
- *(gantz_plyphon)* add measurement unit rows
- *(gantz_plyphon)* add timing unit rows
- *(gantz_plyphon)* add trigger unit rows
- *(gantz_plyphon)* add a rate constraint to unit descriptors
- *(gantz_plyphon)* tag fade gains by the write they gate

### Fixed

- *(gantz_plyphon)* address the second round of ~envgen feedback
- *(gantz_plyphon)* address ~envgen editor feedback
- demo-looper layout

### Other

- *(gantz_plyphon)* check that a kr impulse retriggers ~envgen
- simplify the buffer unit doc comments
- *(gantz_plyphon)* document the buffer rows and the remaining exclusions
- *(gantz_plyphon)* [**breaking**] bind buffers by source and scale playback rate in the def
- *(gantz_plyphon)* simplify the docs of the new unit rows
- *(gantz_plyphon)* list GVerb and the lifecycle units in the table exclusions
- *(gantz_plyphon)* rename the ~ramp operator row to ~opramp
- write socket, node and unit descriptions without semicolons
- group settings sections with ui.group
- trim the per-tab mute comments
- apply review fixes to the comment cleanup
- *(gantz_plyphon)* simplify comments in tests and egui nodes
- *(gantz_plyphon)* simplify and prune src comments
- *(gantz_plyphon)* strong headings without colons in DSP settings

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.2.0...gantz_plyphon-v0.3.0) - 2026-08-26

### Added

- *(gantz_plyphon)* dial the operator demos with number nodes
- *(gantz_plyphon)* add ringmod and waveshape demos
- *(gantz_plyphon)* operator rows for BinaryOpUGen/UnaryOpUGen
- *(gantz_plyphon)* accept timestamped batches on control inputs

### Fixed

- *(bevy_gantz_plyphon)* bound timestamped param sends per frame

### Other

- *(gantz_plyphon)* simplify the operator row comments
- *(gantz_plyphon)* pin operator behaviour and sugar round-trips
- *(gantz_plyphon)* decode operator names from the table
- *(gantz_pattern)* address review on naming and comments

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.1.1...gantz_plyphon-v0.2.0) - 2026-07-23

### Added

- *(app,plyphon)* [**breaking**] register unit nodes, migrate ~sinosc/~lag to the table
- *(format,plyphon)* unit keyword sugar + datum-aware label stems
- *(plyphon,egui)* UnitNode inspector and graph UI
- *(plyphon)* unit descriptor table + the generic UnitNode
- *(plyphon)* [**breaking**] keyed multi-param state + ParamBinding keys
- [**breaking**] builtins are data
- *(plyphon)* DSP-graph discovery as a pure data walk
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- [**breaking**] flip the app stack onto the concrete data registry
- canonical dehydration gate + skip-if-default serde sweep
- *(gantz_plyphon)* the ~playbuf sample-playback node
- *(gantz_plyphon)* thread BufferBinding through the compile pipeline
- *(gantz_plyphon)* AudioAsset canonical PCM + the dsp.buffer section
- *(plyphon)* style dsp signal edges in the graph view
- *(gantz_plyphon)* root-level dsp port classification
- *(bevy_gantz_plyphon)* surface per-head derive status via DspHead and a DSP pane
- *(gantz_plyphon)* add DeriveStatus and a readable derived-program description
- *(gantz_plyphon)* record per-port width/rate shapes during derivation
- *(gantz_plyphon)* add Display impls for DeriveError and FlattenError

### Other

- [**breaking**] purge typed-node CaHash
- [**breaking**] concrete Env, N-free plugins, app node trait retired
- *(plyphon,gantz)* graph-addr resolution and app-crate port
- *(gantz_egui)* named ExtPaneEntry + non_exhaustive ExtPaneCtx
- Merge pull request #332 from mitchmindtree/feat/hybrid-dsp-inputs

## [0.1.1](https://github.com/nannou-org/gantz/compare/gantz_plyphon-v0.1.0...gantz_plyphon-v0.1.1) - 2026-07-12

### Added

- *(gantz_plyphon)* add the ~sum node
- *(gantz_plyphon)* bridge every resolving edge across flatten boundaries
- *(gantz_plyphon)* sum multi-sourced inputs across instance boundaries
- *(gantz_plyphon)* sum multiple edges into a dsp input
- *(gantz_plyphon)* add a sum_signals channel-summing helper
- *(plyphon,bevy)* retry transient spawn failures next frame
- *(plyphon,bevy)* instancing is the default lowering for DSP refs
- *(bevy)* drive synths from the template pipeline
- *(plyphon)* staged template derivation + recursive instantiate
- *(plyphon)* flatten markers for instanced refs and root boundaries
- *(plyphon)* compile prep for instanced derivation
- *(dsp)* param-based bus/scope/fade wiring
- *(plyphon)* egui cargo feature gating the GUI impls
- *(core)* AsRefNode reference probe
- *(plyphon)* the plyphon base source
- *(bevy,plyphon)* DSP inline flag on refs
- *(plyphon)* Config, Status and the DSP settings tab
- *(plyphon)* add builtins() list and node_dsp_of probe
- *(dsp)* flatten nested graphs before synthdef derivation
- *(dsp)* add nested-graph flattening pass
- *(dsp)* thread node paths through synthdef derivation
- *(gantz_plyphon)* ~bus synthdef boundaries with per-region synths
- *(gantz_plyphon)* per-ugen rate (ar/kr) on ~sinosc and ~lag
- *(bevy_gantz_plyphon)* crossfade synth replacement instead of a hard cut
- *(gantz_plyphon)* ~pack/~unpack channel-routing nodes
- *(gantz_plyphon)* multichannel signals as channel-group edges
- *(gantz_plyphon)* ~scopeout branches gating + configurable channels
- *(gantz_plyphon)* full-resolution ~tap capture via plyphon ScopeOut
- *(gantz_plyphon)* add the ~tap DSP->control monitor node
- *(gantz_plyphon)* DSP->control monitor return-path infra
- *(gantz_plyphon)* summarise DSP node state as queued-update count
- *(gantz_plyphon)* .gantz keyword sugar for ~sine/~out/~lag
- *(bevy_gantz_plyphon)* schedule control updates ahead of the audio clock
- *(gantz_plyphon)* queue timestamped control updates in param state
- *(gantz_plyphon)* DSP control inputs + a ~lag node
- *(gantz_plyphon)* DSP param values as node state + combined inspector row
- *(gantz_plyphon)* clickless param updates via plyphon Params + set_control
- *(gantz)* wire the DSP crates into the app
- *(gantz_plyphon)* synthdef compiler + ~sine/~out DSP nodes

### Fixed

- Address cargo doc warnings in dsp, compile mods
- *(docs)* Various grammatical cleanup in comments
- *(gantz_plyphon)* keep control-input feeds out of derived synthdefs
- *(gantz_plyphon)* fixed-width value dialer in param inspector rows
- *(gantz_core)* don't panic ordering a pull over a subset of inputs

### Other

- *(gantz_plyphon)* unlink private Feed in instance module docs
- *(plyphon)* rename ui module to egui, one submodule per node
- *(plyphon)* consolidate egui impls into a ui module
- *(dsp)* cover nested-graph flattening
- *(gantz_plyphon)* rename the dsp socket type label to "signal"
- rebuild capped sample lists in one pass instead of push_back-per-element
- *(gantz_plyphon)* name dsp nodes after their ugens
- *(gantz_plyphon)* reuse gantz_core pull-eval order for synthdef ordering
