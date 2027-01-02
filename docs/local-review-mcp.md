# Review photographs with Cull’s local MCP tools

Connect to the desktop socket and run `tools/list` first. The desktop tools below operate on the open catalog. Use the returned input schemas for exact arguments. A client with socket access can change the catalog. Show proposed changes and get the user's agreement before sending a confirmation.

## Review a burst before making picks

In Grid, select 1–100 still photos and choose **First pass** in the status bar. With no selection, the review uses the loaded grid if it fits the limit. Include burst peers in the selection. **Analyze missing** measures quality. The review uses existing similarity groups and leaves ungrouped or ambiguous frames for you.

Warnings leave the first pass unchanged until you act. Protect an intentional blur with **Mark keeper**, or compare a warning with the sharpest measured peer. Use **P** and **N** to move, **K** to keep, **D** to set aside, and **⌘Z** to undo the last change. Double-click to inspect a detail, unlink to align, then relink. RAW comparisons use the available preview. Pair views persist locally. **Reset pair** affects only the open comparison.

**Deferred** lets you restore one frame or all deferred frames in scope. These marks live in the catalog separately from stars and accept/reject decisions. **Preset selection** previews Event v1 before appending picks to a manual collection. It leaves keepers and deferred frames for review. The separate shortlist presets also skip deferred frames.

The local MCP equivalent uses explicit image IDs in a fixed order. Replace example IDs with catalog IDs and use the exact preview token returned by the first call.

```json
{"name":"preview_first_pass","arguments":{"image_ids":["a","b","c"]}}
```

Check each frame’s warning, protection, sharpest peer and current choice. Only pending warnings can be deferred. For example, if b is flagged and the user wants it set aside, send the following request.

```json
{"name":"update_first_pass","arguments":{"scope":{"image_ids":["a","b","c"]},"changes":{"b":"deferred"},"preview_token":"TOKEN","confirm":true}}
```

The response includes the updated preview. Use its token for the next change. Choices are `keeper`, `deferred`, `restored` (from deferred), `pending` (clear), and `undo` (one level per image). To restore all, map every deferred ID in scope to `restored`. Refresh after a conflict. Preview the event selection again after changing marks.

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

## Present

- Inspect a numbered page with `pdf_page`. Navigate an open PDF with `loupe_pdf_page` using its image_id. Query `preview_display` before changing freeze, blanking or review mode.
- Query `video_captions` state on the open Today player. Use the current revision and confirmation for load, hide, show or remove. Load takes WebVTT text. Check the returned mode and cue count.

## Reconnect a moved folder

Call `recovery_folders` with `{}` over the local desktop socket. Choose an online remembered folder marked `can_receive`. Use source IDs and relative folders. An empty string selects the root.

```json
{"name":"preview_folder_recovery","arguments":{"from":"OLD_ID","folder":"shoot","to":"NEW_ID","destination":"archive/shoot"}}
```

Show the user the `verified`, `conflict` and `missing` file IDs. Only verified links can change. If the plan is null, stop. Review conflicts and confirm the exact subset with the user before applying. Use the same connection within five minutes. A new preview replaces the previous plan.

```json
{"name":"apply_folder_recovery","arguments":{"plan":"PLAN","confirm":true}}
```

Save the returned `record_id` and check `reconnected`. Recovery updates catalog links only. If the connection drops before you receive a reply, check Action History and the current mappings before trying again. A commit can finish after a disconnect. The desktop refresh is best effort.

After explicit confirmation, undo the matching latest action. If another action intervened, stop and review History.

```json
{"name":"undo_folder_recovery","arguments":{"record_id":"RECORD_ID","confirm":true}}
```
