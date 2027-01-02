# Repairing old orientation thumbnails before an upgrade

Cull now applies encoded EXIF orientation once at the decode boundary. Existing
thumbnail names were keyed by image ID, not by orientation-decoder version, so
old generated thumbnails and catalog dimensions can remain sideways after an
upgrade. This operator-only migration prepares a **separate offline clone**; it
does not run on app startup and does not change originals, decisions, or Develop
recipe storage.

## Preconditions

- Use a verified new Cull executable built from main (record its SHA-256).
- Stop the app; retain its complete recoverable profile backup, including the
  database, thumbnails, WebKit/LocalStorage recipes, and any separate stores.
- Prepare a separate closed catalog copy containing `cull.db` and `thumbnails/`.
  The utility refuses the installed profile and open databases. Preserve that
  input copy throughout; the output is **only catalog and thumbnails**, not a
  complete app profile.
- Mount accessible photo volumes at their existing catalog paths. Do not fetch
  unavailable/iCloud-dataless originals or alter recorded paths to force repair.

## Dry run and apply

```sh
python3 scripts/repair-orientation-cache.py --source /path/to/closed-copy \
  plan --plan /path/to/orientation-plan.json

python3 scripts/repair-orientation-cache.py --source /path/to/closed-copy \
  apply --plan /path/to/orientation-plan.json \
  --candidate /path/to/verified/Cull.app/Contents/MacOS/cull \
  --candidate-sha256 VERIFIED_BINARY_SHA256 \
  --output /path/to/new-repaired-copy
```

The plan reads at most 1 MiB from each online JPEG or Fuji RAF embedded JPEG.
It reports the total catalog image count, the library-member image count and
explicit out-of-scope counts for images with no file rows or only non-library
file rows. Those out-of-scope images are not probed or changed. Every catalog
image is accounted for in the report. It skips normal EXIF orientation and defers unsupported/missing/dataless,
changed-size or malformed files. It does not decode or modify source files.

Apply revalidates the plan and uses the new app's existing headless `import_files`
command in a new disposable stage. For each planned image, the imported SHA-256,
file size, oriented dimensions and all four generated thumbnail sizes must match
expectations before replacement in the output clone. Only derived dimensions
and aspect/orientation fields of the corresponding catalog image may change; all
other catalog contents and ID-based associations remain intact. The original
input tree is never overwritten. An interrupted or failed output with no complete
receipt is not eligible for installation. A completed receipt also reports
`all_requested_verified`; a false value exits unsuccessfully and requires review.
Offline deferred items retain their exact prior cached files. On remount, run a
fresh plan against the latest repaired copy; deterministic identical caches are
reported `already_current` without rewriting them.

Supported here: JPEG and Fuji RAF embedded JPEG EXIF orientations 2–8. Other RAW
container types and malformed headers are not guessed. This explicit utility is
not a general-purpose automatic cache eviction policy.

## Verify and roll back

- Compare catalog integrity, counts, selections, collection memberships and
  unaffected cache hashes. Check a sample of corrected portraits at all four
  sizes and in Grid, Loupe and Develop, including a saved geometry/exposure edit
  and an offline cached image. Recipe bytes are not changed by this migration;
  verify old/new rendered appearance separately before any rollout.
- Do not install an unsigned QA build or replace the live database/cache until
  the build, repaired copy and preserved recipe profile have separately passed
  upgrade verification. Use the complete backup as rollback; preserve the
  previous app and input clone until post-install validation completes.
- Unit checks: `python3 scripts/repair-orientation-cache.test.py`. The native
  integration gate is an old-build warmed asymmetric EXIF-6/8 JPEG/RAF fixture,
  upright controls, one offline source, all four sizes, exact candidate CLI,
  byte-for-byte unchanged unaffected caches/catalog fields, repeat and remount.
