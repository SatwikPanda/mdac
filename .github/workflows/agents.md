# `.github/workflows/` — GitHub Actions CI/CD Workflows

## Purpose & Boundaries
Defines automated continuous integration checks and tagged release packaging for `mdas`. Must not commit compiled binaries, credentials, or secrets.

## Inventory
- `ci.yml` — Runs frontend `tsc`/`vitest`/`vite build`, recursive `agents.md` integrity verification, Windows full-workspace tests/build, and Linux headless host tests/build on pushes and PRs to `main`.
- `release.yml` — Triggered on `v*.*.*` tags (or manual `workflow_dispatch`); builds, tests, packages Windows NSIS installer (`*-setup.exe`), portable Windows `.exe`/`.zip` (`desktop-tauri`, `desktop-host`), and Linux CLI (`desktop-host`) tarball, generates `SHA256SUMS.txt`, and publishes a GitHub Release.
- `agents.md` — Folder documentation for `.github/workflows/`.

## Invariants
- `frontend` / `build-frontend` MUST execute and upload `apps/receiver-web/dist` before Rust jobs run (`rust-embed` dependency).
- `docs-integrity` must verify `AGENTS.md` / `agents.md` presence across all non-ignored directories.
- `release.yml` requires `permissions: contents: write` to create GitHub Releases and upload artifacts.

## Verification
- Push to `main` triggers `CI` (`ci.yml`); pushing tag `v*.*.*` triggers `Release` (`release.yml`).
