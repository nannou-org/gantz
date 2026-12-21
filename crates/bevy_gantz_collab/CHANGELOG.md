# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.5.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.4.0...bevy_gantz_collab-v0.5.0) - 2026-12-21

### Fixed

- *(bevy_gantz_collab)* Log only actions queued for broadcast
- *(bevy_gantz_collab)* Cache fetched graphs even when no head moves
- *(bevy_gantz_collab)* Release departed write stamps on tab navigation
- *(bevy_gantz_collab)* preserve write order when rejoining an open head
- *(bevy_gantz_collab)* forget action state when leaving a session

### Other

- *(bevy_gantz_collab)* encode actions once and reuse bounded queues
- [**breaking**] make Datum the one data form
- [**breaking**] compose node kinds at run time

## [0.4.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.3.0...bevy_gantz_collab-v0.4.0) - 2026-10-17

### Added

- flag graphs that a newer gantz synced here
- *(bevy_gantz_collab)* [**breaking**] link the app to a vault
- *(gantz_egui)* add the vault settings

### Other

- [**breaking**] move sections, ref resync and NamedRef into gantz_edit
- remove dead GUI state and session storage, fix stale docs

## [0.3.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.2.1...bevy_gantz_collab-v0.3.0) - 2026-10-03

### Added

- *(gantz_collab)* [**breaking**] exchange app versions in the vault handshake
- *(gantz_collab_sync)* sync a device with a vault
- *(gantz_collab)* [**breaking**] add the vault protocol

### Other

- [**breaking**] persist the collab identity through gantz_collab
- [**breaking**] move the store layer into a bevy-free gantz_store crate

## [0.2.1](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.2.0...bevy_gantz_collab-v0.2.1) - 2026-09-28

### Other

- updated the following local packages: gantz_ca, gantz_core, bevy_gantz, gantz_egui, bevy_gantz_egui, gantz_collab, gantz_collab_sync

## [0.2.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.1.1...bevy_gantz_collab-v0.2.0) - 2026-09-26

### Fixed

- *(bevy_gantz_collab)* announce merges minted for background names

### Other

- *(bevy_gantz_collab)* drive the plugin through gantz_collab_sync
- apply review fixes to the comment cleanup
- *(bevy_gantz)* simplify comments in bevy_gantz, collab and the app

## [0.1.1](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.1.0...bevy_gantz_collab-v0.1.1) - 2026-08-26

### Other

- updated the following local packages: gantz_core, bevy_gantz, gantz_egui, bevy_gantz_egui

## [0.1.0](https://github.com/nannou-org/gantz/compare/bevy_gantz_collab-v0.0.1...bevy_gantz_collab-v0.1.0) - 2026-07-23

### Added

- *(gantz_egui)* default the action send rate to ~16ms
- *(collab)* live peer pointers over shared graphs
- *(gantz_egui,bevy_gantz_collab)* configurable action send rate
- *(collab)* overlay sync progress until the join snapshot arrives
- *(bevy_gantz_collab)* remote action application
- *(bevy_gantz_collab)* action capture + broadcast
- *(gantz_collab)* GossipMsg::Action envelope
- *(bevy_gantz_egui,bevy_gantz_collab)* session undo/redo mints revert commits
- *(collab)* relay visibility and a custom relay setting
- *(collab)* joining opens the session tab immediately with progress
- *(collab)* sync node layouts between session peers
- *(gantz_egui)* collab UI - session row, Settings subtab, payloads
- *(bevy_gantz_collab)* session plugin bridging the collab runtime

### Fixed

- *(bevy_gantz_collab,gantz_egui)* batch rate-limited writes, replay all
- *(collab)* move mod and use decls to start of mod
- *(bevy_gantz_collab)* keep a fused push-eval when a newer write lands
- *(bevy_gantz_egui,bevy_gantz_collab)* announce sessions after view persistence
- *(gantz_egui,bevy_gantz_egui,bevy_gantz_collab)* seed merge-commit views at mint

### Other

- *(bevy_gantz_collab)* split lib.rs into ui, session and sync modules
- *(bevy_gantz_collab)* generic mark_dirty; SyncCtx system-param bundle
- *(bevy_gantz_egui)* shared finish for locally-minted merge commits
