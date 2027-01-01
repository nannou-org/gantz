# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_collab-v0.5.0...gantz_collab-v0.6.0) - 2027-01-01

### Added

- *(collab)* grant read or write access to a vault by peer id
- *(collab)* recover missed tips through scoped digest pulls

### Fixed

- *(gantz_collab)* Reject invalid peer keys before dialing a fetch

### Other

- *(gantz_ca)* [**breaking**] tidy the registry API

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_collab-v0.4.0...gantz_collab-v0.5.0) - 2026-10-17

### Added

- [**breaking**] log the devices that a vault refuses

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_collab-v0.3.1...gantz_collab-v0.4.0) - 2026-10-03

### Added

- [**breaking**] sync name metadata through the vault
- *(gantz_collab)* [**breaking**] fail on an unreadable identity
- *(gantz_collab)* answer the version probe
- *(gantz_collab)* [**breaking**] exchange app versions in the vault handshake
- *(gantz_collab)* [**breaking**] add the vault protocol

### Fixed

- *(gantz_collab)* [**breaking**] bump the sync protocol for canonical integers

### Other

- *(gantz_collab)* describe the versioning policy
- [**breaking**] persist the collab identity through gantz_collab
- [**breaking**] move the store layer into a bevy-free gantz_store crate

## [0.3.1](https://github.com/nannou-org/gantz/compare/gantz_collab-v0.3.0...gantz_collab-v0.3.1) - 2026-09-28

### Other

- *(gantz_collab)* round-trip and pin every gossip variant
- *(gantz_collab)* merge the store verification and objects tests
- *(gantz_collab)* remove tests of iroh and getrandom behaviour

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_collab-v0.2.0...gantz_collab-v0.3.0) - 2026-09-26

### Fixed

- *(gantz_collab_sync)* feed a fetch response only to the fetch it answers

### Other

- fix residual wording in graph index and heads digest docs
- *(gantz_format)* simplify and prune comments in format, collab, pattern

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_collab-v0.1.0...gantz_collab-v0.2.0) - 2026-07-23

### Added

- *(collab)* live peer pointers over shared graphs
- *(gantz_collab)* GossipMsg::Action envelope
- *(collab)* relay visibility and a custom relay setting
- *(gantz_collab)* section and blob transport over wire and Update
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted

### Other

- *(collab)* [**breaking**] serve store is the registry with blob-at-rest graphs
