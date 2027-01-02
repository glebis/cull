# Major-update qualification

Use this gate for every major product update (a feature/milestone release, even
while Cull is on a 0.x version), including the January release candidate. An
ordinary small fix still follows the existing CI and release policy. Qualification
is **required before promoting a major update**; it supplements, not replaces,
the existing signed canary, publication gate and clean-machine DMG checks.

The matrix below is an inventory of implemented assertions and residual manual
work, not a test result. Browser mocks exercise UI logic; they cannot establish
native I/O, RAW fidelity, permission prompts, a physical trackpad gesture, or
release signing. No earlier green build or screenshot establishes coverage for
another commit.

## Critical-path matrix

| Critical path | Existing automated coverage included in this gate | Additional mandatory native evidence |
|---|---|---|
| Import, file identity, storage and recovery (C01–02, S21–23, S44–47) | Rust database/import/compat tests and packaged initial/restart folder smoke; browser external-drive scope, missing/empty state and import UI behavior; native recovery-disconnect applies/undoes against the real socket and verifies original hashes | **native-import-and-recovery:** use test SD/removable disk or disk image, reimport duplicates, cancel/error, unmount/remount, relink a moved folder; verify path resolution, original SHA-256, counts, journal and reopen; Finder drag/drop, missing/cloud file and permission denial cannot be inferred from mocks |
| Curation, navigation, keyboard and target identity (S01–13, S26–31, S48) | Browser S01–03/S09–11/S26–29, standalone photo-targeting in Grid/Compare/Loupe, packaged click/selection/Loupe/context menu, Rust decision/selection/query tests | **native-curation-and-search:** select by click/keyboard, compare, rate and pick/reject one or many, undo/redo; context command hits the clicked photo, safe Trash confirm/cancel/undo; restart and assert the same IDs and decisions, without touching originals |
| Search, smart collections and Selection Mode (S14–19, SM1–9) | Browser query, folder filters and palette; named sidebar regressions; Rust indexed search tests (OCR/detection/text, Selection Mode intersection); native shortlist create/save/restart/undo/redo/finish/archive/restore | **native-curation-and-search:** search known content/metadata and filename fixtures, combine rating/visibility, edit/save/refresh, close/clear restore scope, use Search in a captured source and assert shortlist membership unchanged; include zero matches and missing index |
| RAW previews and Develop (S24–25, S44) | Rust decoder/thumbnail/orientation tests, Develop component and recipe tests, Loupe RAF tests; standalone Develop drags, toolbar and zoom synthetic-preview checks; no automatic GFX sensor/physical-color signoff implied | **native-raw-develop-export:** open known GFX RAF (including rotated EXIF), JPEG, PNG and a supported PDF; compare upright previews and RAW decoder routes; exposure/levels/curves/WB/crop/rotation, undo/redo and recipes survive reopen; distinguish 100% preview from full sensor pixels |
| Output integrity (C03, S41–42) | Export golden compatibility contract, Rust scoped-original copy/checksum/collision and Develop tests, browser file-export preflight/partial retry and explicit preview-based PDF/PNG proof | **native-raw-develop-export:** choose a disposable external-volume folder with the actual macOS picker, copy selected known originals using source-session/date tokens, verify byte hashes, exact output paths, collision refusal, source remains untouched, and receipt/retry; separately output a known crop in supported full-resolution JPEG and RGB16 TIFF, social size; verify actual dimensions/bit depth/ICC, naming/collision handling, explicit output paths, failure recovery and identical original hash; no external publication |
| Physical inspection and controls (S02–03, S20, S30, S44) | Browser zoom and pointer synthesis, native packaged hit-testing, named grid deep zoom/hover regressions | **native-physical-input:** actual mouse wheel, physical trackpad pinch/pan, Fit/100%, macOS Control-click, keyboard focus/Escape, edit while magnified, optional physical TimeBuzzer if shipped/enabled; verify no unintended curation edit. Hardware not available = pending, not passed |
| Today, Clipboard, voice and media (M09, S39–40, S47) | Browser Today full media, filters/calendar, cloud fixture downloads, Picks/playlist, voice mock, deletion safety; standalone Recent titles, Clipboard control and component tests; Rust clipboard/publishing coverage | **native-today-clipboard-cloud:** use generated media/test-only cloud account, clip and image import, clipboard start/stop/count/reopen (no unintended capture), native voice permissions and EN/RU failure/stop, actual iCloud placeholder/download/cancel, video playback; verify denied permissions and offline state are explicit. No upload/share with real people |
| CLI/MCP/GUI consistency, permissions and durable undo (C01–07, M01–11, U01–03, S48) | Rust CLI dispatch and MCP auth/binding/token/transport/tool tests; database and export compatibility; live native recovery-disconnect restores view and history after real MCP EOF | **native-cli-mcp-parity:** with test DB and private socket only, import, search, rate/decision, export and undo from all three surfaces; compare IDs/rows/results and journal, restart persistence; exercise viewer/curator denial and malformed inputs; confirm no implicit remote exposure. The existing Develop MCP script needs a separately running isolated app and is not launched by this gate |
| Responsiveness and large libraries (S44) | Grid virtualized/zoom/prefetch unit contracts, browser 250-image selection capture and narrow layouts, named regression tests | **native-large-library:** use generated, fixture-only large library with mixed RAW/JPEG; rapid scroll/zoom/selection/filter, reverse scroll and inspect hover, record load time/peak RSS vs prior candidate on same hardware; verify stable target IDs and no crash, hang or runaway activity. Do not claim a throughput target unless defined and measured |
| Install/upgrade/release recovery (S45, C07) | PR CI compiles production WKWebView smoke, package-restart assertions; release preflight checks Rust/JS, security/license, site/type tests, compatibility golden files and production frontend build | **signed-release-install-update:** signed/notarized candidate DMG on a disposable clean macOS account; validate actual artifact checksum and Gatekeeper/signature, first run, update from previous supported release using a copy of fixture catalog and recipes, relaunch, rollback/restore verification, updater/Homebrew if applicable. Publication remains the release owner's separate decision |

For supported optional modes (e.g. actual physical TimeBuzzer or real iCloud),
a required manual check cannot be marked passed based on a simulator. If the
mode is not included in the release, state its exact exclusion and how the
remaining required workflow was tested; do not claim excluded functionality as
verified. If a necessary environment/fixture cannot be provisioned, leave the
check pending and report the blocker.

## Run the full gate

On a **dedicated disposable, logged-in macOS QA account** with no user's
production Cull library and no personal content on screen:

1. Check out the exact committed candidate in a fresh worktree, use the pinned
   toolchain (see [toolchain](toolchain.md)), install locked dependencies with
   `npm ci` and `npm --prefix site ci`. Provision the pinned browser client
   (Playwright 1.55.0 in a Python environment, Chrome) and Rust audit tools as in
   the signed workflow. Use this checkout's own Cargo target, not a shared
   active build. Do not run native smoke on the user's working desktop.
2. Run the qualification; evidence is written to a new directory outside the
   checkout. A browser screenshot/log is synthetic mock evidence. The native
   runner may capture the disposable desktop on failure.

   ```bash
   npm run test:major-update -- plan
   npm run test:major-update -- run --isolated-mac \
     --browser "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
     --out "$HOME/cull-qa-major-$(date +%Y%m%d-%H%M%S)"
   ```

   The runner always uses release preflight, issue checks, site checks/tests/build,
   **all** browser smoke steps and eight standalone browser fixtures
   (Develop drags/toolbar/zoom, photo targeting, Recent titles, Clipboard control, scoped file export, and preview proof composition), plus packaged
   native interaction/selection/recovery smoke. It starts its own strict
   loopback mock server, clears inherited test-filter/dry-run/skip-build/profile
   overrides and records command exit status and log hash. It does not publish,
   sign, change a real catalog, or install an app. One failed or missing step blocks
   qualification. Known baseline browser failures (S03, S10b, S27c) are blockers,
   not waivers or passes. The Clipboard control fixture is required when the
   January UI bundle lands; the gate intentionally fails if it is absent. Run failed candidates in a new directory after fixes; do not
   overwrite old evidence.

3. The `run` phase can pass only the automated checks. All eight manual rows
   in `manual.json` start as **pending**, regardless of automated result.
   Obtain the signed non-publishing RC artifact through the existing canary
   workflow. Record its **exact SHA-256** (e.g. `shasum -a 256 Cull.dmg`).
   Perform the matrix's manual workflows on that same candidate using disposable
   catalogs and fixtures. Keep screenshots, logs and before/after hashes in
   the evidence directory. Every row needs a named reviewer, ISO-8601 timestamp
   with timezone, concrete observations, a relative evidence filename and its
   SHA-256, matching signed candidate artifact SHA-256, and affirmative fixture
   isolation. Use multiple reports within a single local receipt file when a
   row has several parts: describe the steps and refer to supporting files.
   Do not include real photos, API tokens, production catalog contents or
   personal screen captures. A missing, failed, or blocked row remains
   pending/failed; record the reason instead of inventing proof.

4. Verify the record from the same clean candidate checkout:

   ```bash
   npm run test:major-update -- verify --out "$HOME/cull-qa-major-YYYYMMDD-HHMMSS"
   ```

   Missing steps, failed steps, stale SHA/version, changed/missing evidence,
   mismatched artifact digest, or incomplete manual checks are rejected.
   `ready-for-release-review` means the record is complete; it is **not**
   certification of reviewer claims, proof of signature validity by itself,
   or authorization to publish. The release owner reviews the underlying
   evidence and existing signed-release gates before proceeding. This local
   qualification deliberately does not bypass or alter the CI publication
   workflow.

The unit contract for the orchestrator itself runs without launching applications:

```bash
npm run test:major-update-contract
```

## Current gaps

The ordinary PR/main CI has no full browser smoke or standalone Develop suite;
signed release CI invokes browser smoke only for the existing path classifier.
The major-update procedure closes that breadth gap without asserting physical
coverage that does not exist. Explicit native integration and signed RC
receipts are still required for the manual rows. In particular, as of the
matrix audit the production-native CI smoke covers two seeded PNGs and a
separate recovery fixture, not a representative GFX RAW and iCloud library.
