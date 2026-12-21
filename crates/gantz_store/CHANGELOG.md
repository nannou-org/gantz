# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/nannou-org/gantz/compare/gantz_store-v0.1.1...gantz_store-v0.2.0) - 2026-12-21

### Fixed

- *(store)* distinguish missing blobs and count unreadable entries in vaults
- *(store)* keep pending indices behind updated entries on retry
- *(gantz_store)* retry unfinished registry writes on the next save
- *(gantz_store)* preserve unreadable blobs and reject a broken manifest

### Other

- *(gantz_ca)* [**breaking**] tidy the registry API

## [0.1.1](https://github.com/nannou-org/gantz/compare/gantz_store-v0.1.0...gantz_store-v0.1.1) - 2026-10-17

### Other

- updated the following local packages: gantz_ca

## [0.1.0](https://github.com/nannou-org/gantz/compare/gantz_store-v0.0.1...gantz_store-v0.1.0) - 2026-10-03

### Other

- [**breaking**] move the store layer into a bevy-free gantz_store crate
