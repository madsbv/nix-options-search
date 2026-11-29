# Changelog
All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]
### Changed
- Bump minimum supported Rust version to 1.88.0
- **Documentation backends:** sources now have a `kind` describing how option documentation is obtained:
  - `options-json` (default): Nix module `options.json` dumps (the [nox-docs](https://github.com/madsbv/nox-docs) contract). Supports remote URLs (`.json` / `.json.zst`) and local `path` files.
  - `nix-eval`: build an `options.json` via `nix build flake#attr` (custom modules / arbitrary versions).
  - `nixos-render-docs-html`: legacy DocBook XHTML scraping (classic `nixos-render-docs` manuals). No longer the primary path.
- Built-in sources (NixOS, nix-darwin, home-manager) consume prebuilt dumps from nox-docs Release assets instead of scraping multi-megabyte HTML manuals. Home Manager’s site moved to split mdBook pages and broke the old HTML scraper.
- New per-source config fields: `kind`, `path`, `flake`, `attr`, `modules`, `doc_base_url`, `doc_url_style`, `version`. Configs that only set `url` / `version_url` still work and default to `nixos-render-docs-html`.
- Documentation links honour `doc_base_url` + `doc_url_style` (`anchor` or `home-manager-split`).

### Testing
- CI is offline and never downloads live documentation. HTML scraping is covered only by committed fixtures under `testing/data/nixos-render-docs-html/`.
- `options-json` parsing is covered by committed fixtures under `testing/data/options-json/` (aligned with the nox-docs `options-json-v1` schema vendored at `testing/schemas/`).
- Live end-to-end checks remain available locally via `cargo test --features online-tests` and are **not** run in CI.

### Removed
- `default.nix`. Use the flake instead (`nix build`, `nix run`)

## [0.3.5] - 2025-12-08
- Fix name of default binary in flake
- Fix nixos-unstable source links pointing to non-existent future release branches

## [0.3.4] - 2025-04-05
- Update nix-darwin source url to nix-darwin.github.io page

## [0.3.3] - 2025-02-12
- Add dependency injection mechanism to enable testing specifically online data requests vs cached data.
- Documentation updates
- Fix links to nixos-unstable sources. Their docs started linking to the 25.05 branch of the nixpkgs repo, which does not exist, so redirect to the nixos-unstable branch.

## [0.3.2] - 2025-01-15
- Gate tests which depend on an internet connection behind a (non-default) feature flag. This enables nox to be added as a package in a nixos config, which by default does not allow internet access while building.

## [0.3.1] - 2025-01-07
- Add a tab for NixOS Unstable channel options
- Display the version of each source (e.g. NixOS 24.11 for the current stable branch)

## [0.3.0] - 2025-01-02
- Add option to scroll through list and highlight individual items to show more information.
- Add option to open link to the source of highlighted item, and the docs webpage.
- Add Vim style bindings.
- Add dynamically updated, smaller, and much faster caching system. Nox now no longer has a compiled-in cache, but instead manages and auto-updates its cache in its data directory. The location of the cache is determined by `$NOX_DATA` if it is defined; else to a project-specific folder in the standard data directory for your system (`$XDG_DATA_HOME` on Linux, `~/Library/Application Support` on Darwin).
- Add a nix flake for this package.

## [0.2.1] - 2024-04-18
- Update dependencies and cached html files

## [0.2.0] - 2024-03-29
- Changed binary name to `nox`.
- Updated documentation.
- Fixed vanishing text bug.
- Fixed bug causing some text to appear entirely in lowercase.

## [0.1.0] - 2024-03-08
Initial release.

### Added
- Backend code for retrieving, parsing and searching options for Nix-Darwin, NixOS and Home Manager.
- Frontend TUI
- README.md
