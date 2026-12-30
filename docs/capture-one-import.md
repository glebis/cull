# Capture One Session import

## File menu

Choose **File → Import Capture One Session…** and select a .cosessiondb or standard Session folder. Preview shows supported originals, rated files and settings, with separate Trash and Output counts. A Capture folder containing CaptureOne settings can be selected on its own. Session discovery uses the filesystem. Custom album membership, external references, other folders, Catalog and EIP are outside this importer. It does not open the proprietary database.

Cancel before confirmation leaves the library unchanged. Import collection adds references in the current Cull database as one manual collection keyed to the source folder, preserving original locations. Only new assets get unambiguous positive star ratings from the applied settings in .cos. Matching existing paths and content keep their Cull ratings. Aliases with duplicate content, moved or missing references and changed preview inputs can require manual review. Do not edit the source while importing. If the collection is renamed, reopening the same folder still targets its ID. Reimport is additive, never a mirror or deletion.

No Python, ExifTool or shell helper runs inside the app. The native importer stores links to settings and masks, with camera previews for RAF using the existing Cull decoder. Image dimensions may reflect the embedded JPEG where the decoder has no sensor dimensions. Trash is excluded. Keep native files and verified exports for any irreplaceable looks.

## Comparing RAF versions in Grid

Select a RAF in the imported collection and choose **Compare versions**. Reimport older collections once to index the sidecars. Original is the camera-WB LibRaw render without the imported recipe. The middle pane shows a JPEG from the Session's Output, limited to 96 MiB and 120 MP. The importer requires an unambiguous single variant, a process history record, an enumerated relative Output path and matching modification time. It checks the stored content hash on display. A historical render can predate today's settings. Missing or ambiguous references stay unavailable.

Cull Develop approximates exposure, RGB endpoints, curve knots, elliptic vignette and unrotated original-aspect crop. Crop uses center and size and stays inside the active frame. Other profiles, midtone and optical corrections remain in Capture One. **Save draft** writes only to this image and collection under `c1.draft`. Reimport refreshes `c1.versions` without replacing the draft. **Reset to import** uses the snapshot. **Revert** restores the last saved state. Legacy drafts show a review notice because the base transfer and active area changed. They remain unchanged on disk until explicitly saved.

### Match Capture One

Choose an export in the middle pane. **Match Capture One** previews a proposal. **Show before** compares it with your working draft. **Cancel** or Escape leaves the draft intact. **Apply match** accepts the proposal for editing. Use ⌘Z and ⇧⌘Z to undo and redo the match before changing another setting. Only **Save draft** writes to the library. Every match is bound to the exact relative path and digest of the selected reference. A draft can be adjusted when the JPEG is offline.

Exposure uses six upper percentiles of encoded sRGB luma from the cropped RAF preview and selected JPEG at up to 240 px on the long side. A new exposure can replace the imported RGB levels and master curve while keeping crop and vignette. Search stays within ±1.5 EV of the imported value and within ±4 EV overall. An already close match can keep existing tonal settings. Strong differences in framing, aspect, dynamic range or missing samples can prevent a match. There is no automatic match on import.

**Curve** offers Linear, the imported curve when present, and Matched when fitting improves the preview. Cull estimates a monotonic 17-point RGB curve from luma percentiles before vignette, with black and white pinned, bounded slopes and limited displacement. It checks the result after vignette on reserved spatial blocks. The selected curve is stored as ordinary RGB points, used at full precision on export. Saving a linear or imported curve discards the inactive match on close. Run Match again to recreate it.

The color proposal fits two small regularized corrections to the R−G and B−G axes, conditioned on luma. It holds encoded luma constant before clipping, limits the size of the color change and reduces the effect near black and white. It must reduce chroma error on spatial blocks held out from the color fit. These blocks are in the same photograph. Exposure still sees the entire preview. **Color** blends this estimate from 0 to 100%. The recipe stores coefficients, without copying reference pixels to the master. This is a match to a JPEG and does not recover the camera profile or the proprietary processing.

### Protect highlights

**Protect highlights** is on by default for new Session drafts. Earlier saved drafts retain their renderer until you change the checkbox. Review the appearance and choose **Save draft** to keep the change. **Reset to import** starts with the latest default.

The protected path turns off LibRaw auto-brightening. It samples each RGB channel on the uncropped active area, uses the highest 99th percentile as reference white, and limits the gain to four stops. It applies the exposure before easing bright values toward white. Lowering exposure can reveal variation that used to clip during RAW processing. It cannot restore information already clipped at capture.

### Local retouch

The supported experimental subset requires a single retouch subject, a compatible unrotated 11,648 × 8,736 active area, a sibling .comask (XCon v3), and UUIDs and bounds from .cos. The parser reads 64 px spatial anchors and uniform fills and interpolates a soft region. The sampled fields are approximate. They do not reconstruct every pixel of a Capture One mask. The source fingerprint includes both .cos and .comask. The sampled mask is an import-time snapshot. External edits require reimport to update that snapshot. Unsupported data is skipped during import. If an already saved mask is unavailable, export requires explicitly removing it or restoring its source.

**Show mask** and **Inspect area** are inspection aids. Check the edges before enabling a local effect. Teeth has separate desaturation and brightness. New teeth adjustments set `protectLips` and attenuate red and magenta edges within the sampled mask. The overlay includes the protection. Yellow areas receive more of the requested desaturation. This color heuristic can miss unusual lighting. Earlier drafts without the flag keep their original response. **Protect lips** upgrades an older teeth adjustment. Turning the adjustment off preserves its settings and manual corrections for later use. Skin evenness changes a low-frequency light field with a limited shift, preserving fine detail. The amount and opacity start from the imported settings once enabled. Cull implements its own operations. Blemish removal, contouring and other unrecognized settings remain in Capture One. Keep a verified independent Capture One master when exact appearance matters.

Open **Retouch** in the comparison header to refine a supported mask with **Subtract** and **Restore**, paint local exposure or repair a spot with **Heal**. **Apply** changes the working draft. **Save draft** persists it in this Cull library. The standalone Develop editor has its own recipe. See [Retouch in Develop](develop-retouch.md) for gestures, storage, and limits.

### Export a new copy

**Export copy…** renders the working draft, including unsaved edits. Close the match proposal first. Choose a new name, TIFF16 or JPEG quality 70–100, and a destination. The native picker can be cancelled. A file already present is never replaced. Export verifies the imported RAF's hash, renders at source size and writes a temporary file in the chosen folder before exclusive publication. Missing or unsupported edits fail the operation. Export does not save the draft.

The macOS path uses LibRaw camera WB, sRGB primaries and the sRGB transfer, 16-bit RGB, then manual Heal and brushed exposure on the source, crop, linear exposure, master levels/curve, crop-relative vignette, color match and local effects. The GFX100 11,662 × 8,752 LibRaw frame is normalized to its 11,648 × 8,736 active area before crop. This is independent of lens distortion. Both outputs embed the system sRGB ICC. TIFF is uncompressed RGB16 and JPEG is RGB8 before compression. Source EXIF, GPS, masks and sidecars are not copied. The 1,600 px preview uses a reduced RGB16 base in protected mode and an 8-bit PNG base for old recipes. Resampling and quantization can differ from a scaled master. A preview is never upscaled for export.

### Private QA

1. Hash the copied Session and use a separate QA library. Run `npm test -- src/lib/capture-match.test.ts src/lib/capture-finish.test.ts src/lib/capture-draft.test.ts` and `npm run check`. From src-tauri run `cargo test --lib commands::capture`. Optional ignored tests use `CULL_OCTOBER` for the private fixture. `capture_october_render_inputs` also needs a new, private `CULL_STUDY_DEST` outside the Session.
2. Import through **File**. Compare RAFs with no JPEG, a single JPEG and several linked exports. Only loaded references should enable matching. Confirm the selected export on reopen and after reimport. No draft should be written automatically.
3. Preview a match, compare before, cancel, repeat and apply. Check undo, redo, exposure, zero color mix, full color mix, levels, curve, crop and vignette. Verify that color alone improves held-out chroma on the same exposure. Record failures individually.
4. Check retouch on a duplicate with a paired mask. Inspect the mask, compare local controls, toggle the crop and verify a saved draft on reopen. Confirm no change at zero opacity and no overlay in exports. Use synthetic copies for corrupt IDs, truncated data and missing masks.
5. Check disk space before export. Cancel once, then export an uncropped TIFF16 and JPEG from the same draft. Independently inspect dimensions, profile, actual sample levels, framing and small aligned samples. Verify a cropped copy, a destination collision and unchanged source hashes. Count duplicate references only once per original in any generalization claim.
6. In a private QA directory on macOS, set `CULL_TEST_TIFF`, `CULL_TEST_JPEG` and `CULL_TEST_QUALITY` to a matching exported pair and run `cargo test --locked --lib capture_export_pair -- --ignored`. This lossless-to-lossy check re-encodes the RGB16 raster and checks the whole JPEG digest. A successful comparison isolates compression differences. Verify ICC, dimensions, and the actual image appearance independently.

## Standalone inspection and new database utility

Run from the repository root with Python 3.10+ and ExifTool on locally available files. The script uses the checkout's consolidated Cull SQLite schema. It does not start either application. Start with inspection, then give a **new** database path in a separate private directory.

```sh
python3 scripts/capture_one.py "/path/Shoot/Shoot.cosessiondb"
python3 scripts/capture_one.py "/path/Shoot" --new-db "/path/isolated/cull.db"
python3 -B scripts/test_capture_one.py
```

Tests use Pillow for tiny synthetic rasters. JSON goes to stdout and contains local paths. The database references media in place. Keep the source and settings intact. Do not replace your current database. The script creates a session, collection membership, image and media rows, global stars and capture_one provenance in image_metadata. It leaves native migration history unset for Cull to initialize. No thumbnail, decode, native UI or existing-library merge is implied. On the Mac mini, use a disposable copy and check native initialization through the project's headless command before GUI testing.

```sh
cull --db /path/isolated-copy/cull.db --app-data-dir /path/isolated-copy --json get_library_stats
```

## Boundaries

A .cosessiondb identifies the session directory. The importer does not query the proprietary database, so favorites, albums, external references and custom paths require separate review. Standard Capture and Selects are included recursively. Trash is inventoried separately. Use an ordinary photo folder as an alternative. Only RAF, JPEG, TIFF and PNG are supported. The preview cache is excluded. Raw dimensions use ExifTool RawImageCroppedSize. Not all cameras expose it. Sources should stay still throughout the operation. Linked entries are skipped. Duplicate hard links are flagged, duplicate content aborts publication. A fresh database is published exclusively after checks.

The observed IMG/VAR/AL Basic_Rating field is mapped only when unambiguous. This XML mapping is empirical. Native settings, masks and adjustment names remain referenced, without conversion. Unreadable and competing settings are flagged. An XMP shared by same-stem photos does not supply either asset's rating. A Catalog (.cocatalog or .cocatalogdb) may own originals or reference them. EIP packages can carry a RAW and settings together. Both require separate handling and are excluded.

## Verified outputs

Only use --manifest with a trusted export record. Example structure with placeholders below. Paths must match the inventory exactly. Include one entry per existing render, including multiple outputs of a single variant if appropriate. A checksum verifies file identity. The association itself comes from the trusted record. Never derive it from a filename, order, thumbnail or timestamps alone.

```json
[{"original":"Capture/frame.RAF","variant_uuid":"UUID from the corresponding VAR/E","original_sha256":"hex from export record","output":"Output/frame-1.tif","output_sha256":"hex from export record"}]
```

A verified output remains a separate referenced image with its original path and variant ID in metadata. JPEG exports retain their actual JPEG quality. For irreplaceable looks export each variant separately from Capture One before subscription expiry, keeping original settings alongside independent high-quality masters. Test actual profile, framing and bit depth separately.

[Capture One session sidecars](https://support.captureone.com/hc/en-us/articles/360002862137-Session-sidecar-files-explained-What-s-inside-the-CaptureOne-folder) · [Exporting variants](https://support.captureone.com/hc/en-us/articles/360002629857-Exporting-variants) · [EIP overview](https://support.captureone.com/hc/en-us/articles/360002478617-Enhanced-Image-Package-EIP-overview)
