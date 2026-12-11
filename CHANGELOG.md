# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Security

- `.index.json` data is validated on load: record paths, duplicates, display
  names and tags must stay inside the library root. A crafted index can no
  longer make `init`/`update`/`view`/`rm`/`restore`/`mv` move, write or delete
  files outside the library (including via nested-library adoption).
- Containment is now canonical, not just lexical: record paths whose
  deepest existing ancestor resolves (via symlinks) outside the library
  are rejected at load, and again at the point of movement/deletion.
  A symlinked `.files/` is refused as the store. Record locations may
  no longer point at `.index.json`, `.index.lock`, or `.files/` content.
  The index temp file is created exclusively (never following a planted
  symlink), the directory is fsynced after rename, the lock file carries
  an ownership token (a stale holder can no longer delete its
  successor's lock), and `save` re-validates so an unloadable index can
  never be persisted.
- `view --tags` categories are validated at entry (exit 2): previously
  e.g. `--tags=CON` or `--tags=../evil` saved an unloadable `view.by`
  and bricked every later command. Names the index cannot represent
  (e.g. a POSIX filename containing `\`) are now skipped at intake as
  reported problems instead of being recorded.
- Plugin git installs reject option/transport injection (`-…`,
  `ext::…`, credentials in URLs), clone behind `--`, sanitize the
  derived directory name, and install disabled. Plugin lookups run
  under a spawn-anchored deadline with concurrent stdin/stdout
  pumping, a 1 MiB output cap, and a process-group kill on timeout
  (previously a plugin writing >64 KiB, or not reading stdin, could
  hang the GUI forever). `storey-meta` bounds file size, hint count
  and value length on untrusted media.

### Fixed

- `view` no longer destroys a stored object named `.probe-target`/`.probe`:
  the link-capability probe now runs in a uniquely-named temporary directory.
- `view`/`restore` preserve nested libraries instead of wiping them, so a
  failed nested adoption can still be repaired.
- Nested adoption saves the parent index before removing each child
  `.index.json`, so a later failure or crash cannot lose adopted metadata.
- `mv` saves the index immediately after the file rename and rebuilds the full
  link plan; link failures are non-fatal warnings (no more half-applied
  renames that a later `--verify` would prune).
- `restore` persists each completed move and saves before clearing views, so a
  failure mid-restore no longer leaves an unsaved, inconsistent index.
- Store names differing only by case count as taken, so `F.MKV` vs
  `f.mkv` no longer overwrites on case-insensitive filesystems
  (macOS, Windows, exFAT).
- Tag category/value names are validated on every write (CLI, GUI,
  plugin suggestions); invalid names are rejected instead of
  breaking views.
- Nested-library adoption moves stranded `.files/` content into the
  parent store instead of deleting it, and keeps a duplicate file
  when the parent copy is missing.
- Adopting two nested libraries with identical content no longer
  leaves an orphaned second store copy (the duplicate child blob is
  purged, never re-imported as an orphan).
- Contract shape: `restore` emits `"conflicts": []` (was `null`);
  `view` emits `linkErrors` (was snake_case, omitted when empty).
  Failure diagnostics under `--json` are JSONL on stderr like every
  other line. Duplicate-recreation failures in `restore` now exit 1.
  Interrupting `view` mid-link no longer records the incomplete view
  as built (exit 130). `view --force`/`restore --force` name the
  destroyed untracked files on stderr.
- Gates: `check-limits.sh` fails closed (missing dir / failed `find`
  is an error, spaced paths work, QML is scanned) with a PowerShell
  twin for Windows `lint:*`; all cargo tasks run `--locked`, clippy
  runs `--all-targets`; the release workflow validates
  tag == `VERSION` == workspace version before building, scopes
  `contents: write` to the publish job, and fails uploads on missing
  artifacts. GUI suggest/metadata/git-install/view-build now run on
  worker threads under the busy flag instead of freezing the UI.

### Changed

- Duplicate files are recorded, not deleted at index time: the new per-record
  `duplicates` array holds their paths and excludes them from future scans.
  Creating a view moves only non-duplicate files into `.files/` and removes the
  redundant copies; `restore --duplicates` recreates them (hard link, symlink
  fallback) so no bytes are ever copied. Reports gain `duplicates` (recorded /
  removed) and `duplicates_recreated`/`duplicate_paths`; `purged` now covers
  only store-blob deduplication.

- Nested-library adoption is existence-based: a child record resolves
  when its file exists at the recorded location (no re-hash; sizes
  and hashes are trusted, `update --verify` stays the content check).
  Unresolved entries keep the child `.index.json` and exit 1, unless
  `init`/`update --force` is given, which removes it and drops them
  (not added, not reported as problems — one stderr note, nothing
  more).

## [0.2.0] - 2026-10-14

### Added

- Embedded metadata suggestions (`storey-meta` crate): the tag
  editor's `Metadata` button reads audio tags, JPEG EXIF, and PNG
  text chunks locally (no network); the `Apply all` path is shared
  with plugin suggestions.

### Changed

- All-Rust monorepo in one workspace: CLI ported from Go
  (`init/update/view/list/tag/rm/mv/restore/status`, byte-identical
  envelopes verified differentially), GUI links `core` directly
  instead of spawning a subprocess, and UI logic lives in the new
  `ui` crate (`apps/gui` is a thin Qt shell). `storey-shared` and
  the Go tree are gone.

### Removed

- TUI (`storey-tui`): the terminal client is gone. `apps/tui` and
  its `build/test/lint/dev:tui` tasks, CI job, and release
  artifacts are removed; the monorepo is CLI + GUI only.
- Go toolchain: `cli_go` and `dist-cli.sh` are gone; releases build
  the Rust CLI natively per OS (macOS is arm64 throughout now).

### Fixed

- CI installs `rustfmt`/`clippy` into the active toolchain before
  linting, so fresh runners no longer fail `lint:*` on missing
  components.
- Releases ship per-app archives (`storey-<ver>-<os>-<arch>`,
  `storey-gui-<ver>-<os>-<arch>`, `.tar.gz` on Linux/macOS,
  `.zip` on Windows) instead of a flat,
  colliding file list; stray build files (`.d`) no longer upload.

## [0.1.0] - 2026-10-11

### Added

- CLI (`storey`): `init`, `update` (`--verify`, `--dry-run`), `view`
  (`--force`, `--dry-run`), `restore`, `rm`, `mv`, `tag`, `list`,
  `status` — all with `--json` envelopes and live stderr progress.
- Content tracking: hash-identified records, duplicate purging, and
  move/rename detection that repoints records (tags kept) instead of
  deleting.
- Crash safety: `.index.lock` writer serialization, index saved right
  after file moves, SIGINT/SIGTERM saves first (exit `130`), and
  stranded store content reconciled by hash before any prune.
- View robustness: pre-move filesystem link probe, OS junk and
  partial-download ignore list, one flat `Unsorted` for fully
  untagged files.
- TUI (ratatui): browse/files/detail/plugins views, background ops
  with progress, tag editing, plugin suggestions.
- GUI (Qt6): explorer shell with Files|Folders toggle, view-tag
  breadcrumbs, tag editor with prefill and suggestions, plugin
  install with trust confirm.
- Plugins: external suggester protocol (record JSON on stdin,
  suggestion array on stdout) via `ui.toml` plus `manifest.json`;
  documented in `docs/PLUGINS.md`.
- Release tooling: per-OS builds with checksums, patch notes taken
  from this file (`scripts/release-notes.sh`).

### Fixed

- `view`/`restore` JSON payloads emit `[]`, never `null`, for empty
  lists.
- `restore` collects every file in shared view directories (a
  `SkipDir`-on-file walk bug left siblings behind).
