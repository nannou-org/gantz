# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_pattern-v0.1.3...gantz_pattern-v0.2.0) - 2026-12-21

### Added

- *(gantz_pattern)* [**breaking**] Make / always slow and % write a ratio in the mini-notation
- *(gantz_pattern)* Add polymeter, a : in symbols and pattern euclid arguments to the mini-notation
- Add a timeline pane with one group per timeline node
- Show and move a playhead in the timeline
- *(gantz_pattern)* [**breaking**] Make pat.window a node type with a clock map
- *(gantz_pattern)* Add the pat.timeline node
- *(gantz_pattern)* Add pat.cache
- *(gantz_pattern)* add a schedule demo and build demos from nodes
- *(gantz_pattern)* add pattern and schedule nodes
- *(gantz_pattern)* label the key of pat.key and sched.pick
- *(gantz_pattern)* add a demo of voices
- *(gantz_pattern)* add a demo that plays and draws one pattern
- *(gantz_pattern)* nudge a cycle point by seconds
- *(gantz_pattern)* read the events alive at a cycle point
- *(gantz_pattern)* add sched.map
- *(gantz_pattern)* add control maps
- *(gantz_pattern)* [**breaking**] drive windows from a tempo pattern
- [**breaking**] define the pattern nodes as data
- rework the demos for the new nodes and edges
- *(gantz_pattern)* [**breaking**] rename pmini and pplot to pat.mini and pat.plot
- [**breaking**] move base graphs into dot namespaces

### Fixed

- *(gantz_pattern)* Match Tidal for euclid arguments, weights in <> and polymeter step counts
- *(gantz_pattern)* Wait for a complete tick before starting a clock
- *(gantz_pattern)* play each slowcat pattern in its own cycles
- *(gantz_pattern)* apply one side as Tidal's <* and *> do
- *(gantz_pattern)* smooth the level of the maps demo

### Other

- Merge pull request #578 from JoshuaBatty/feat/mini-polymeter-euclid-args
- *(gantz_pattern)* share span and colour controls for plots and timelines
- *(gantz_pattern)* cover span limits and stored pattern settings
- *(gantz_egui)* Decode the figures of a timeline only when they change
- *(gantz_pattern)* Skip the pat.scalelen lookback when no event grows
- *(gantz_pattern)* Format the pat.cache tests
- *(gantz_pattern)* reword and rearrange the pattern demos
- *(gantz_pattern)* name the timed pairs a schedule
- *(gantz_pattern)* give each part of a window its own outlet
- *(gantz_pattern)* read the cps from numbers only
- *(gantz_pattern)* give the tick to the numbers as a bang
- *(gantz_pattern)* call the cycles per second cps throughout
- *(nix)* bump nixpkgs

## [0.1.3](https://github.com/nannou-org/gantz/compare/gantz_pattern-v0.1.2...gantz_pattern-v0.1.3) - 2026-10-17

### Other

- updated the following local packages: gantz_ca, gantz_core, gantz_format, gantz_egui, gantz_rng

## [0.1.2](https://github.com/nannou-org/gantz/compare/gantz_pattern-v0.1.1...gantz_pattern-v0.1.2) - 2026-10-03

### Other

- update Cargo.toml dependencies

## [0.1.1](https://github.com/nannou-org/gantz/compare/gantz_pattern-v0.1.0...gantz_pattern-v0.1.1) - 2026-09-26

### Added

- *(gantz_pattern)* add pat/map-events and the pmapevents graph
- *(gantz_pattern)* add pat/indices and the pindices graph
- Improve layout of recently introduced demo graphs
- Improve layout and commentary in demo-pplot
- *(gantz_pattern)* add demo-pplot
- *(gantz_pattern)* add pplot keyword sugar
- *(gantz_pattern)* plot labels, lanes and value channels in pplot
- *(gantz_pattern)* add fit resolution and edge padding to pplot
- *(gantz_pattern)* show pplot in demo-pattern
- *(gantz_pattern)* add pplot node
- *(gantz_pattern)* add pat/plot-data and pat/as-span

### Fixed

- *(gantz_pattern)* clamp out-of-range pplot sugar integers
- *(gantz_pattern)* keep non-finite values off the plot value axis
- *(gantz_pattern)* avoid a context deadlock in the pplot key editor

### Other

- *(gantz_pattern)* build pat/pure from a per-cycle helper
- *(gantz_pattern)* skip the event sort in pat/plot-data
- use run_ui in headless egui tests
- *(gantz_egui)* return the plot response from show_plot and share stacked rows
- simplify comments in nix, trunk, web and workflow files
- *(gantz_format)* simplify and prune comments in format, collab, pattern

## [0.1.0](https://github.com/nannou-org/gantz/compare/gantz_pattern-v0.0.2...gantz_pattern-v0.1.0) - 2026-08-26

### Added

- *(gantz_pattern)* settle-based pm error feedback, rename psecs
- *(gantz)* register the pm node and use it in the demo
- *(gantz_pattern)* add the pm node, parsing at graph compile time
- *(gantz_pattern)* parse mini-notation in rust, emitting combinators
- *(gantz_pattern)* represent events as a transparent struct
- *(gantz_pattern)* add the pm node and a mini-notation demo
- *(gantz_pattern)* add runtime mini-notation via pat/m
- *(gantz_plyphon)* accept timestamped batches on control inputs
- *(gantz)* wire the pattern domain base file and steel module
- *(gantz_pattern)* add the query windower and delivery helpers
- *(gantz_pattern)* add euclidean rhythms via bjorklund
- *(gantz_pattern)* add joins, the apply family and map/filter/merge
- *(gantz_pattern)* add rates, cats, shift and fit-span
- *(gantz_pattern)* add constructors and sorted query
- *(gantz_pattern)* add span algebra and event representation

### Fixed

- *(gantz_pattern)* size the pm editor to its notation
- *(gantz_pattern)* stop tick! clobbering the demo's cps dial
- *(gantz_pattern)* silence partial evals throughout the module
- *(gantz_pattern)* reset the query window on jumps beyond a cap

### Other

- *(gantz_pattern)* rename the pm node to pmini
- *(gantz_pattern)* make the pm node pure, error on bad notation
- *(gantz_pattern)* simplify the demo to the audio leg
- *(gantz_pattern)* p-prefix the euclid nodes too
- *(gantz_pattern)* address review on naming and comments
- *(gantz_pattern)* license under GPL-3.0-or-later
