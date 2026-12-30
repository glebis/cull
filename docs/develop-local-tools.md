# Local Develop and Capture One tools

Use Cull's existing `--mcp-stdio` connection to the desktop library. This surface requires the main editor WebView. The nine tools are absent from the HTTP and plugin routers, including for administrators. They do not install another service or open a port. The desktop audit records the tool and outcome, omitting these arguments. A local client still receives private file names, paths and editing decisions. Only connect a client you trust with that data.

## Two independent recipes

| Workflow | Inspect | Edit | Deliver |
| --- | --- | --- | --- |
| Standalone Develop | `get_develop_recipe` | `apply_develop_edits`, `undo_develop_edit` | `export_develop_batch` |
| Session comparison | `get_capture_one_draft` | `apply_capture_one_edits` | `export_saved_capture_one_draft` |

Pass the exact `image_id` from the catalog. Filenames and the current selection are never substituted. The tools check the original against its registered size and content hash. Use local RAF or JPEG files up to 256 MiB. RAW support must be enabled for RAF editing. Develop recipes follow the editor's content key. Byte-identical copies use that same grade. Session drafts belong to an exact pair of `collection_id` and `image_id`. Standalone edits never rewrite a Session draft. No edit writes to a source file, XMP, proprietary settings or a Capture One database.

1. Read the current state and copy its opaque `revision`.
2. Pass that revision, a typed `patch` and `commit: false` for a validation pass. The returned recipe shows the proposed settings. This operation does not render a preview file.
3. Send the same patch and revision with `commit: true`. Keep the new revision. Leave Develop, Retouch or Compare versions before editing or exporting through tools.
4. Read again after a stale revision, disconnect or unexpected error. Check existing outputs before repeating a delivery. A new filename is required for each retry.

Only the last standalone tool edit is reversible with `undo_develop_edit`. Send the current revision and exact image ID. A second call with the returned revision redoes it. The guard rejects mismatched state. For a Session draft, retain the previous settings and apply a reviewed inverse patch if needed. A saved UI draft has the same revision checks. In-window history is separate.

## Standalone example

Call `get_develop_recipe` with `{"image_id":"IMAGE_ID"}` first. The response includes accepted look IDs, adjustment ranges and preset canvases. It gives the custom LUT name and size without returning the LUT.

```json
{
  "image_id": "IMAGE_ID",
  "revision": "REVISION_FROM_GET",
  "commit": false,
  "patch": {
    "angle": -1.2,
    "turns": 1,
    "crop": [5, 7, 5, 7],
    "crop_aspect": 0.75,
    "exposure_ev": -0.25,
    "protect_highlights": true,
    "fuji_look": "as_shot",
    "levels": [
      {"channel":"red","black":2,"white":250,"mid":0,"output_black":0,"output_white":255}
    ],
    "curves": [
      {"channel":"luma","points":[[0,0],[64,61],[160,165],[255,255]]}
    ]
  }
}
```

- Angles are absolute degrees from −45 to 45. `turns` is the absolute clockwise quarter-turn count from 0 to 3. With turns alone, the existing trims rotate with the image. With explicit trims, supply percentages in left, top, right, bottom order in the new orientation. The remaining span on each axis must be at least 5%. The optional `crop_aspect` is width divided by height. The renderer fits this ratio inside the supplied bounds, centered on the same point. Check the remaining 5% minimum on both axes after fitting. A positive ratio appears in the crop tool even for custom sizes. Supplying a crop without a ratio, or with zero, unlocks it. Turning an existing crop keeps its lock, including **Original**.
- Levels accept RGB, red, green and blue. Curves also accept luma. Use lowercase names, each channel once. Curve points span 0 to 255 with strictly increasing input and 2 to 32 points. An empty point list resets that channel.
- A Fuji look is Cull's interpretation. `as_shot` reads the film simulation identifier, not every camera setting. A display-space 3D LUT uses `cube` with `label` and inline `text`. Import a user-owned encoded sRGB cube of size 2 to 33 with unit domain. No URLs, arbitrary paths or F-Log conversion. A look and a user LUT replace each other. `amount` is available for adjustable LUTs.
- `negative` accepts `{"mode":"off"}`, `{"mode":"mono"}` or `{"mode":"colour","base":[0.81,0.48,0.29]}`. For colour supply a real linear RGB sample of clean unexposed film, replacing these example numbers. Clear the Fuji look first. Inversion requires a supported linear Apple RAW decode. Unsupported files fail without storing a negative. A JPEG source can only export JPEG.
- A `retouch` patch may supply `ev` and replace either `strokes` or `heals`. Omitted lists persist. Empty lists clear the respective component. A stroke is `{"add":true,"radius":48,"points":[[21680,18200],[21840,18310]]}`. Set `add` to false to subtract. A repair is `{"from":[18300,21100],"to":[19700,21050],"radius":58,"mix":65}`. Coordinates span 0 to 65535 in the uncropped source, radius spans 8 to 1000 in ten-thousandths of its short edge and mix spans 1 to 100. Check the actual source visually before choosing coordinates. See [local retouch](develop-retouch.md).

## Full-size and resized output

Call `export_develop_batch` with one to eight outputs. Use the saved revision. This freezes one grade in the editor and sends the output loop to the native renderer, including when the window is hidden. All files are new copies in one real subdirectory of Downloads. The batch checks existing names before starting. Individual writes publish complete files exclusively. If a later render fails, the error contains the earlier receipts. A batch does not roll back published files.

```json
{
  "image_id": "IMAGE_ID",
  "revision": "REVISION_AFTER_EDIT",
  "renderer": "compat",
  "folder": "Proofs",
  "outputs": [
    {"name":"Master","preset":"full","format":"tif"},
    {"name":"Review","preset":"full","format":"jpg","quality":98},
    {"name":"Portrait","preset":"portrait34","placement":"fill","position":[50,37],"format":"jpg","quality":94},
    {"name":"Print","preset":"a4","landscape":true,"format":"tif"}
  ]
}
```

Use `compat` for the existing LibRaw route, `apple` for supported Apple RAW files and `jpeg` for JPEG sources. Only `apple` accepts the lens correction request. A request is not evidence of support in a particular file. Output is embedded sRGB RGB16 TIFF or 8-bit JPEG at quality 70 to 100, default 95. Full size follows each decoder and applied geometry. Named canvases are `portrait34`, `portrait45`, `square`, `story`, `linkedin`, `youtube`, `a4` and `a3`. The default fits with padding. Fill crops intentionally. Position is two percentages. Set `upscale` explicitly to allow enlargement. Print dimensions are independent of social presets.

## Session import and comparison

1. Call `preview_capture_one_session` with the absolute local Session `path`, either its root or its `.cosessiondb`. Inspect counts and warnings. The importer reads referenced files and supported sidecars. Catalogs and EIP are unsupported.
2. Call `import_capture_one_session` with exactly that path and the returned `token`. This adds references to the current library and leaves Trash out. Existing ratings win. A changed scan requires review. The `collection` field is the new collection ID.
3. Pass `collection_id` to `list_collection_images` and identify the exact RAF. Read `get_capture_one_draft` with both IDs. Inspect linked JPEGs, skipped adjustments, the saved state and any available mask rectangles. A camera preview is never substituted for a missing Capture One export.
4. Use `apply_capture_one_edits` with both IDs, the revision, commit flag and patch. Supported fields include exposure, crop, vignette, protected highlights, input black and white, composite curve, existing color-match mix, local exposure and Heal. The layer may adjust supported Teeth desaturation, brightness and texture, Skin evenness, opacity and manual `cuts`. These are sampled masks and Cull adjustments. Original proprietary controls are not reconstructed.
5. Call `export_saved_capture_one_draft` with both IDs, the saved revision, a new `name` stem and `format` of `tif` or `jpg`. JPEG accepts `quality`. Outputs use the Session renderer and the Downloads root. This tool does not export through Capture One. It never commits an unsaved initial draft as a side effect.

An example patch for a verified Teeth mask is `{"layer":{"enabled":true,"texture":90}}`. Inspect the result at actual pixels. This setting was selected on one test portrait. It is not a universal default.

## Reproducible native test

Use a private test app and an empty disposable HOME. Keep the installed application and live catalog closed to this test. On the test Mac, supply the absolute path to the test executable as `QA_BINARY`. The test uses an existing Python environment with Pillow, makes its own small JPEG and requires a real desktop socket. It checks ICC, crop, orientation, LUT output, a partial failure, a repeated name and a changed source.

```sh
scratch=$(mktemp -d /private/tmp/ct.XXXXXX)
mkdir "$scratch/Downloads"
HOME="$scratch" CFFIXED_USER_HOME="$scratch" "$QA_BINARY" --tray &
test_pid=$!
# Wait for the private socket to appear before running the checks.
python3 tests/native/develop-mcp-smoke.py --home "$scratch" --binary "$QA_BINARY"
```

Verify the test PID and exit only that disposable instance after the run. Preserve the test record if needed. Do not point this smoke test at a production HOME.
