# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_cli-v0.3.0...gantz_cli-v0.4.0) - 2027-01-01

### Added

- *(cli)* check out and publish named vault graphs by revision
- *(collab)* grant read or write access to a vault by peer id
- keep node state only for graphs that opt in
- add a keep toggle and a reset for node state
- keep a graph running from the command line with run --live
- *(gantz_egui)* add a state node for GUI controls to edit
- [**breaking**] move base graphs into dot namespaces
- [**breaking**] rename old base graph names on load and import

### Fixed

- *(cli)* allow vault pushes to resolve conflicting dependency pins
- *(cli)* read push input before linking and wait for the push reply
- *(cli)* retry interrupted admin reads within the original deadline
- *(cli)* revoke managed grants offline and log persisted access changes
- *(store)* distinguish missing blobs and count unreadable entries in vaults
- *(gantz_cli)* Keep stderr out of the interrupt handler
- *(gantz_cli)* Finish the current join tick before disconnecting
- *(gantz_cli)* Parse session tickets once and disconnect on Ctrl-C
- *(gantz_cli)* compare mirrored layouts over the stored layout

### Other

- *(cli)* move vault usage into the crate docs
- *(gantz_cli)* Explain live mode in run help
- *(gantz_cli)* Keep options and execution together for each command
- [**breaking**] compose node kinds at run time
- [**breaking**] move the format, export and base modules to gantz_edit
- *(gantz_edit)* [**breaking**] make the node codec generic over the node type

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_cli-v0.2.0...gantz_cli-v0.3.0) - 2026-10-17

### Added

- *(gantz_cli)* [**breaking**] hand out the vault ticket only on request
- [**breaking**] log the devices that a vault refuses
- *(bevy_gantz_collab)* [**breaking**] link the app to a vault

### Fixed

- *(gantz_cli)* keep iroh's network reports out of the default logs
- *(gantz_cli)* leave the timestamps of vault logs to the journal
- *(gantz_cli)* log without colour when stderr is not a terminal
- *(gantz_cli)* close the vault's connections when interrupted

### Other

- [**breaking**] move sections, ref resync and NamedRef into gantz_edit
- share one fixpoint loop for base sources
- *(gantz_cli)* say that only serve creates the vault directory

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_cli-v0.1.0...gantz_cli-v0.2.0) - 2026-10-03

### Added

- [**breaking**] sync name metadata through the vault
- *(gantz_cli)* guard the vault directory against other versions
- *(gantz_collab)* [**breaking**] fail on an unreadable identity
- *(gantz_collab)* answer the version probe
- *(gantz_collab)* [**breaking**] exchange app versions in the vault handshake
- *(gantz_cli)* add the vault subcommand
- *(gantz_collab_sync)* sync a device with a vault
- *(gantz_collab)* [**breaking**] add the vault protocol

## [0.1.0](https://github.com/nannou-org/gantz/compare/gantz_cli-v0.0.1...gantz_cli-v0.1.0) - 2026-09-28

### Added

- *(gantz_cli)* add the run subcommand
- *(gantz_io)* add the main! node
- *(gantz_io)* add the gantz_io crate with the log node
- *(gantz_cli)* move the gantz CLI into a library crate

### Other

- *(gantz_egui)* move the bang and number nodes into gantz_egui
- *(gantz_core)* move the list node into gantz_core
