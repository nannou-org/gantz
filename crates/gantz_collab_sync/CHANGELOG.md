# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_collab_sync-v0.3.0...gantz_collab_sync-v0.4.0) - 2027-01-01

### Added

- *(collab)* grant read or write access to a vault by peer id
- *(collab)* recover missed tips through scoped digest pulls
- *(gantz_edit)* rename named graphs across a registry

### Fixed

- *(collab)* preserve occupied local names when joining a session
- *(gantz_cli)* Parse session tickets once and disconnect on Ctrl-C
- *(gantz_collab_sync)* Stop decoding joins at the first malformed graph

### Other

- *(gantz_collab_sync)* Share object decoding and verification on join
- *(gantz_ca)* [**breaking**] tidy the registry API

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_collab_sync-v0.2.0...gantz_collab_sync-v0.3.0) - 2026-10-17

### Added

- [**breaking**] log the devices that a vault refuses
- *(bevy_gantz_collab)* [**breaking**] link the app to a vault

### Other

- *(gantz_collab_sync)* depend on gantz_edit, not gantz_egui
- [**breaking**] move sections, ref resync and NamedRef into gantz_edit
- [**breaking**] add the gantz_edit crate with the view model

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_collab_sync-v0.1.1...gantz_collab_sync-v0.2.0) - 2026-10-03

### Added

- [**breaking**] sync name metadata through the vault
- *(gantz_collab_sync)* report the vault link status and failures
- *(gantz_collab)* answer the version probe
- *(gantz_collab)* [**breaking**] exchange app versions in the vault handshake
- *(gantz_collab_sync)* sync a device with a vault
- *(gantz_collab)* [**breaking**] add the vault protocol

### Other

- *(gantz_collab_sync)* track one piece of work per vault name

## [0.1.1](https://github.com/nannou-org/gantz/compare/gantz_collab_sync-v0.1.0...gantz_collab_sync-v0.1.1) - 2026-09-28

### Other

- updated the following local packages: gantz_ca, gantz_egui, gantz_collab

## [0.1.0](https://github.com/nannou-org/gantz/compare/gantz_collab_sync-v0.0.0...gantz_collab_sync-v0.1.0) - 2026-09-26

### Added

- *(gantz_collab_sync)* extract the host-agnostic session sync plane

### Fixed

- *(gantz_collab_sync)* feed a fetch response only to the fetch it answers
