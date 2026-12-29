# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.7](https://github.com/srnnkls/henia/compare/v0.1.6...v0.1.7) - 2026-12-29

### Miscellaneous Tasks

- Run the macOS gate on the mini ([#21](https://github.com/srnnkls/henia/pull/21))


## [0.1.6](https://github.com/srnnkls/henia/compare/v0.1.5...v0.1.6) - 2026-12-27

### Bug Fixes

- *(components)* Expand packages without the project's components ([#18](https://github.com/srnnkls/henia/pull/18))


## [0.1.5](https://github.com/srnnkls/henia/compare/v0.1.4...v0.1.5) - 2026-12-25

### Bug Fixes

- *(lint)* Skip plain documents in deprecated-reference ([#16](https://github.com/srnnkls/henia/pull/16))


## [0.1.4](https://github.com/srnnkls/henia/compare/v0.1.3...v0.1.4) - 2026-12-23

### Features

- *(lint)* Let a package name the slots its consumers declare ([#13](https://github.com/srnnkls/henia/pull/13))

### Bug Fixes

- *(deps)* List linked packages fast and sync them past dangling links ([#14](https://github.com/srnnkls/henia/pull/14))


## [0.1.3](https://github.com/srnnkls/henia/compare/v0.1.2...v0.1.3) - 2026-12-20

### Features

- *(lint)* Resolve henia show addresses and flag relative skill links ([#10](https://github.com/srnnkls/henia/pull/10))


## [0.1.2](https://github.com/srnnkls/henia/compare/v0.1.1...v0.1.2) - 2026-12-17

### Bug Fixes

- *(deps)* Target the store from the real state directory ([#9](https://github.com/srnnkls/henia/pull/9))
- Fail a sync when store content phora did not deploy is in the way

### Miscellaneous Tasks

- Update Cargo.lock dependencies


## [0.1.1](https://github.com/srnnkls/henia/compare/v0.1.0...v0.1.1) - 2026-12-03

### Bug Fixes

- Keep a linked package's skills and read the user config.toml ([#4](https://github.com/srnnkls/henia/pull/4))


## [0.1.0](https://github.com/srnnkls/henia/releases/tag/v0.1.0) - 2026-12-03

### Features

- Offer to consumers only through the package manifest
- Resolve the user config dir from HENIA_CONFIG_DIR
- Reach parity green and port the docs
- Port the write commands
- Port install on meros and the read commands
- *(cli)* Parse henia's commands into domain values and map exits

### Bug Fixes

- Match henia-go on the migrated tropos and loqui

### Testing

- Stop CLI tests from finding an enclosing git checkout

### Miscellaneous Tasks

- Move to Rust 1.100.1
- Scaffold the Rust henia workspace

