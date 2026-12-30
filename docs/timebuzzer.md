# TimeBuzzer in Cull on macOS

Use a timeBuzzer in MIDI mode with Hammerspoon and a build of Cull that includes the TimeBuzzer controls. The adapter listens for the dial on CC80 and button edges on CC82 (127 down, 0 up). Hammerspoon needs Accessibility access.

## Controls in Grid and Loupe

| Gesture | Result |
| --- | --- |
| Turn | Step backward or forward, stopping at the ends. |
| Tap | Toggle the focused photo's highlight, just like Space. In Selection Mode this changes shortlist membership. |
| Hold for 0.6 to 5 seconds and release | Review the filename before moving the focused photo to macOS Trash. |
| Tap in that review | Confirm the single photo, even if other photos are highlighted. |
| Turn in that review, press Escape or switch apps | Cancel the review. |

TimeBuzzer always asks before moving an original to Trash. It cannot invoke permanent delete. It ignores text editing, other dialogs, menus, crop mode, and the separate preview window. The adapter sends Control-Shift-F17/F18 for direction and Control-Shift-F19 down/up for the button to the frontmost Cull process only. Other apps keep their existing controls.

## Setup

For an existing Hammerspoon timeBuzzer profile with window switching, Spot scrolling and session navigation, open `scripts/timebuzzer/Enable-TimeBuzzer.command`. It checks the profile, saves a dated backup in `~/.hammerspoon`, adds the module to the existing callback, and requests a reload. If distributed with a local Cull-TimeBuzzer.app, quit regular Cull first. The launcher opens the bundled build using the same local library. Older builds cannot interpret the device shortcuts.

The installer leaves unfamiliar profiles alone. To integrate manually, copy `scripts/timebuzzer/cull.lua` to `~/.hammerspoon/timebuzzer_cull.lua`. Initialize once before your existing MIDI callback.

```lua
local route, reset = dofile(hs.configdir .. "/timebuzzer_cull.lua").new(hs)
local lastValue
```

Inside the timeBuzzer control-change handler, pass the previous dial value before processing any other shortcuts.

```lua
local control, value = metadata.controllerNumber, metadata.controllerValue
local handled = route(control, value, lastValue)
if control == 80 then lastValue = value end
if handled then return end
-- Existing window and button controls follow here.
```

Call `reset()` and clear `lastValue` on disconnect. Choose **Reload Config** in Hammerspoon. The first dial report after connection establishes the starting position. Avoid running a separate native button listener during review.

To undo the installer changes, restore the backed-up init.lua (or remove just the inserted hook if you have edited the file since), restore any previous timebuzzer_cull.lua, then reload Hammerspoon.

## Verification

Run `lua scripts/timebuzzer/test.lua` and `npm test -- src/lib/timebuzzer.behavior.test.ts`. For a hardware check, use a disposable image, verify the filename before confirming, and check that switching apps restores the original dial and double-tap behavior.
