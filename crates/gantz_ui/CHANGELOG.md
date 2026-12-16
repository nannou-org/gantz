# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.5.1...gantz_ui-v0.6.0) - 2026-12-16

### Added

- Add a timeline pane with one group per timeline node
- Show and move a playhead in the timeline
- *(gantz_ui)* Add a timeline element
- *(gantz_ui)* let a text input show as plain text
- define node types as data
- add bound, choice and color GUI elements
- [**breaking**] move base graphs into dot namespaces

### Other

- *(gantz_egui)* Decode the figures of a timeline only when they change
- [**breaking**] make Datum the one data form

## [0.5.1](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.5.0...gantz_ui-v0.5.1) - 2026-10-17

### Other

- updated the following local packages: gantz_core

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.4.0...gantz_ui-v0.5.0) - 2026-10-03

### Added

- *(gantz_ui)* add a dialer prefix attr

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.3.0...gantz_ui-v0.4.0) - 2026-09-28

### Added

- *(gantz_core)* [**breaking**] let a steel module carry a rust builtin module

### Fixed

- *(gantz_egui)* gate trace_view behind the tracing feature
- *(gantz_ui)* keep i64 integers intact on 32-bit targets

### Other

- *(gantz_ui)* drop duplicate codec tests and merge ui module cases
- move small integration test files into unit test modules

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.2.1...gantz_ui-v0.3.0) - 2026-09-26

### Added

- *(gantz_ui)* add the gantz/ui Steel helper module
- *(gantz_ui)* add an indenting pretty printer for SExpr

### Fixed

- *(gantz_base)* [**breaking**] prefix the gui element base graphs with ui

### Other

- apply review fixes to the comment cleanup
- *(gantz_ui)* simplify comments and dedupe the UI tree model docs

## [0.2.1](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.2.0...gantz_ui-v0.2.1) - 2026-08-26

### Other

- updated the following local packages: gantz_core

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.1.1...gantz_ui-v0.2.0) - 2026-07-23

### Added

- *(gantz_ui)* add the interactive attr to the plot element

## [0.1.1](https://github.com/nannou-org/gantz/compare/gantz_ui-v0.1.0...gantz_ui-v0.1.1) - 2026-07-12

### Other

- updated the following local packages: gantz_core
