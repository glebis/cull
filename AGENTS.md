# Cull agent instructions

Cull is a local-first macOS image review and culling application for photographers,
artists and people who produce images at volume. It combines Tauri 2, SvelteKit 5,
Rust, SQLite, local image analysis and optional agent workflows. Protect original
files and the user's decisions. The app, CLI and MCP should expose consistent,
observable outcomes without requiring a cloud account.

## Safety and scope

- Never delete, reset, trash or overwrite a working `cull.db`, an original photo,
  a sidecar, or its only backup to repair a bug. Diagnose the code and preserve the
  data. The production library normally lives under
  `~/Library/Application Support/com.glebkalinin.cull/`.
- Use isolated temporary data, a separate app identifier/profile and authorized,
  disposable fixtures for QA. Verify the running binary, catalog path and target
  before any UI input. Prefer a dedicated test Mac (the configured Mini when
  available); do not steal focus on the user's working computer. Do not silently
  install over a current app, enable hardware/permissions, or mutate shared data.
- Browser mocks belong only in the browser test harness. Production components and
  `src/lib/api.ts` must use the real Tauri backend, not fabricated fallback data.
  Do not claim a simulated test proves native interaction, physical hardware,
  production performance or data recovery.
- Keep internal test recordings, personal photos and catalog contents private by
  default. Public assets and release claims require explicit scope and provenance.
  See [security](SECURITY.md), [license audit](docs/OPEN_SOURCE_AUDIT.md) and
  [asset policy](docs/ASSETS.md).

## Codebase map

| Area | Source |
|---|---|
| Frontend, Svelte 5 components and API | `src/lib/`, `src/app.css`, `src/routes/` |
| SQLite models, migrations, imports and smart collections | `src-tauri/src/db_core/` |
| IPC, CLI and MCP | `src-tauri/src/commands/`, `src-tauri/src/cli/`, `src-tauri/src/mcp/` |
| RAW development, preview and export | `src-tauri/src/raw/`, `src-tauri/src/preview/`, `src-tauri/src/export/` |
| Plugins | `plugins/`, `src-tauri/src/plugins/`, `src/lib/plugins/` |
| Website | `site/` |
| Regression and native/browser tests | `src-tauri/`, `tests/` |

Follow nearby patterns rather than duplicating architecture. Svelte 5 uses runes
and modern event attributes (`onclick`, `onkeydown`); stores use their established
contracts. Keep typed, error-reporting Tauri commands. `Database::open()` runs
migrations; use existing transaction and selection semantics, including global
selection IDs, rather than inventing a parallel data store.

Use actual current design tokens in `src/app.css`, [product direction](PRODUCT.md)
and [design guidance](DESIGN.md); do not duplicate stale hex/font tables or
tokenize an unreviewed interface. Prefer photo-first composition, shared
alignment, accessible states, and common interaction patterns. Never round a
leading-edge accent/state rail; use square-ended rails and straight leading corners.
For new UI work,
compare against the current Today direction and test the actual narrow and wide
layouts. Distinguish individual photo controls from editing or destructive
actions; use reversible operations and explicit confirmation where appropriate.

Generation runs and their raw sidecar JSON preserve provenance. CLIP/DINOv2
similarity is visual evidence, not source attribution. Smart collection filters
and NL parsing are deterministic; keep nested filter semantics and test
supported cases. Expose useful new capabilities through MCP/CLI where appropriate
with the same safety and permission rules as the UI; do not broaden access to
fill a missing feature or imply a plugin has physical hardware support.

## Verify the change

Use the repository's pinned toolchain ([versions](docs/toolchain.md)) and tracked
scripts. Read the relevant [test scenarios](TEST_SCENARIOS.md) and
[production interaction policy](docs/e2e-testing-policy.md).

For every major product/feature update, complete the [major-update qualification](docs/major-update-qualification.md) on an isolated QA Mac. Full automation and separately reviewed signed-candidate/manual receipts are required; mock/native smoke is not physical hardware signoff.

Use `npm run preflight -- <hook|quick|full|release>` for Cull readiness.
Do not use `bd preflight --check`: embedded bd preflight cannot be configured
for Cull and runs unrelated Go/Nix checks.

```bash
npm run preflight:hook       # shell syntax and no production mock imports
npm run preflight:quick      # frontend check and tests
npm run preflight:full       # frontend + Rust format, clippy and tests
npm run preflight:release    # full + audits, compatibility gates and build
npm run test:e2e             # browser-only smoke when applicable
```

- Rust commands run in `src-tauri/`: format there and run the complete
  `cargo test --lib` before merging Rust changes, not just a focused unit test.
  Use realistic migrated fixtures; canonicalize temp paths for macOS assertions.
- Browser E2E is a manual gate for covered changes. Use unique browser sessions;
  stable selectors for dynamic elements; dispatch real input/keyboard events for
  Svelte bindings. The separate packaged macOS smoke uses production WKWebView,
  not Vite or the mock. Follow the [policy](docs/e2e-testing-policy.md).
- For local app walkthroughs, run key real scenarios through the interface and
  record private video proof tied to the exact build, isolated test data and
  visible result. Report pass/fail/unverified honestly; do not treat a sped-up
  clip as a benchmark. Preserve the uncut evidence; apply the video-proof skill
  when available.

## Work and release workflow

Use the tracked issue workflow (`npm run bd -- ready`, `show`, `update`,
`close`, `prime`) and the wrapper in `scripts/bd.sh`. Read
[Beads notes](.beads/README.md) and [dev hooks](docs/dev-workflow-hooks.md).
Resolve version/schema mismatches with the correct installed binary; do not run
a migration or repair on a shared store blindly. Preserve issue-state changes
across branches; the tracked export is `.beads/issues.jsonl`.

Before landing, inspect the scoped commit list and diff, run relevant gates and
preserve unrelated changes in their existing worktrees. Never force-push,
discard dirty user work, clear someone else's stashes, or merge an unrelated
branch. If the task is review-only, a prototype or private QA, keep it local.
For an authorized scoped feature landing, use `npm run land:feature -- <branch>`;
it checks the exact head, waits for required CI and merges through GitHub.
Use `npm run land` for authorized committed session changes; honor the user's
intended destination and don't equate session completion with publication.
The [workflow guide](docs/dev-workflow-hooks.md) documents hooks and deliberate
overrides; report any skipped checks or failing gates.

Signed public releases are a separate operation. Check
[release configuration](release.config.json) and use the repository's release
commands; preserve immutable tags, asset checksums and signed-build provenance.
Verify the actual published README, feature claims and artifacts. Do not publish
from a review-only branch or substitute a test for a missing release gate.

## Licensing

Cull source is Apache-2.0, not source-available. Keep license metadata and notices
consistent across the package, Rust manifest, README and About dialog. Third-party
models, fonts, art, data and plugins retain their own terms. Run
`npm run audit:licenses` before publishing or changing dependencies/model downloads.
Do not add weight downloads without documented source, checksum, attribution and
compatible rights. User-supplied weights do not acquire a license from Cull.
Preserve [authorship](AUTHORSHIP.md), [contribution guidance](CONTRIBUTING.md) and
[open-source audit](docs/OPEN_SOURCE_AUDIT.md) when provenance changes.
