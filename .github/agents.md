# `.github/` — GitHub Automation Configuration

## Purpose & Boundaries
Contains GitHub Actions CI/CD workflow definitions and repository automation configuration. Does not contain application runtime code or domain logic.

## Inventory
- `workflows/` — GitHub Actions CI (`ci.yml`) and multi-platform release publishing (`release.yml`) workflows.
- `agents.md` — Folder documentation for `.github/`.

## Invariants
- Keep every non-ignored directory under `.github/` synchronized with its own `agents.md`.
- Maintain strict build order (`apps/receiver-web` built before Rust crates) in all workflow definitions.

## Verification
- Parse and validate workflow YAML files locally or via GitHub Actions triggers on `main`.
