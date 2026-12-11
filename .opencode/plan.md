# Release Workflow Implementation Plan

Design finalized in conversation: manually triggered release cutter, release-PR-only
checks (semver-checks + kani), human merge, then tag + GitHub Release + crates.io
publish behind an environment approval. Version is sourced from the root
`Cargo.toml`; first release is 1.0.0 with no semver baseline.

## Component 0 — External prerequisites (user, GitHub/crates.io settings)

- [ ] Create GitHub environment `crates-io` in repo settings with required reviewers configured.
- [ ] Add `CARGO_REGISTRY_TOKEN` repo secret (only needed for the 1.0.0 first publish; remove after trusted publishing is registered on crates.io).
- [ ] *(Optional)* Configure branch protection / required status checks on `release/**` branches.

## Component 1 — `.github/workflows/release.yml` (release cutter)

- [ ] `on: workflow_dispatch` with no inputs; version parsed from `main`'s root `Cargo.toml` (robust TOML extraction, not naive grep) and validated as semver.
- [ ] `permissions: contents: write, pull-requests: write`; concurrency group `release-${{ github.ref }}` without cancel-in-progress.
- [ ] Full-history checkout with tag fetching so previous-release history is available.
- [ ] Resolve latest `v*` tag (`git tag -l 'v*' --sort=-v:refname`) to derive previous version and base commit.
- [ ] Guards, each failing with a clear message:
  - [ ] Version equals previous released version → fail ("bump Cargo.toml on main first").
  - [ ] `release/${version}` branch or `v${version}` tag already exists → fail.
  - [ ] No previous tag → only allowed as the first-release path.
- [ ] Branch creation: at previous tag's commit when a prior release exists; empty orphan branch otherwise. Push the branch.
- [ ] Open PR with base = `release/${version}`, head = `main` (merging main onto the release branch), titled `release(${version})`.
- [ ] PR body: compare link (`main...release/${version}`), previous release version/tag, version being cut.
- [ ] Verification: `actionlint` passes; version/tag parsing logic tested locally against real repo state.

## Component 2 — `.github/workflows/release-checks.yml` (release-PR-only gates)

- [ ] `on: pull_request` filtered to `branches: ['release/**']`; read-only permissions; concurrency group matching existing workflow style.
- [ ] **semver-checks job:**
  - [ ] Full-history + tags checkout; pinned `cargo-semver-checks`.
  - [ ] Skip with explicit "no baseline — first release" message (exit 0) when no previous `v*` tag exists.
  - [ ] Otherwise run `cargo semver-checks check-release --baseline-rev <previous-tag>`.
- [ ] **kani job:**
  - [ ] Bootstrap `kani-verifier` on the runner (Kani is not a rustup component).
  - [ ] Run `cargo kani --tests` with a generous `timeout-minutes`.
  - [ ] Comment explaining why kani gates releases (formal verification is the crate's core guarantee).
- [ ] Verify existing `tests.yml` / `clippy.yml` fire on release PRs unchanged (verify only — no edits to those files).
- [ ] Verification: `actionlint` passes; exact semver-checks and kani commands run locally.

## Component 3 — `.github/workflows/publish.yml` (tag → GitHub Release → crates.io)

- [ ] `on: push` filtered to `branches: ['release/**']`; `permissions: contents: write, id-token: write`; concurrency keyed on branch.
- [ ] **tag-and-release job:**
  - [ ] Parse version from branch `Cargo.toml`; fail if it doesn't match the branch name (`release/X.Y.Z` ↔ `X.Y.Z`).
  - [ ] Idempotency guard: no-op (exit 0) if `v${version}` tag already exists.
  - [ ] Create and push tag `v${version}` on the merged commit.
  - [ ] Create GitHub Release at the tag with auto-generated notes.
- [ ] **publish job** (`needs: tag-and-release`, `environment: crates-io`):
  - [ ] Checkout the tag ref specifically (published content == tagged content); pinned toolchain.
  - [ ] `cargo publish --dry-run` first (also validates the `macro_util` git dev-dependency doesn't block packaging).
  - [ ] Auth: use `CARGO_REGISTRY_TOKEN` if the secret is set (first release), otherwise OIDC trusted publishing; comment documenting the post-1.0.0 migration (register trusted publishing on crates.io, delete the token path).
  - [ ] `cargo publish` from the tag checkout.
- [ ] Verification: `actionlint` passes; local `cargo publish --dry-run` plus version/branch-match and idempotency logic tested.

## Component 4 — Validation (no fork dry-runs; no throwaway PRs on the real repo)

- [ ] Simulate cutter logic in a local scratch clone (under `/tmp/opencode`): orphan-branch first-release path, previous-tag path, and duplicate-tag guard — without touching `main` or opening PRs.
- [ ] Confirm by inspection (workflow `on:` filters) that release PRs trigger `tests`, `clippy`, and `release-checks`.
- [ ] Time kani locally to sanity-check the PR gate.

## Component 5 — Documentation

- [ ] *Removed by design* — release guide will be written by the maintainer in `CONTRIBUTORS.md`. Leave `README.md` untouched.

## Notes

- Implementation order: Component 1 → 2 → 3 → 4; Component 0 runs in parallel on the user's side.
- Riskiest assumptions to validate first: the orphan-branch first-release path, and the kani CI bootstrap.
