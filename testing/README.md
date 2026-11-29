# Test fixtures

## Policy

- **CI is offline.** Tests must not fetch live documentation.
- **`nixos-render-docs-html`** is tested only via committed HTML snapshots in
  `data/nixos-render-docs-html/<Name>/` (`data_html`, `version_html`, `url`,
  `version_url`).
- **`options-json`** is tested via committed dumps in `data/options-json/*.json`.
  These must satisfy the nox-docs `options-json-v1` contract
  (`schemas/options-json-v1.schema.json`, vendored from nox-docs).
- **Live online checks** exist only as local-dev tests:
  `cargo test --features online-tests`. They are never enabled in CI.

## Refreshing fixtures

HTML fixtures (local-dev / maintainer):

```sh
python3 testing/update_sources.py
```

options-json fixtures: copy from a local `nixosOptionsDoc` output or a
nox-docs release asset, then trim if desired and keep filenames stable.

When the nox-docs schema version changes, update
`schemas/options-json-v1.schema.json` (or the new versioned file) from the
nox-docs repo and adjust parsing if needed.
