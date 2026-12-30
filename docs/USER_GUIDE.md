# Cull User Guide

Cull is a local-first desktop image viewer for reviewing, comparing, curating, searching, monitoring, and exporting AI-generated image sets. The app stores its library metadata in SQLite and never modifies original image files during normal viewing or curation.

## Install

Quickest path, with [Homebrew](https://brew.sh):

```bash
brew install --cask glebis/tap/cull
```

Or download the latest `.dmg` for your Mac from [GitHub Releases](https://github.com/glebis/cull/releases), open it, and drag **Cull** into **Applications**. Current releases are Developer ID signed, Apple-notarized, and stapled, so they should launch normally through macOS Gatekeeper.

## Install And Run From Source

Prerequisites:

- macOS
- Node.js 20+
- Rust stable

```bash
git clone https://github.com/glebis/cull.git
cd cull
npm install
npm run tauri dev
```

For a production build:

```bash
npm run tauri build
```

## Import Images

### Browse an SD card or external drive

Connected removable media appears under **Devices** at the top of the sidebar. Select a device, then a folder, to start reviewing directly from that location. Cull creates local thumbnails and remembers ratings, decisions, and collections, but does not copy, move, rename, trash, or delete the originals. Use the toolbar above the grid to switch between **Current folder** and **Including subfolders**; Cull remembers that choice for the device.

When a device is disconnected, Cull keeps the remembered review and cached previews. Reconnect the same volume to resume access to originals. Dropping a folder onto Cull also opens it in browse-in-place mode.

### Add files to the library

Use **File > Open File...** to import one or more images. A single imported image opens in Loupe; multiple imported images stay in the library grid.

Use **File > Open Folder...** to import a folder. Cull scans recursively and switches the active scope to that folder.

Supported import formats are JPEG, PNG, WebP, GIF, BMP, TIFF, and ICO. On macOS, Cull also decodes HEIC/HEIF, SVG, AVIF, JPEG XL, and PSD through ImageIO for thumbnails and analysis. RAW preview import supports CR2, CR3, NEF, ARW, DNG, ORF, RAF, and RW2 when the RAW module is enabled.

## Navigate Views

The tab bar keeps Grid, Loupe, Compare, and Export visible. **More** opens the other views. All view shortcuts still work.

| Shortcut | View | Purpose |
|---|---|---|
| `Cmd+1` | Grid | Browse many images quickly |
| `Cmd+2` | Loupe | Inspect one image with zoom and pan |
| `Cmd+3` | Compare | Review two images side by side |
| `Cmd+4` | Canvas | Arrange selected images spatially |
| `Cmd+5` | Lineage | Inspect generation runs and image relationships |
| `Cmd+6` | Embedding Explorer | Explore visual clusters and similarity |
| `Cmd+7` | Export | Build exports from selected images |
| `Cmd+8` | Speed Review | Compare image pairs quickly |

The same view shortcuts are used by the tab bar, keyboard handler, and native View menu.

## Command Palette

Use `Cmd+P` or **View > Command Palette...** to open the Command Palette in command-only mode. Use `Cmd+K` to open the broader palette that includes commands and destinations such as folders, collections, and smart collections. `Cmd+Shift+P` is also supported as a command-only shortcut for VS Code-style muscle memory.

Type to fuzzy-search the available commands. Non-matching rows are hidden while you search, rows show their category and shortcut, `ArrowUp` and `ArrowDown` move the selected row, and `Enter` runs the selected command. `Escape` closes the palette.

The palette keeps the last five commands launched through the palette at the top of the empty command list, matching standard command palette behavior in tools like VS Code and Obsidian.

- **Destinations**: jump to All Images, smart collections, manual collections, folders, sessions, the active session's canvases, and detected object classes. Selecting a destination clears conflicting scopes and reloads images, exactly like the sidebar.
- **Ranking**: pinned (favorited) results come first, then the best query match, then your most recent and most frequently used commands. Frequent commands rise over time.
- **Result actions**: right-click a row (or press `Shift+F10`) for Run, Favorite/Unfavorite, Set Hotkey…, Add Alias…, Remove from Recents, Copy Command ID, and Open in Settings. Aliases add your own search terms to a command.
- **Keyboard shortcuts**: run **View Keyboard Shortcuts** to browse every command's binding, search them, customize a hotkey (with conflict and reserved-key detection), or reset everything to defaults.
- **Workflows**: run **Save Workflow from Recent Commands** to capture your recent command sequence as a reusable workflow. Saved workflows appear in the palette as runnable, favoritable items; rename or delete them from the row context menu. Workflows validate each step's context before running and confirm destructive steps.
- **Library AI jobs**: run **Detect Objects in Library**, **Scan Library for Sensitive Content**, or **Describe Images in Library**. Each job processes only images still pending for the active model; results from another YOLO variant or vision model do not suppress the run. Configure the required models under **Settings → AI**.

## Settings And AI Setup

Settings has six tabs: **General**, **Appearance**, **AI**, **Agent Access**, **Privacy**, and **Plugins**. Settings deep links use the same tab IDs, for example `cull://settings#appearance`. Valid fragments are `general`, `appearance`, `ai`, `agent-access`, `privacy`, and `plugins`; an absent or unknown fragment opens General.

The **AI** tab is arranged provider-first:

1. Add and validate any cloud **Provider Credentials** you intend to use.
2. Check **Local Models**, choose the active YOLO variant, and follow the model setup guide when a model is not installed. YOLO and NudeNet weights are user-supplied and separately licensed; Cull does not download or license them for you.
3. Configure **Embedding Models** for similarity and embedding workflows.

The three Command-K library jobs use the active configuration and skip images already completed for that exact model. **Detect Objects in Library** uses the selected YOLO variant, **Scan Library for Sensitive Content** uses NudeNet, and **Describe Images in Library** uses the configured Ollama vision model. If a prerequisite is unavailable, open **Settings → AI** and complete its setup before retrying.

The **Agent Access** tab provides copyable Cull skill installation instructions for npx, Claude, Codex, and other agents, followed by the optional MCP connection and access-token controls. Cull copies installation text; it does not execute installers. Start with the skill and Cull's CLI when that is sufficient—MCP is not required. After installing the skill, begin a new agent turn or session if the current agent does not discover it immediately.

## Preview Display

Use **View > Preview Display** or `Cmd+Shift+D` to open a separate display window. The main Cull window remains the control surface while Preview Display shows the current focused image on another monitor or an iPad used as a macOS Sidecar display.

Use **View > Move Preview Display to Display...** and **View > Fullscreen Preview Display** for external monitor placement. Use **Freeze Preview Display** to hold the current image while navigating privately, and **Blank Preview Display** to hide the image without changing library data.

Use the Preview Display preset, field, and rail controls in the View menu to choose whether the external viewer sees only the image, review status, metadata, prompt/tags, or the RGB/luma histogram. Rail side, width, and text size are bounded so long prompt and tag text truncates instead of overlapping the image.

Use **View > Start Preview Display Web Stream** for a tokenized localhost preview URL. For an iPad or browser on the local network, use **View > Start Preview Display LAN Web Stream**. Cull copies the live URL; stop it with **View > Stop Preview Display Web Stream**. Treat the URL as a secret because anyone on the reachable network with the full URL can view the streamed preview.

More details and limitations are in [Preview Display](preview-display.md).

## Review And Curate

Use the grid or loupe to move through images and apply lightweight curation metadata:

| Shortcut | Action |
|---|---|
| `h`, `j`, `k`, `l` or arrow keys | Move focus |
| `Space` | Toggle selection |
| `s` then `1`-`5` | Set star rating |
| `0` | Clear rating |
| `a` | Accept |
| `x` | Reject |
| `u` | Mark undecided |
| `Backspace` | Move focused image to Trash |
| `Cmd+Z` | Undo supported library actions |
| `Cmd+Shift+Z` | Redo supported library actions |

Selection, ratings, and decisions are stored in the local Cull database. Originals are not rewritten.

Loupe also shows a compact RGB/luma histogram overlay for the focused image. When the luma edge bins indicate likely clipping, Cull labels clipped shadows and highlights directly in the overlay.

### Best Of Group

After generating similarity groups in the Embedding Explorer, run **Best of Group Ranking…** from the palette. Each group shows a suggested winner with an explainable breakdown — rating, decision, focus quality, and representativeness — and you can override the winner per group. Nothing is ever auto-deleted or auto-selected; the suggestion is advisory.

### Client Feedback

Client feedback is stored **separately** from your own curator ratings and decisions, so the two never overwrite each other:

- **Toggle Client Favorite** marks the focused image as a client pick.
- **Add Client Comment…** attaches a client note to the focused image.

Both are surfaced alongside curator data in the delivery CSV export.

## Collections

Collections let you group images without copying source files.

- Use **Start Selection** to shortlist a batch and finish it as a named collection, or **Add to Collection** from an image’s menu.
- Use the sidebar to browse collections.
- In Grid, open a collection and select the images to export. The Export view shows how many are selected; its sample preview cannot be exported.

## Clipboard Monitor

Clipboard Monitor is for reference-gathering sessions where images arrive through the macOS clipboard, for example from a browser, generator, or design tool.

- Open **Clipboard** at the bottom of the sidebar to start or stop capture. While running, the button shows how many images were captured. Choose **Capture settings** for capture folder, starting behavior, and publishing.
- Starting a monitor session creates a new collection named like `Clipboard 2026.05.30 14:35`, focuses the grid on that collection, and stores each changed clipboard image as a real file.
- Captures use the default `Clipboard Captures` folder inside Cull's app data folder unless you choose **Move Folder**.
- The sidebar shows the access status, active capture folder, collection name, and captured image count.
- Use **Publish** to publish the clipboard collection as a static reference set and copy the published URL when available.

Clipboard access is explicit. Stop the monitor when the reference-gathering session is finished.

## Static Publishing

Static publishing turns a collection into a local shareable site without changing the original source images.

- Use the static publishing controls from Export view for regular collections.
- Use **Publish** in Clipboard Monitor to publish the current clipboard collection directly.
- Published sites include a manifest, image assets, and agent instructions so a recipient or agent can inspect the reference set without opening the Cull database.

## Export Images

Use the Export view (`Cmd+7`) to prepare selected images or a collection for output. Three export workflows are also available directly from the command palette:

- **Export to Folder…** — export the current scope (selection, collection, folder, or whole library) to a destination folder with optional format conversion (`original`, `png`, `jpg`, `webp`) and a filename naming template. Templates support `{name}`, `{id}`, `{index}`, and `{index1}` tokens, or the preset keywords `original`, `id`, and `index`.
- **Export Contact Sheet…** — render a configurable grid montage (columns, cell size) of the current images to a PNG, with per-cell captions for filename, star rating, and dimensions.
- **Export Delivery List (CSV)…** — write a CSV of the current scope with separate columns for curator rating/decision and client favorite/comment, suitable for proof and final delivery lists.

The same folder export is available from the CLI slice:

```bash
cull --json export_images --collection_id <id> --output_dir ~/Desktop/export --format original
```

Export operations write new files to the chosen destination and do not rewrite your source images.

## Embeddings And Search

Cull supports local CLIP embeddings through ONNX Runtime. Local embeddings run on your machine and do not send images to an external service.

Run **Find Similar to Focused Image** from the palette (or right-click → Find Similar) to replace the current view with the images most visually similar to the focused one, ranked by embedding similarity.

Optional cloud embedding and generation providers require your own API key. Keys are stored in the OS keychain where supported. See [Privacy & Data Flow](PRIVACY.md) before enabling cloud features for sensitive images.

## Agent And MCP Workflows

Cull exposes an agent-friendly workflow surface through MCP-aligned commands and menu actions.

- Install the Cull skill from **Settings → Agent Access** to teach a compatible agent the workflow. npx, Claude, Codex, and generic-agent alternatives are available there.
- Prefer the CLI for straightforward local automation. MCP is optional and is useful when an agent needs a live tool connection.
- The tray menu includes window, Clipboard Monitor, MCP status, and quit actions.
- MCP tools can inspect library state, work with collections, and publish clipboard monitor collections when the server is enabled.
- The MCP HTTP server is disabled by default; enable it only when you need remote agent access.

Agent confirmations have a boundary. Cull can expose tools, but it cannot
guarantee that every agent runtime can surface or answer its own confirmation
prompts through those tools. This especially matters for subagents and
non-interactive CLI/MCP calls. For critical decisions such as file removal,
token revocation, audit-log pruning, or broad destructive batch operations,
confirm in the Cull UI, the MCP client, or your operator workflow before the
tool is invoked.

## CLI

Cull includes an MCP-aligned headless CLI slice for agent workflows:

```bash
cull --json get_library_stats
cull --json list_images --limit 20 --offset 0
cull --json import_folder --folder_path ~/renders
cull --json import_files --file_paths ~/renders/a.png,~/renders/b.png
cull --json export_images --collection_id <id> --output_dir ~/Desktop/export --format original
```

The CLI command names and JSON fields intentionally match MCP tool naming where possible. See [Agent CLI Standards](agent-cli-standards.md).

## Native Menus

The complete menu inventory is maintained in [System Menu Audit](SYSTEM_MENU_AUDIT.md). If a shortcut and menu item disagree, treat that as a bug. Use **Help > Cull User Guide** to reopen this guide from the app.

## Privacy Defaults

By default, Cull is local-first:

- Image viewing, thumbnails, ratings, collections, and SQLite metadata are local.
- Local CLIP embeddings use ONNX Runtime on your machine.
- Clipboard Monitor writes captured clipboard images to your selected local capture folder.
- Cloud providers are opt-in and require your own API key.
- The MCP HTTP server is disabled unless explicitly enabled.

See [Privacy & Data Flow](PRIVACY.md) for provider-specific details.

## Today media review

Today opens in a compact grid with filenames and modification times. Press **Shift+.** to cycle from the compact grid to a text-free contact sheet, then to file details, then back to compact. Details show the full filename, source, size when available, and modification date and time. The contact sheet keeps the Pick, deletion and iCloud icons. Hover a card or Tab to its controls for actions.

Press **X** on a Today card, a selection, or a full-screen preview to toggle a deletion mark. You can also say “Mark 2 and 5” or “Unmark 2”. Open **For deletion** beside Picks to review marks across dates. **⌘Z** undoes a batch, including Clear marks. Marks are independent of Picks and never delete files. Use Reveal in Finder for an individual file or Copy marked files for Finder for the batch. If a file changes, review the new version before marking it again.

Choose **Today** in the sidebar. Press Space or F on an image or video card to open it full screen. You can also click the image preview or the expand button on a video. Use the Loupe keys ← and → (or H and L) to move through filtered results. In full screen, press Space to add or remove the current item in the active Picks collection. Cmd+Z undoes the last change. Press **R** or click **Regenerate** in full screen to open an unsent draft in the linked Codex chat. If several chats match, choose one first. Starting from Picks keeps the opening order until you exit, even if you remove an item. Use the player controls for playback. Press Escape or F to return to the current item. While open, this view checks local Codex generated images, Documents/Codex and folders you add every 30 seconds. Use **Sources** to manage extra folders. The date comes from file modification time in your local timezone. The scan covers JPEG, PNG, WebP, MP4 and MOV. It skips hidden subfolders, node_modules, target, build and dist. Folder results can include inputs and intermediate files. Overlapping roots show a given path once. Copies at different paths appear separately.

The icon filters are **Videos**, **Codex images** (still images from local Codex projects and the generated-images folder), and **Codex-generated only**. Click the active icon again for all media. **File matches** lists evidence that a specific path was referenced. **Related chats** lists possible same-folder matches, not proof of authorship. Local matching doesn’t fetch cloud conversations. A moved or archived chat may no longer open.

Click the microphone inside the command field or hold Option+Space to dictate. Click Stop or release the keys to finish. While listening, click EN or RU once to switch to the other language. Cull discards the unfinished phrase and remembers the language. macOS can use network recognition when on-device speech is unavailable. Escape cancels listening. Type the same command and press Enter to use the keyboard or computer control. Numbers refer to the current grid. If it changes during dictation, review the text before running it.

- “Keep 2 and 5” or “Оставь 2 и 5” adds picks to the active collection.
- “Put 5 first” and “Drop 2” change Picks. Press Cmd+Z or say “Undo” to reverse the last Picks change.
- “Open 3” (or “Select 3”), “Open chat”, “Play 4”, “Pause” and “Back two seconds” control review. Selecting a file opens its preview; it does not add a pick.
- “Note, use this moment” adds a private note to the open file at the current playhead.
- “Prepare share” creates numbered review copies for up to 100 picks. Review them and choose **Open share sheet** to select a destination.

Use the Today calendar to filter by a single day or choose **Date range** and select both endpoints. Both days are included. **Shift-click** or **Shift-Return** extends the selected day into a range; **Escape** leaves the applied filter unchanged, and **All dates** clears it.

In the Today grid, click to select and preview a file. **⌘-click** toggles individual files; **Shift-click** selects the range from the anchor. Use the arrow keys to select the next card, **Shift-arrow** to extend the range, **Return** to preview, and **⌘-A** to select all matching files while the grid has focus. The count and **Add to Picks** / **Play selected** actions appear while there’s a selection. This is temporary: it does not change Picks until you choose **Add to Picks**. The toolbar’s search and command fields keep their ordinary text shortcuts.

Use **Copy for Finder** or **⌘C** in the grid. In the destination folder, press **⌘V** to copy or **⌥⌘V** to move. Moving originals can break saved Picks and links in older chats.

For a matching Codex chat, choose **Context & regenerate**. Cull looks for the literal image prompt by matching the generation call to its saved output. If that is unavailable, it looks for the user request associated with the file. A chat may have referenced an existing file. Choose **Open draft in Codex** to put the edited text in the original conversation for review. Cull passes the draft in a local Codex link and also tries to copy it. If the composer is empty, use **⌘V** when Cull confirms the copy. Only sending it in Codex starts a request. Folder suggestions alone do not enable regeneration.

Open **Picks** to browse the thumbnails, reorder the active set, or prepare copies. Click a pick to preview it even when a grid filter would hide it. **Play all videos** plays the active collection’s videos in Picks order, with audio, in a single player. It skips stills and does not create a joined export. An unavailable clip pauses the sequence so you can retry it or move to the next clip. **Prepare share** downloads missing iCloud originals in order and keeps video audio when available. Expand **Preview copies** to check the numbered JPEGs and MP4s before opening the share sheet. Unavailable picks block share preparation until restored or removed; Cull never silently omits them. To download a single cloud-only file, click **Download** in the preview. Cull checks that there’s room for the original and the preview, asks macOS to download that file, and refreshes both the card and the preview when it’s local. Cull saves thumbnails and durations alongside local previews. For iCloud videos it checks saved previews, system thumbnails and indexed durations. A cloud icon means the original is still in iCloud. Missing information stays blank until available. If the provider won’t download it from Cull, use **Reveal in Finder**. Browsing never starts a download.

On the first screen, expand **Recent items** to see up to six recently modified Codex media files. Cull remembers whether the section is open. Select an item to open it in Today without importing it. **Import Folder** still adds media to your library separately.

In Today, **Download visible offline media** appears when the grid shows a cloud-only file. It queues only those on-screen files, not files farther down the grid. To download more, scroll until their cards are visible. It downloads one original at a time and checks available space before each request. You can stop the queue after the current file; macOS may still finish that download. In full screen, click **Download from iCloud** or press **D** to download just the open file. The sidebar preview and grid thumbnail refresh when the file is local, without closing full screen.

Today sets, notes and picker history are saved locally in the webview, separately from library collections and ratings. Picks follow edits and replacements at the same path after a scan. If a file moved or an older Pick has no saved path, select its replacement in the grid, open Picks and choose **Relink** under the unavailable item. Press **⌘Z** to undo a relink. Video requires a local FFmpeg installation with libx264 at a standard Homebrew or system path. First playback renders a full muted copy and can take time. Portrait orientation is preserved by the normal decoder path. Inspect the result before sending. JPEG conversion flattens transparency. Private fields are excluded from the new files, but visible content remains. Preview files and each handoff stay under generated/today and generated/handoffs in app data. Picker history records opening the picker, not delivery.
