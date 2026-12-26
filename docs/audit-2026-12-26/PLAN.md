# EasyShell combined audit and delivery plan

26 December 2026 · [Audited source at 43ead00](https://github.com/Ummad-mk/EasyShell/tree/43ead002bcf15a7f8820a89db5f3ab92fbbef93a) · [Changes and remaining checks for 1.2.0](RELEASE-1.2.0.md)

**First, isolate the minute of lag after waking and make EasyNotes edits recoverable after a restart.** Then improve editing and split the EasyBar panels. Correct EasyStats readings before using them to explain spikes. Introduce silent video wallpaper last so its effect on wake performance can be measured against a stable build.

This plan consolidates the requested changes and the EasyStats research. It draws on source inspection and local application logs. No live sleep, reboot, audio or visual test has been performed. The order, defaults and performance targets are proposals. All checkboxes describe future work.

## Delivery order

| Milestone | Priority | User outcome | Dependency |
| --- | --- | --- | --- |
| [1. Wake recovery](#1-wake-recovery) | P0 | Desktop responds promptly after sleep, with evidence explaining any remaining delay | Capture the current build first |
| [2. Notes recovery](#2-notes-recovery) | P0 | Last edits, colors and checkboxes survive normal Windows restarts | Can start during wake diagnosis |
| [3. Notes tools](#3-notes-tools) | P1 | Find a note by text or color, delete one task or remove its checkbox | Shared store from 2 |
| [4. Active icons](#4-active-icons) | P1 | EasyNote and EasyPocket stay colored while open | Independent of notes storage |
| [5. Widgets and notifications](#5-widgets-and-notifications) | P1 | Each panel opens from its own EasyBar button | Reuse the active styling from 4 |
| [6. EasyStats](#6-easystats) | P1 fixes, P2 additions | Accurate readings, useful history, process and hardware details | Correct counters first. Last wake uses timing data from 1 |
| [7. Video wallpaper](#7-video-wallpaper) | P2 | Select a local video, preview it silently and set it as the desktop background | Verify the desktop layer and compare against 1 |
| [8. Release checks](#8-release-checks) | All | Verify upgrade, recovery and performance across the complete app | Run applicable checks at each milestone |

**Suggested release boundaries**

- **Reliability update** — Deliver 1 and 2 as independently reviewable fixes. Record the original wake baseline before changing any background polling. Do not delay a verified note fix for an unresolved driver investigation.
- **Daily-use update** — Deliver 3, 4, 5 and the measurement fixes in 6. Check the full path from editing a task to viewing it in Widgets, then reopening it after reboot.
- **Monitoring and personalization** — Deliver each optional EasyStats addition separately. Qualify video wallpaper independently so enabling it cannot hide a wake regression.

## 1. Wake recovery

The [power schedule](../../crates/rf-win/src/power_lifecycle.rs#L361) already staggers work from 700 ms to 8 seconds. The [dock host](../../crates/easydock/src/dock/host.rs#L2218) schedules layout at 800 ms and refreshes glass and windows at 1.8 seconds. These are start times. They do not establish when work finishes. The [previous audit](../audit-2026-12-25/PROGRESS.md) left real sleep cycles unverified.

The local rustyfiles.log recorded these events on 26 December. Each error pair means GPUI could not obtain mutable access to the app while handling window movement and resizing.

| Wake in UTC | Error pairs after wake | Other observations |
| --- | --- | --- |
| 07:33:47 | +12 s | Host received a stop request at +30 s. A watchdog reported a 1,032 ms stall at +40 s during that shutdown sequence. |
| 11:52:21 | +13 s | Keyboard hook reinstalled at +33 s following a long gap. |
| 17:16:27 | +1, +14, +37 s | Three different window IDs. |

Only five of 102 matching move errors in the log fell in these first minutes. The errors deserve a fix, but the log alone cannot attribute system-wide lag to them. The log spans multiple launches and builds. Establish a fresh baseline on one build.

1. On the affected PC, collect 30 seconds idle and 90 seconds after resume. Compare the same Explorer session with EasyShell running and fully exited, keeping power source, monitors and foreground workload fixed. Repeat each case three times. Record time to responsive typing, pointer movement and opening Start.
2. Use a Windows Performance Recorder trace to compare system and per-process CPU, disk waits, GPU activity and UI thread stalls. Add one wake ID and elapsed start/end times for layout, glass capture, tray, widgets and key hooks. Record retry counts, window roles, queue depth and longest UI delay. Keep note text and file names out of diagnostics.
3. Compare glass disabled, then widgets disabled, changing one variable per run. Trace nested move/resize callbacks to their caller. If callbacks re-enter a window update, coalesce the final geometry and apply it after the current update returns. Verify final position and scale. If traces show blocked shell calls or capture retries, move the specific wait off the UI thread or bound retries and cancel stale work on another suspend.
4. If the slowdown persists with EasyShell exited, identify the dominant process or driver from the trace. Document that finding separately from EasyShell callback errors.

**Decide the fix from the comparison**

| Trace result | Change to try | Evidence to keep |
| --- | --- | --- |
| EasyShell UI stalls during layout | Defer nested geometry changes and apply the final rectangle once per monitor | Callback counts, failed borrows, correct final scale and UI delay |
| Capture or GPU work runs repeatedly | Keep a static fallback, allow one recovery attempt at a time and back off after failure | Attempts per wake, GPU busy time and first usable frame |
| Many background tasks restart together | Skip missed timer ticks, share current samples and cancel work from earlier wakes | Worker count, queue depth and CPU at 5, 30, 60 and 90 seconds |
| The same slowdown occurs with EasyShell exited | Inspect Windows trace data for the shared cause and report any extra cost EasyShell adds separately | Paired timings on the same hardware and power source |

Record build, display setup, power state, sleep length and a timeline for each run. Measure from both the OS wake notification and the moment the desktop is visible. Exclude shutdown and relaunch runs from the main comparison and keep them as a separate failure case.

**Pass criteria.** Run ten wakes on AC and ten on battery, including a rapid second sleep and an external monitor change. Target usable input within two seconds of the desktop becoming visible, no app UI stall over 500 ms, no recurring move/resize errors and no sustained excess CPU, GPU or disk activity versus the exited baseline. Compare worst case and median. Keep before/after traces and record any failed cycles.

## 2. Notes recovery

[EasyNotes](../../crates/easydock/src/dock/quick_note.rs#L144) stores pages, colors and checkbox text in `%APPDATA%\rustyfiles\quick_notes.json`. The [atomic writer](../../crates/rf-core/src/lib.rs#L35) already syncs a temporary file before renaming it. A normal reboot should retain successful writes. No reboot loss was reproduced.

**Confirmed gap.** A failed read can open an empty read-only model. The save routine silently skips this model, and reopening reloads disk state. A failed write displays an error but has no durable retry queue. The typing handler also writes the entire file synchronously. Measure typing latency with large notes.

- Make read failures visible. Disable editing of an unreadable store and offer Retry and Restore. Preserve malformed files and a validated last-known-good backup. Never replace an unreadable original with a blank note.
- Share one versioned note store between the editor and To Do widget. Serialize writes, retain failed edits across popup closure, retry temporary failures and show Saving, Saved or Unsaved. Mark Saved only after the latest revision commits. Offer Save a copy when writes keep failing.
- Keep atomic replacement. If writes move to a worker, persist pending revisions in a recovery journal, drain on close and session end, and recover the newest valid revision at launch. Preserve existing single-note, multi-page and legacy text formats on import.

**Write and recovery sequence**

1. At launch, validate the main file and any pending journal. When a newer, complete revision from the same store exists, recover it and report what was restored. Offer a backup preview if the latest revision cannot be validated. Keep a copy of the original before migration.
2. On every edit, update the shared model and mark the revision pending. Give each page a stable identity across reordering. Process writes in order and ignore late acknowledgments for older revisions. Preserve the last verified backup if a new write fails.
3. On popup dismissal, retain pending edits in the application. On Windows session end, flush pending work with a bounded wait. Recovery must also work when the shutdown callback never arrives.
4. Route [To Do actions](../../crates/easydock/src/dock/quick_note.rs#L227) through the same revision checks. The current widget dismisses the editor and reloads the file. Replace this with an update that preserves newer typing, selection and caret position. Refresh a stale row before acting on it.

**Pass criteria.** Use disposable fixtures. Edit the last character, change color, toggle a task and immediately restart Windows with the card open. Compare every page, order, selected page, color and task state after launch. Repeat with the card closed, forced process exit after Saved, locked file, full disk, corrupt primary and simultaneous widget edits. Verify retry, backup restore and visible unsaved status. A failed disk cannot guarantee persistence.

## 3. Notes tools

The [page model](../../crates/easydock/src/dock/quick_note.rs#L65) already stores color tags. [Tasks](../../crates/easydock/src/dock/quick_note.rs#L204) are lines in the note text. The existing remove action operates on a page.

- Add Ctrl+F and a search field across all pages, including task text. Show a matching snippet, color and count. Combine case-insensitive text with named color chips and All, Incomplete or Completed task filters. Match any selected color. Provide Clear filters and a no-results view.
- Keep filtering independent of page order and selection. Selecting a result opens the original page at the match. Typing a query must not change the To Do widget's source page.
- Give each task two actions. **Delete task** removes only that row. **Remove checkbox** keeps its text as a normal line. Offer Undo and keyboard access. Check the page revision and original line position before editing so duplicate labels and filtered results target the right row. Refresh the widget and save through the shared store.

**Interaction details**

- Provide a visible search button as well as Ctrl+F. Use the [existing colors](../../crates/easydock/src/dock/quick_note.rs#L26) Amber, Cyan, Green, Violet and Rose. Name each chip and show a checkmark on selected colors. With no color selected, include all colors.
- Search all note text when the task filter is All. With Completed or Incomplete selected, match the query and status on the same task line. Show the page once with its matching rows. Use arrows to move, Enter to open and Escape to return to the editor. Clearing a filter must never delete content.
- Put row actions in a menu beside each checkbox, separate from Delete note. For two identical “Buy milk” rows, choosing Delete task on the second row must leave the first untouched. Remove checkbox on `[x] Buy milk` must produce `Buy milk`. Undo restores the exact text, check state and position, even if the row disappeared from the filtered list.
- Keep the active page and widget synchronized when a result is opened. If the last visible result disappears, show Clear filters and keep Undo available. On save failure, retain the edit and recovery options from milestone 2.

**Pass criteria.** Test duplicate tasks, first/middle/last and only rows, checked and unchecked items, mixed prose, Unicode, multiline notes and Windows line endings. Verify Undo, clearing filters, keyboard focus, widget updates and persistence after restart. Deleting the only task must leave its page intact.

## 4. Active icons

In [right.rs](../../crates/easydock/src/dock/right.rs#L2272), Pocket checks its open state but keeps the ordinary icon color outside Emperor themes. [Note](../../crates/easydock/src/dock/right.rs#L2344) lacks an equivalent active check.

Use the same open-state styling for both buttons. Keep an accent glyph and tinted background while the card is visible, even after pointer exit. Notify the owning bar on open, dismissal and monitor transfer. Preserve hover feedback on closed buttons.

Use [the shared card visibility state](../../crates/easydock/src/dock/card.rs#L53) for both cards. Track which monitor opened the card, and clear its active state on dismissal, failed opening or window destruction. Resolve a visible card before temporary hover or drag feedback. Use a tinted shape as well as color, so an open card remains recognizable in every theme. Reuse the same styling for the two panels below.

**Pass criteria.** Check both buttons in light, dark, black and Emperor variants. Open, move the pointer away, switch cards, press Escape, click outside, toggle again and move between monitors. Only the button owning the visible card stays active. Dragging files over Pocket must not leave it highlighted.

## 5. Widgets and notifications

Place a four-tile **Widgets** button immediately to the left of the **Notifications** bell on the main EasyBar. Show it by default and give it an independent visibility setting. Keep the bell's badge and right-click Do Not Disturb behavior. Give each button a tooltip, keyboard focus and an active tint while its panel is open.

| Entry point | Behavior |
| --- | --- |
| Widgets grid | Open the saved widget layout with Edit widgets, resize, reorder and desktop pinning. Show Add widgets when empty. Opening this panel leaves notifications and their badge untouched. |
| Notifications bell | Open notification history and controls only. Preserve the Windows Notification Center option and Windows shortcut behavior. Clearing notifications leaves widgets untouched. |
| Keyboard | Add an independently assignable Toggle Widgets action with no default key conflict. Keep it available when the icon is hidden. |

Clicking the other button switches panels in one click. Clicking the active button, pressing Escape or clicking outside closes it. Anchor each panel to its own button and return keyboard focus on Escape.

**Implementation**

1. Extract widget editing, sizing, feed refresh and rendering from [notif_view.rs](../../crates/easydock/src/dock/notif_view.rs#L101) into a dedicated widget panel. Register it alongside [Notifications](../../crates/easydock/src/dock/panel_more.rs#L176). Size notifications solely from notification content. Remove widget placeholders and edit controls from the bell panel.
2. Reuse [existing widget records](../../crates/easydock/src/settings.rs#L442), including legacy drawer selections and newer widget kinds. Preserve desktop pins, positions, sizes and ordering. Update settings text that refers to widgets inside Notification Center.
3. Update [EasyBar](../../crates/easydock/src/dock/right.rs#L1214) width calculations, click targets, tooltips and overflow behavior. Preserve the existing compact secondary bar. Wire Toggle Widgets to the user shortcut settings and normal action dispatch. The existing [ToggleNotifications command](../../crates/easydock/src/dock/control.rs#L37) is restricted to test runs. Keep that restriction and add a corresponding test action if needed.
4. Determine whether the panel is empty by checking [in_drawer](../../crates/easydock/src/settings.rs#L694) for every widget kind. The [current check](../../crates/easydock/src/dock/notif_view.rs#L176) only tests the legacy mask outside edit mode, so a newer widget alone can be overlooked.
5. Start panel-specific widget updates only while Widgets is visible. Stop them on dismissal and respect the existing wake delay. Desktop widgets must continue updating independently.

**Pass criteria.** Upgrade with a populated drawer, with only a newer widget selected and with no widgets. Verify layout after restart, pinning, active colors, unread counts, Do Not Disturb, keyboard navigation and switching on narrow and mixed-DPI displays. Test with Windows notifications enabled. Confirm that opening the bell starts no widget polling and repeatedly switching panels creates no duplicate workers.

## 6. EasyStats

Use the current combined view as Overview and keep CPU, Memory, Sensors and EasyBattery accessible. Let users click a resource in Overview to open details with a Back button. This leaves room for new tools without shrinking the tabs. The [current panel](../../crates/easydock/src/dock/sysmon_panel.rs#L1569) already has CPU and network charts, top-five process lists, disk rates, optional fan readings and a two-step End Task action.

### 6A · Correct readings and control overhead first

| Finding | Proposed fix | How to verify |
| --- | --- | --- |
| [GPU memory](../../crates/rf-win/src/dock/sysmon.rs#L918) divides EasyShell's local video-memory usage by its own budget. The [CPU tab](../../crates/easydock/src/dock/sysmon_panel.rs#L1142) and [peak badge](../../crates/rf-win/src/dock/sysmon.rs#L222) fall back to that percentage when GPU activity is missing. | Remove both fallbacks. Show Unavailable for missing activity. Label the existing reading EasyShell GPU memory budget or omit it. For system readings, match adapter identities across counters and separate dedicated and shared memory. | Run a video in another app. Compare the same adapter and engine in Task Manager. Disable utilization data and confirm that memory allocation cannot raise the activity badge. |
| [Memory](../../crates/rf-win/src/dock/sysmon.rs#L1060) labels committed bytes divided by commit limit as Pressure. Swap is inferred by subtracting physical memory figures from commit figures. | Show Committed in GB against the limit, plus Available RAM. Use direct page-file counters for usage or omit the estimate. Explain each metric on hover and keyboard focus. | Compare against Windows counters at idle and under memory load. Ensure an unavailable counter never reads as zero. |
| The [CPU history](../../crates/easydock/src/dock/sysmon_panel.rs#L142) starts with 48 zero samples. The [load calculation](../../crates/rf-win/src/dock/sysmon.rs#L1450) assumes fixed one-second samples and estimates busy logical processors. | Start with empty history, timestamp samples, leave gaps across sleep and show elapsed time and units. Rename LOAD to Average busy logical processors and use actual elapsed time, or remove it. | Open after startup, hide for two minutes and resume from sleep. No invented zeroes or continuous line through missing data. |
| The [open panel](../../crates/easydock/src/dock/sysmon_panel.rs#L457) requests a [full sample](../../crates/rf-win/src/dock/sysmon.rs#L1418) every refresh, even on a single tab. The all-drives preference is defined in [settings](../../crates/easydock/src/settings.rs#L2434) without a matching collector switch. | Use the existing SampleMask for visible data. Share recent readings with the bar, slow down expensive sensors and preserve independent Heat Guard checks. Connect the drive preference to a clearly labeled scope or remove it. | Measure each tab open and closed on AC and battery. Confirm hidden tabs skip unused probes, no extra discrete GPU wakeups occur and drive selection changes totals. |

Microsoft documents the application scope of [DXGI video-memory budgets](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_4/ns-dxgi1_4-dxgi_query_video_memory_info), the meaning of [Windows commit counters](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-performance_information) and how [Task Manager separates GPU engines and memory](https://devblogs.microsoft.com/directx/gpus-in-the-task-manager/).

### 6B · Recommended additions in delivery order

1. **What happened after wake?** Add a Last wake action to Overview. Show the first 90 seconds with a wake marker, longest EasyShell UI stall and peak CPU, GPU and disk rates when available. Let users select a spike to see the top process recorded at that moment. Label missing samples and distinguish concurrent activity from a proven cause. Reuse milestone 1 timings and existing samples. Keep a bounded in-memory buffer, with detailed process capture opt-in. Do not start a second polling loop on wake.
2. **Interactive history.** Offer 1, 5 and 15 minute ranges with labeled axes, peak and average values, a freeze button and arrow-key inspection. Display the available duration until the buffer fills. Freeze the view only, so background protection continues. Copy a local summary without process names by default.
3. **Processes.** Expand the five rows into a searchable list sorted by CPU or memory. Group related app processes, expand to individual PIDs and offer Open Task Manager. Keep rows stable during interaction. Recheck process identity before confirming End Task so a refresh cannot redirect the action.
4. **Storage and network.** Open Storage from the disk ring to see capacity, read/write rates and latency by physical disk, with a separate list of volumes and free space. Open Network from the chart for Auto, individual adapters or All, plus session totals and a reset action. Label VPN and virtual adapters to explain possible double counting. [TrafficMonitor's network selector](https://github.com/zhongyang219/TrafficMonitor/wiki/Select-the-Monitoring-Network-Connections) provides a useful model.
5. **GPU and sensors.** Offer an adapter selector and separate 3D, video decode and encode graphs where supported. This makes the cost of live wallpaper visible. Add current, minimum and maximum sensor readings with Reset peaks. Distinguish a stopped fan from a missing sensor.
6. **Personalization and alerts.** Let users pin and reorder three Overview readings, choose compact or expanded mode and set optional sustained CPU, temperature or low-space alerts. Use a recovery threshold and cooldown to prevent repeated notices. Suppress stale samples after wake. Keep alerts off by default.

**Acceptance checks for the new menus**

- Compare recorded samples with the Last wake summary. A gap in collection must be labeled. Changing the graph range or freezing the view must leave the stored measurements intact.
- During a process list refresh, select a process that exits before confirmation. Its replacement must never receive the action. Check storage scope with two volumes on one disk and network totals after reconnecting a VPN.
- Verify pinned metrics and units after relaunch. Simulate a short spike, sustained high reading, recovery and second breach. Only the two sustained breaches should notify. A missing sensor should never produce an alert.

**Release checks.** Test keyboard navigation, text labels without color, mixed-DPI displays and small work areas. The [popup](../../crates/easydock/src/dock/sysmon_panel.rs#L351) initially requests the primary display even when positioned on another monitor. Verify first open and monitor changes at 100% and 150% scaling. Test missing sensors, integrated-only and hybrid graphics, multiple drives and VPN reconnects. Repeat the milestone 1 wake comparison with the menu closed, open and diagnostic capture enabled. Ship the history feature only if it stays within the wake targets.

## 7. Video wallpaper

The existing [wallpaper host](../../crates/rf-win/src/desktop/wallhost.rs#L1) provides desktop windows for external players in shell mode. Built-in playback needs a separate setting and a working desktop layer with Explorer running too.

**First prove the desktop integration.** The app's [desktop cover hooks](../../crates/easydock/src/shell/cover.rs#L3) are currently empty. Build a small prototype that renders a still frame behind icons in a normal Explorer session and test the supported shell configurations separately. Verify selection rectangles, right-click, desktop widgets, Show Desktop, monitor changes and Explorer restart. If a mode cannot host the background reliably, keep its static wallpaper and explain why playback is unavailable.

1. Add **Settings → Wallpaper → Choose video** with a local picker, silent preview, Fill/Fit, Apply, Pause and Restore static wallpaper. Start with MP4/H.264 where supported. Keep the original file local and remember its path. Offer Locate if moved.
2. Prototype a Windows Media Foundation video-only pipeline. Never select an audio stream or create an audio output. Loop behind desktop icons without taking focus or intercepting clicks. Verify layering in Explorer and shell modes before expanding format support.
3. Default off. Prefer hardware decoding, cap playback at 30 fps and pause on lock, sleep, fullscreen coverage and battery saver. Resume once after stable display recovery. Release resources when disabled. Fall back to the static background on missing files, decoder failure or desktop restart.

**Playback and recovery rules**

| Event | Expected behavior |
| --- | --- |
| Choose or drop a video | Validate the local file and show a silent preview. Cancel keeps the current wallpaper. The video stays on the PC. |
| Apply or replace | Persist the chosen path and fit mode after the first frame succeeds. Start with the same video on all displays and reuse decoded frames. Keep external wallpaper support separate. |
| Pause, lock, sleep, battery saver or fullscreen | Stop decoding when no display needs frames. Remember manual pause separately so automatic resume cannot override it. |
| Unlock, wake or display reconnect | Recheck all pause conditions and display readiness before restarting once. Restore enabled playback after sign-in without taking focus. |
| File moved, unsupported format or decoder error | Keep the last working wallpaper during selection. During playback, return to static wallpaper and offer Locate or Choose another video. Avoid repeated retries. |
| Restore static wallpaper or exit | Stop the worker, release graphics resources and remove the video surface. Leave the original file and Windows background settings intact. |

**Pass criteria.** Test a clip with loud audio through preview, apply, loop, sign-in and wake. Verify silence with other apps still audible. Check desktop clicks, Show Desktop, Explorer restart, two monitors, file removal and restoration. Compare idle and wake traces with playback on and off. Require zero decoding while paused and no regression against milestone 1 wake targets.

## 8. Release checks

Run the relevant checks on each change and repeat the combined scenarios on the release build. Keep the results with the build ID, Windows version and display configuration. Mark untested cases explicitly.

### Automated checks

Use isolated fixtures and a temporary note-storage path. The current [note path](../../crates/easydock/src/dock/quick_note.rs#L144) is built directly from the user configuration directory, so setting only `EASYDOCK_CONFIG_DIR` does not isolate real notes. Use a disposable Windows profile for reboot trials.

- [ ] Exercise the wake scheduler with repeated wake notifications, stale callbacks, a second suspend and missing hardware.
- [ ] Verify old note formats, interrupted writes, out-of-order saves, backup recovery, repeated task labels, filter combinations and Undo.
- [ ] Check button state transitions, panel switching, legacy and newer widget selections, narrow bar layouts and worker cancellation.
- [ ] Feed known values and missing samples to EasyStats. Test correct units, alert cooldowns, bounded history and aggregation.
- [ ] Test video state transitions with an audio-bearing fixture, a missing file, overlapping pause reasons and decoder failure. Verify no audio stream is selected.

Run the Rust workspace tests and produce the release binaries after the changes.

```powershell
cargo test --workspace --locked
cargo build --release --workspace --bins --locked
```

### End-to-end checks

| Scenario | Expected result |
| --- | --- |
| Upgrade an existing profile | Notes, page order, task states, widget layout, EasyBar preferences and notification settings survive. Video stays off until explicitly applied. |
| Search a Rose note, remove one checkbox, undo, then tick it from Widgets while editing | The same line changes once, nearby prose survives, and both views agree after closing and rebooting. |
| Open EasyPocket, EasyNote, Widgets and the bell in sequence | Visible panels have the correct active icons. Closing removes the tint. Notifications and widget edits remain independent. |
| Restart with EasyNotes open and video enabled | The latest committed revision returns. Playback starts muted behind the icons. A missing video cannot block Notes or EasyBar. |
| Wake with Widgets and EasyStats enabled, first with video off and then on | Compare the first 90 seconds against milestone 1. No duplicate polling, decoder restart loop, stale alerts or sustained lag. |
| Switch between different display scales, disconnect a monitor and repeat after wake | Menus remain visible and usable with keyboard and pointer. Wallpaper stays behind icons. |

### Rollout and recovery

- [ ] Release the reliability changes first. Keep migration backups until an upgrade and restore have both been verified. Test recovery on copies before changing a user's original files.
- [ ] Include translated labels, accessible names, focus order, light and dark theme screenshots, and before/after performance results with each relevant change.
- [ ] If a regression appears, isolate the affected change. Disable optional monitoring or video independently, restore the static desktop and retain user settings. Preserve newer note revisions before rolling back application code.
- [ ] Record the final status of each milestone as verified, unresolved or deferred, with a link to its test evidence. Do not mark the wake issue fixed solely because callback errors disappeared.
