# Retouch in Develop

## Choose the right edit

- **Loupe → Develop → Retouch** edits the Develop recipe for the photo. **Apply** saves it locally when the original recipe is readable and local storage is available.
- **Capture One collection → Compare versions → Retouch** edits the Cull draft in this collection. Enable a supported **Teeth** or **Skin** layer to refine its sampled mask. After **Apply**, choose **Save draft** to retain the edit. The masks and settings in the source Session remain untouched.

These recipes are independent. Keep the RAF, complete Session, and verified Capture One exports. The optional imported layer is an approximation described in [Capture One Session import](capture-one-import.md). Cull does not translate Capture One spot repairs. Heal uses a source you choose on the same photo.

In **Compare versions**, the circular undo and redo buttons or ⌘Z and ⇧⌘Z step through up to 50 draft changes. One slider drag is one change. Match, retouch, highlight mode, reset and revert can all be undone while the comparison stays open. Save the draft again to keep any changes after undo. Reopening a photo starts a fresh history.

## Inspect the Develop preview

Develop opens at **Fit**. Choose **100%** for one rendered-preview pixel per CSS pixel, double-click (or press Z) to alternate between Fit and 100%, or step in and out with + and −. The percentage always refers to the current rendered preview, not the original RAW sensor (typical Develop previews have a 2048-pixel long edge).

Pinch or hold ⌘/Ctrl/⌥ while scrolling to zoom around the cursor; a line-mode mouse wheel also magnifies. Drag or use ordinary trackpad scrolling to pan at magnification. Zoom never changes the recipe, export bitmap or current photo. Press 0 to Fit. The crop, eyedropper and delivery tools fit the view for precise coordinates, restoring the preceding inspection afterward. Retouch has its own view and pan controls.

For full sensor detail, use the actual-pixel inspection in supported Capture One Session comparisons or view a full-resolution master. Develop preview magnification itself does not provide sensor-resolution detail.

## Restore contrast in bright teeth

In **Compare versions**, enable **Teeth** on a supported Session layer. Use **Inspect area** to compare the original, an associated Capture One export when available, and your draft. Set **Texture** above zero to separate bright enamel tones. The change follows the original mask, its opacity and your exclusions. It tapers off over warm edges and skips any overlap with the imported Skin mask. Set it back to zero for the original draft rendering.

This adjustment uses the RAF, with no pixels copied from a reference. A fully clipped source cannot recover texture. On a washed-out legacy draft, try the protected RAW rendering first. Inspect the exported TIFF at 100% for fine detail. The preview uses a smaller image.

## Check a master crop

In **Compare versions**, click an eye or a detail on any photo to request the same point through the export renderer, one active-area pixel per display pixel. You can also choose **Inspect area** and then **Actual pixels** for the imported mask area. Hide the mask before checking pixels. The ungraded RAF follows the draft framing for comparison. Toggle **Crop** off to see the untrimmed frame. The center JPEG may have less resolution or different lens correction. Check the **Scaled JPEG** hint. The original and the Cull master share the same crop. This uses the file in place, writes no export and keeps the existing preview visible while rendering. Editing or resizing returns to the quick preview. **Cancel view** dismisses the request while an already-started decode may finish in the background.

## Paint or subtract

Choose **Brush**. **Local exposure** gives you a new empty mask with a single exposure setting between −2 and +2 EV. Paint with **Add**. Use **Subtract** to erase part of the mask. Hold ⌥ to temporarily reverse the current action. Click once for a dab or drag for a continuous stroke. **Show mask** displays a red overlay. Turn it off to inspect the result. **Clear paint** clears this mask without removing repairs.

In a Session draft with a matched color grade, new or edited exposure strokes guard against channel reversals. Brightening a dark iris can otherwise drive a channel to black. The check compares the same repaired pixel before and after the stroke, ahead of the optional Teeth and Skin layers. Existing saved strokes keep their previous rendering until you edit that mask or its exposure.

With an imported layer, choose **Teeth** or **Skin** in the Mask menu. **Subtract** removes part of the effect. **Restore** brings the original sampled mask back under the brush. It cannot extend the sampled region. **Reset mask** restores the whole sampled mask. If a source carries both supported effects, they share the manual exclusions. Disabling the layer retains its settings.

## Repair a spot

Choose **Heal**. Drag from the blemish to clean texture, or use **Set source** or ⌥-click on the sample and then click the blemish. Keep both circles inside the original photo and far enough apart to avoid overlap. The circle with the cross marks the donor. Drag either pin to adjust it. **Size** sets the diameter as a percentage of the short side of the original. **Mix** controls the strength. To add another repair, start away from existing pins or select **New spot**. Select a repair to edit or delete it.

Heal samples the same source, matches the boundary tone and gradient, and feathers the edge. It does not generate content. Use a smaller radius near edges, glasses, lips or hair. Inspect the exported master for fine texture. Preview zoom magnifies a reduced render.

| Action | Shortcut |
| --- | --- |
| Brush or Heal | B or H |
| Hide or show mask | M |
| Brush or spot size | [ or ] |
| Zoom | Wheel, +, −, 0 to fit |
| Pan | Hold Space over the photo and drag |
| Undo or redo | ⌘Z or ⇧⌘Z |
| Remove selected repair | Delete |
| Abandon a drag or sample, then close without applying | Escape |
| Apply with the photo focused | Return |

**Before** hides the manual strokes, exclusions and repairs. Imported adjustments remain visible. **Cancel** discards the current Retouch session. Undo treats one continuous stroke or slider gesture as one change. The editor keeps up to 50 actions in memory. Applied masks and pins remain editable on reopen, while the history itself is temporary.

## Rendering and storage

For a LibRaw RAF, **RAW settings → Protect highlights** uses the high precision base in both preview and full export. A new RAW defaults to protection when using LibRaw. Existing recipes preserve their earlier appearance until you enable it. Core Image, film negative and JPEG do not use this setting.

The recipe holds normalized source coordinates, signed brush strokes, size, local EV and paired Heal pins with strength. It contains no donor pixels. Positions refer to the untrimmed source in standalone Develop and to the camera active area in Session comparison. A new crop may hide the donor without losing it. Changing renderer or lens correction can shift the image under these pins. Recheck alignment before export.

The full-resolution pass applies ordered repairs, then local exposure, before geometric transforms and grading. Session skin evenness uses the global grade before manual retouch for the light field, keeping untouched neighbors and donors stable. A later overlapping edit can intentionally affect a previous repair. Mask overlays and pins are display-only. The protected preview averages source samples before the display transform, so individual pixels may differ from a scaled master.

Each mask supports up to 128 strokes and 4,096 sampled points with a work limit on long, wide paths. Each recipe accepts up to 48 repairs. Invalid or missing required mask data blocks export. Review and remove or restore the affected edit. Export a separate copy to an unused name. No changes are written to RAW, JPEG originals, .cos, .comask or XMP.
