# Review photographs with Cull’s local MCP tools

Connect to the desktop socket and run `tools/list` first. The desktop tools below operate on the open catalog. Use the returned input schemas for exact arguments. A client with socket access can change the catalog. Show proposed changes and get the user's agreement before sending a confirmation.

## Make a shortlist

Ask for a preview with a collection ID from the catalog, or explicitly use the entire library.

```json
{"name":"preview_photo_selection","arguments":{"scope":"library","preset":"balanced","min_focus":100,"min_exposure":0.5,"limit":12,"one_per_group":true}}
```

Check the returned thresholds, reasons, uncertainty, missing measurements and stable image IDs. Focus is a detail measurement. Motion blur can be intentional. The motion preset skips the focus threshold by default. The rated preset relies on stars. Grouping depends on existing group data. A preview uses stored measurements and leaves files and decisions alone.

After approval, call `apply_photo_selection` with the returned `criteria` and `preview_token`, a new `name`, and `confirm: true`. Inspect the resulting `collection_id` with `show_collection`. Replaying an unchanged request returns the same collection. If the shortlist or destination changed, review a fresh preview.

To append to an existing collection, call `preview_event_selection` with the event-v1 preset. Replace all example IDs with actual IDs.

```json
{"name":"preview_event_selection","arguments":{"preset":"event-v1","image_ids":["a","b","c"],"collection_id":"destination","min_stars":2,"min_exposure":0.5,"min_focus":100,"group_cap":1,"intentional_blur_ids":["c"]}}
```

Review `ranked_ids`, `selected_ids` and individual reasons. Pass the returned `request` and `preview_token` to `save_event_selection` with confirmation. Check `added`. Existing members are retained. Neither workflow overwrites ratings or rejects unselected images.

## Check the target

- Use `search_library_filenames` with `scope` and `filename` to locate candidate IDs.
- With Compare open, call `compare_panes` without arguments. Send the returned left and right IDs with the desired active ID. Refresh state if either pane changed.
- `inspect_burst_eyes` accepts distinct frames with normalized eye points and blink evidence. Review uncertain frames manually.

## Edit and export

Use `show_image` followed by `develop_photo` with action open and the same image_id. Poll state until ready. Preserve the complete serialized recipe, including curves, crop, angle, masks, Heal and LUT data. Send action apply with the updated recipe, current revision and confirmation. Re-read state after a change. Linear negative conversion depends on Apple RAW support. For export supply the current revision, confirmation, format and a filename stem without a path. Check path and dimensions in the receipt.

Use `capture_one_session` with a path to preview counts, warnings and excluded trash. Repeat with the returned token and confirmation to import. Inspect `capture_one_versions` by collection and image_id. Use the saved draft in `export_capture_one_draft` with format, name and confirmation. Use a fresh name for each output.

## Present and recover

- Inspect a numbered page with `pdf_page`. Navigate an open PDF with `loupe_pdf_page` using its image_id. Query `preview_display` before changing freeze, blanking or review mode.
- Query `video_captions` state on the open Today player. Use the current revision and confirmation for load, hide, show or remove. Load takes WebVTT text. Check the returned mode and cue count.
- Use `recovery_folders` and `preview_folder_recovery` with from, folder, to and destination. Review the verified subset. In the same session pass the plan and confirmation to `apply_folder_recovery`. Keep the record_id for confirmed `undo_folder_recovery`. Recovery changes catalog links only. Stop on conflicts and recheck paths.
