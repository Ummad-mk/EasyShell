# EasyShell audit

Version 1.0.10-beta, commit a9d0522, 2026-12-25. No source file in this repository was changed.

This report holds the causes and the evidence. What to do, in which order, is in [PLAN.md](PLAN.md). Mockups: [widgets](widgets-redesign.html) and [Now Playing](now-playing-redesign.html).

**How sure is this?** Almost everything here was found by reading the code. Two things were run, in a separate copy: removing widgets (section 6) and placing a window (section 2.2). The lag after sleep was not reproduced or measured. Rows marked "likely" follow from the code but depend on timing or hardware that was not tested.

## 1. Lag for 2+ minutes after sleep

### 1.1 Most likely cause: the glass engine drops into its heavy fallback mode

EasyShell has two ways to read the screen behind the glass:

- **Capture session** (normal): capped at 60 fps, 30 on battery.
- **Desktop Duplication** (fallback): copies the whole monitor on every frame, runs at the display's refresh rate while glass is in front, and has no battery cap.

What happens at wake, in `crates/rf-glass/src/engine.rs`:

1. `Cmd::Resume` (line 1216) closes the captures. It sets `session_retry`, with a comment saying it waits for Windows and the GPU driver to settle.
2. That wait does not happen. `session_retry` is only read when the engine is already in fallback mode (line 1935). `sync_monitors` (line 1712) never looks at it, so the capture reopens on the first turn after wake. Commits 5679b93 and 611fffc were meant to fix this lag but do not delay the reopen.
3. If the reopen keeps failing, the pauses are 1, 2 and 5 s (line 118). The next failure moves the whole process to the fallback, about 8 s after wake.
4. If a capture opens and then breaks, for example because the display resets and Windows closes it, `MonError::Backend` moves to the fallback at once, with no retry (`pump`, near line 1995).
5. The engine then tries the normal mode again after 10, 30 and 60 s, then only every 5 minutes (`retry.rs` lines 19-21).

| Time after wake | Event |
|---|---|
| 0 s | Capture reopened too early |
| about 8 s | Fallback starts |
| about 18, 48 and 108 s | Attempts to return to normal |
| after that | One attempt every 5 minutes |

If the first two attempts fail, the heavy mode lasts until about 108 s. If the third fails too, it continues for minutes more. This matches "2 minutes+".

Each island also has its own retry of 5, 30 and 120 s (`crates/easydock/src/glass_watch.rs` line 16). After the third it keeps a plain fill for good.

### 1.2 What makes the rest of the system slow too

- **Tray relay.** While EasyShell runs, every program's tray icon call goes through its tray window, which passes it to Explorer and waits. The limit is 4 s per message (`trayhost/win.rs` line 69), shortened to 250 ms only for the first 8 s after wake. If Explorer is still slow after that, programs that update their tray icon wait in a queue. The same thread is also set to low-priority efficiency mode (line 813).
- **Everything restarts together.** The wake delays are fixed times, so many workers start at the same moment, with a large group at 2.5 s. Layout work runs at about 150 ms and 800 ms, and at 1.8 s all glass is reattached and every window is redrawn (`dock/host.rs` lines 2229-2264).
- **GPU reset.** If the graphics device is lost during sleep, every window's renderer is rebuilt. If that fails, the patched GPUI calls `panic!`, and the release build aborts, so the shell closes.

### 1.3 Fixes, in order

| # | Change | Where | Risk |
|---|---|---|---|
| 1 | Add a real `resume_not_before` time that `sync_monitors` checks. Start at 1.5-2 s, and also wait for the user's desktop to be ready. | `engine.rs` | Low |
| 2 | Send `MonError::Backend` through the same retry steps as a failed open. | `engine.rs` | Low |
| 3 | For 60 s after wake, do not enter the fallback. Keep the last picture or the plain fill, and retry at 2, 4 and 8 s. | `engine.rs`, `retry.rs` | Medium |
| 4 | Cap Desktop Duplication at 60 fps, 30 on battery, like the normal mode. | `capture.rs` | Low |
| 5 | Remove efficiency mode from the tray thread. After one Explorer timeout, use a 250-500 ms limit until Explorer answers in time again. | `trayhost/win.rs` | Medium |
| 6 | Use one wake scheduler that runs tasks in order, with a single layout pass and small gaps. | `power_lifecycle.rs`, `host.rs` | Medium |
| 7 | Replace the device-lost `panic!` with a retry. | patched GPUI | Medium |

Fixes 1, 2 and 4 are small and address the main cause directly. Do them first and test before the others.

### 1.4 How to confirm it

**First problem: there is no log file.** The app says warnings go to `rustyfiles.log` (`i18n_en.rs` line 1689), but no code writes that file. Messages go to `stderr` (`easydock/src/lib.rs` line 138), which a release build does not show or save. Add a real log file with a size limit, or every report of this kind stays guesswork.

Until then, close EasyShell and start it from PowerShell in its install folder, so the messages are kept:

```powershell
Start-Process .\EasyDock.exe -RedirectStandardError "$env:TEMP\easyshell.log"
```

Then sleep, wake, and search that file for:

- `falling back to Desktop Duplication` and `the capture session still cannot be made`: cause 1.1.
- `Explorer did not take a toolbar message`: Explorer is slow, cause 1.2.
- `DirectX devices successfully recreated`: a GPU reset.

For a quick comparison, turn the glass off for one run and repeat the test. Close EasyShell first:

```powershell
$env:RUSTYFILES_NO_BACKDROP = "1"; Start-Process .\EasyDock.exe -RedirectStandardError "$env:TEMP\easyshell-noglass.log"
```

If the lag goes away, the glass engine is the cause. If it stays, look at the tray relay first.

If none of the lines appear and the lag stays, the cause is something this audit did not find, and a Windows performance trace of the first two minutes is the next step.

## 2. Widgets

Mockup with all themes, next to today's design: [widgets-redesign.html](widgets-redesign.html). It uses sample data and was drawn in a browser, not in EasyShell. No screenshot of the real widgets was available.

### 2.1 Why they look weak

- **Text is too small.** Most widget text is 8.5-10 px, while the rest of the app uses 13 px. There are 11 text sizes in total.
- **No shared grid.** Heights are 136, 146, 148, 154 and 162 px, so cards never line up.
- **Controls cover the content.** The "Pin" and "Drag to move" labels sit on top of the month name, city and totals.
- **Colours are hard-coded** in the widget code, separate from the app's themes. The two already differ in the Emperor theme.
- **Low contrast** in Translucent and Emperor. The computed values fall below the 4.5:1 target for small text.

### 2.2 Bugs found on the way

All are in `crates/easydock/src/dock/mac_widgets.rs` unless noted.

| Bug | Effect |
|---|---|
| A widget that sits directly above the desktop is told to go behind itself (`rf-win/src/dock/island.rs` lines 278-327). Windows answers "ok" and does nothing. | The widget ignores its new place and size. Seen in the test copy, where all six kept a default window size, and repeated with a plain window outside EasyShell. |
| The widget's X handler and drag code leave `dragging` set if a widget goes away while it is dragged (`dock/widgets.rs`) | The other widgets stop updating until a restart |
| Pin and Desktop buttons in the notification drawer save the setting but do not refresh the desktop (`notif_view.rs` lines 806 and 864) | The widget does not appear or go away until something else refreshes it |
| Moving to a screen with another scale places a widget as an always-on-top window (`island.rs` lines 144-149) | A desktop widget can cover other windows |
| Weather prints the code's internal name (line 921) | Shows "PartlyCloudy" instead of "Partly cloudy" |
| Missing weather is treated as code 0 (line 919) | A sun and "Clear" appear next to "--°" |
| Screen Time axis labels are spread edge to edge (line 809) | "6 PM" sits at the end of the day, so bars are read at the wrong hour |
| Today so far is compared with all of yesterday (`rf-win/src/sysstatus/screentime.rs` line 208) | Every morning shows a large false drop |
| Batteries always draws four slots | A PC with no devices shows four empty rings |
| The week always starts on Monday | Ignores the Windows setting, although `first_day_of_week()` exists |
| The clock is always 12-hour and World Clock always 24-hour | Ignores the Windows setting |

### 2.3 Proposed design

- **Sizes:** small 164x164, medium 340x164, large 340x340, 12 px gap, 16 px padding, 20 px corners.
- **Type:** one large value per widget. Names 13 px, supporting text 11 px, nothing smaller. Two weights.
- **Colour:** one token set per theme. Accent for the main data, red only for a low battery.
- **Weather:** the medium card keeps temperature, high and low, rain and six hours. Humidity, wind and UV move to the large card.
- **Moving and pinning:** controls appear only in an edit mode. A right-click menu holds size, configure and remove.
- **Click:** opens the matching panel. Today a click does nothing.
- **Kept:** the battery rings and the clock's seconds ring, because the README presents both as features.

### 2.4 Cost of the current widgets

With the clock or World Clock on the desktop, every pinned widget is redrawn once a second (`dock/widgets.rs` lines 333-366). Six widgets make about 360 redraws a minute. Each widget also listens to all system state, so a volume or network change redraws every one of them.

If each widget redraws only when its own content changes, that falls to about 63 a minute with the seconds ring and about 4 without it. These are counts from the code, not measurements.

### 2.5 New widgets

Each one uses data EasyShell already reads. All are drawn in the mockup, except Photo.

| Widget | Shows | Data source today |
|---|---|---|
| Up next | The next events, with time left | `cal_feed::events` |
| To do | Open `[ ]` lines from EasyNote, ticked in place | EasyNote |
| System | Processor, memory and GPU | `sysmon` |
| Network | Name, speed, last minute of traffic | `network`, `sysmon` |
| Focus timer | Time left, pause, next break | `cal_view.rs` |
| Quick controls | Wi-Fi, Bluetooth, Do Not Disturb, power mode | `toggles.rs` |
| Storage | Free space per drive | Drive list |
| Now Playing | Cover, title, controls | `media.rs` |
| Photo | One picture or a folder | New, small |

**Storage must change first.** The widget list has six fixed entries. Their on/off bits are kept in a `u8`, which has room for only two more. Positions are a fixed list of six. If that list gets another length, the old settings file no longer loads and **every user loses their widget layout**. Move to one record per widget (kind, size, place, monitor), read the old keys once, and test that with a real old file.

## 3. CPU, memory and battery

By adding up the timers in the code, EasyShell wakes the processor about 34 times a second when idle on mains power, and about 30 times on battery. Battery is barely better because the largest loops ignore the power state. Real figures need a Windows performance trace.

### 3.1 Savings that change nothing the user sees

| # | Problem | Fix | Effort |
|---|---|---|---|
| 1 | Hot corners checks the pointer 8 times a second even though it is off by default (`hot_corners.rs` lines 12 and 118) | Run the loop only when the feature is on | Small |
| 2 | EasyBar redraws its right side on almost every stats reading, because uptime and exact byte rates are compared (`sysstate.rs` line 22, `right.rs` line 211) | Compare only the rounded values on screen | Small |
| 3 | Desktop widgets redraw together every second (section 2.4) | Redraw each one only when it changes | Small |
| 4 | Split mode works out a slower battery interval, then ignores it (`host.rs` lines 2939 and 3092) | Return the computed interval | Small |
| 5 | The open Now Playing card redraws up to 30 times a second even when paused (`now_playing.rs` line 303) | Redraw on events when nothing plays | Small |
| 6 | Each media position update counts as a change, because its timestamp is compared (`media.rs` line 127) | Leave the timestamp out | Medium |
| 7 | Most loops keep ticking while the PC is locked or the display is off | One shared wait that stops them all, released in order at wake | Medium |

Number 7 also supports fix 6 in section 1.3.

### 3.2 Savings in the patched GPUI

These are in the separate `gpui-pre-windows` repository, so they need write access there or your own copy.

- **One redraw costs about a second of work.** After any frame, the display-sync thread keeps running at the screen's refresh rate for about 1 s. Stopping after 2-3 frames when nothing is animating would make every other needless redraw much cheaper. The risk is a small hitch at the start of an animation.
- **GPU load is sampled twice a second and never used** by the dock, which is fixed to GPU rendering. Stop sampling unless automatic mode is on.

Both were checked in the exact revision the project uses (2db16da).

### 3.3 Memory

Issue #4 on GitHub records about 229 MB for the dock and 114 MB for the Hub on an earlier version. The Hub closes fully when its window closes, so its memory is returned.

- **Pop-ups stay in memory for good after the first use** (`dock/popup_win.rs`). Each keeps its drawing buffers: a 400x600 pop-up at 150 % scale holds about 6.5 MB. Free them after a few minutes hidden. The next open will be slightly slower.
- **The clean-up of cached images looks incomplete.** Album art may build up over time. Measure memory across about 100 track changes before changing anything.
- **Language files:** about 10.5 MB is embedded in each program, though only the active language is loaded. Compressing them mainly reduces download size.

### 3.4 Leave as it is

These are already done well: slower timers on battery, no drawing of covered glass, capture closed after 5 s without use, and event-driven audio, network and power updates.

## 4. Hub

### 4.1 Controls that do nothing or mislead

| Control | What the code does |
|---|---|
| Icon Style | Saved, but nothing in the dock reads it. The README lists it as a feature. |
| Show All Fixed Drives | Has no effect. Only drive C: is read. |
| GPU Fan % Readout | Passed to the stats panel, which ignores it. |
| EasySleep Shield "Armed" | Fixed text. It checks nothing, and it promises no wake lag. |
| EasyAwake | The Hub and the bar each keep their own state, so the two can disagree. |
| Conservation and Rapid Charge | Still clickable on PCs that are not Lenovo, where they cannot work. |

### 4.2 Main problems

1. **Search misses most settings.** It uses a separate hand-written list. The box itself suggests "snow", which finds nothing. Hot corners, Alt+Tab, Win key, opacity and corner radius are also missing.
2. **The keyboard hardly works.** Navigation items, presets and theme tiles cannot take focus, and buttons show no focus mark. The Tab key probably does nothing. This needs a live test.
3. **Errors are silent.** If saving settings fails, the user is not told.
4. **Reset is risky.** Reset Defaults has no confirmation or undo, and it leaves theme, widgets and hot corners unchanged. The undo snapshot is lost when the Hub closes.
5. **One page holds nearly 100 controls**, half of them under "Advanced".
6. **Important settings are missing.** Weather city, calendar link and language have no control in the Hub. The first two need a hand edit of the settings file, so weather is empty for a new user.
7. **Unclear words** such as "PT0S", "LogonTrigger" and "D3cold NVMe guard".
8. **English only.** 43 language files exist, but the Hub's own text is not translated.
9. **The window opens at 1080x780**, which is taller than a 1366x768 screen, and it does not remember its size.

### 4.3 Proposed Hub

Ten short pages in place of five long ones: Home, Appearance, Bar, Dock and edge panel, Start and search, Widgets, Shortcuts and corners, Notifications and sound, Power and stats, System.

Build the pages and the search from one table of settings. Every setting then appears in search, and per-setting reset and a "changed" mark need little extra work. Home should show real state: whether the dock is running, the last wake, the last crash, and any setup still to finish.

## 5. Features

### 5.1 Existing features to improve

| Feature | Gap |
|---|---|
| EasySnip | Captures only the main monitor. No window mode, delay or annotation. |
| EasyNote | Writes straight over the file and ignores errors, while the footer says "Auto-saved". A crash during a save can lose the note. |
| EasyClip | Opens the Windows clipboard list. EasyShell's own clipboard panel is written but nothing opens it. |
| EasyPocket | Items are lost on restart. |
| Hot corners | Work on one monitor only. |
| EasyStats | Power, clock and fan readings are for NVIDIA only. |
| EasyBattery | Charge limits work on Lenovo only. |
| Edge panel | Issue #5, opening and closing on its own, is still open. Some protection has been added since. It was not tested here. |

### 5.2 New features worth adding

| # | Feature | Why | Effort |
|---|---|---|---|
| 1 | Log file, crash report and "Copy diagnostics" | Nothing is recorded today | Small |
| 2 | Restart after a crash, with a limit | EasyShell stays closed after a crash | Medium |
| 3 | First-run setup: layout, theme, weather city, startup | New users get empty weather and no guide | Medium |
| 4 | Automatic battery profile | Saves power when unplugged, unchanged on mains | Small to medium |
| 5 | Update check | Releases are zip files that users must find themselves | Medium |
| 6 | Own clipboard history with pins | Mostly written already | Small |
| 7 | Snip on all monitors, with window mode, arrow and blur | Closest gap to the Windows tool | Medium to large |
| 8 | Next meeting on the bar | The calendar reader already exists | Small to medium |
| 9 | Settings export and import | Useful for a new PC and for bug reports | Small |
| 10 | Saved window layouts | Snapping exists, but nothing is remembered | Medium |

## 6. App closes when a widget is removed

### 6.1 Result

The crash was **not reproduced**, so its cause is not proven. The code does contain a fault that makes the whole shell close after a settings change, and removing a widget is one such change. That is the best match found.

### 6.2 Most likely cause: the dock is told to stop

1. The setting `dock_enabled` is **off by default**.
2. At start, the dock turns it on for itself, but only in memory (`easydock/src/lib.rs` line 161). The settings file is not updated.
3. The Hub reads the file once when it opens. If the key is missing, it believes the dock should be off.
4. Any change in the Hub, including removing a widget, then runs `control::sync_process`. It compares "should be off" with "is running", and sends Stop (`control.rs` lines 416-456).
5. The dock closes in the normal way. To the user this looks like a crash.

The dock can also stop itself when it reads the file again and finds the switch off (`dock/host.rs` lines 3331-3338).

**What does not fit yet:** this would happen with any Hub change, not only with removal, and it goes away once the dock has saved its own settings. If removal is the only trigger on an affected PC, there is a second cause.

### 6.3 What was tested

A test copy opened the real widget windows and removed all six, one at a time. Panics were set to end the program, as in the release.

| Way of removing | Result |
|---|---|
| Click on the X, first to last | All removed, no crash |
| Click on the X, last to first | All removed, no crash |
| Settings change, as the Hub sends it | All removed, no crash |
| Notification drawer button | No crash, but the widget stayed (section 2.2) |

The test ran without the dock's own bars, without the glass engine, and with simulated clicks. A crash that needs any of those would not show up.

An older bug did close the whole app whenever any widget or pop-up closed. Commit 467ac6d fixed it on 2026-12-23. That fix is in v1.0.4, v1.0.5, v1.0.6, v1.0.7-beta and v1.0.10-beta. **Check the version on the affected PC first:** an older one still has that bug.

### 6.4 Fixes

| # | Change | Where |
|---|---|---|
| 1 | Save `dock_enabled = true` when the dock starts normally | `lib.rs` |
| 2 | Send Stop only when the user changed that switch, not after every setting | `control.rs`, `settings.rs` |
| 3 | Make the Hub follow changes in the file | `settings_app.rs` |
| 4 | In the X handler, wait until the click has finished before closing the window | `dock/widgets.rs` near line 605 |
| 5 | Closing a window that is no longer in the list ends the program (`unwrap`). Ignore it instead. | patched GPUI, `platform.rs` line 1399 |
| 6 | Clear `dragging` when a widget closes | `dock/widgets.rs` |

Fixes 4 to 6 remove weak points on the same path. None of them was shown to cause the crash.

### 6.5 How to prove it

Close EasyShell, start it as in section 1.4 so messages are kept, and remove a widget. Then look for this line in the file:

- `shell host exits: a stop message arrived` or `the Dock's switch is off`: cause 6.2.
- `shell host exits: a panic`: a real crash, and the line says where.
- No such line: Windows or the graphics driver ended the program.

## 7. More bugs

### 7.1 Can freeze, close or lose data

| # | Bug | Where |
|---|---|---|
| 1 | If a volume or brightness pop-up is due to hide while the PC is going to sleep or waking, its loop runs without a pause and uses one full core. This can add to the lag in section 1. | `osd.rs` near 585 |
| 2 | A calendar event with an unusual date text can close the app | `ical.rs` 330 |
| 3 | If the note file cannot be read, EasyNote starts empty and saves over it | `quick_note.rs` 90-108 |
| 4 | A damaged screen time file is replaced, and the history is lost | `screentime.rs` 71-88 |
| 5 | EasyBattery's Heat Guard stops charging at 40 °C and never turns it on again. It also works only while the panel is open. | `sysmon_panel.rs` |
| 6 | An open Hub writes its old widget list over newer changes made on the desktop | `settings_app.rs` 1150 |
| 7 | Likely: two quick setting changes can be saved in the wrong order | `settings.rs` 3354-3367 |
| 8 | Likely: Launch / Restart Shell can leave no shell running if the old one needs over 2 s to close | `control.rs` 136-153 |
| 9 | Copied text over 8192 characters is cut without a message | `clipboard.rs` 219 |
| 10 | Likely: if another program holds the clipboard for a moment, that copy is missing from history | `clipboard.rs` 179, 188 |

### 7.2 After sleep

| # | Bug | Where |
|---|---|---|
| 11 | After a graphics reset, the glass keeps drawing targets from the old device | `engine.rs` 1229, 2214 |
| 12 | A second sleep within 600 ms of waking can lose the next wake signal | `power_lifecycle.rs` 51-58 |
| 13 | Network, media and Wi-Fi changes during sleep or lock are dropped, so old values can remain | `network.rs` 288, `media.rs` 408, `wifi.rs` 454 |
| 14 | Likely: one Windows shell call that hangs blocks all the others | `sta.rs` |

### 7.3 Wrong behaviour

| # | Bug | Where |
|---|---|---|
| 15 | Some Hub settings do nothing until a restart: clock seconds, compact when maximised, desktop strip, spring sliders, Recycle Bin | `host.rs`, `apply_reloaded` |
| 16 | The X on the weather pop-up does not close it. Esc in EasyPocket and EasyNote likely has the same fault. | `weather_view.rs` |
| 17 | Stats and Now Playing open with the main screen's size and scale on a second screen | `sysmon_panel.rs` 244, `now_playing.rs` 133 |
| 18 | Hot corners use the area without the taskbar, not the real screen corner | `hot_corners.rs` |
| 19 | Weather by the hour uses the PC's hour with the city's time zone | `weather.rs` 214-222 |
| 20 | Several EasyBattery texts show broken characters | `sysmon_panel.rs` 512-561 |
| 21 | Cancelling a text scan closes the next EasySnip | `snip.rs` 314 |
| 22 | If saving settings fails, nothing is shown | `settings.rs` 3275-3292 |
| 23 | Notification placement keeps using an old Windows process after that process restarts | `toastpos.rs` 63-79 |
| 24 | Likely: the music bars stay flat after the sound output changes | `spectrum.rs` |

### 7.4 Rust linter

`clippy` ran over all crates (libraries and programs) and finished with no errors. It gave about 280 warnings, nearly all about style. It found none of the bugs above, so a clean linter run does not mean these are fixed.

## 8. Now Playing

Working mockup: [now-playing-redesign.html](now-playing-redesign.html). It shows the bar, the card in three themes, two desktop widgets, and today's card for comparison.

### 8.1 What holds it back

- The cover is 76 px, and the smallest text is 8.5 px.
- The bars are partly fake. The three bars on the cover always follow a fixed wave, and the 30 below do the same when there is no sound.
- The "LIVE" label only means "playing".
- The track line takes a click but no drag.
- Shuffle and repeat are shown even when the player does not support them.
- With several players open, the user steps through "1/3" and cannot pick by name.
- No keyboard use, no output or volume per player, and no movement when the track changes.
- The bar's button disappears 1.5 s after pause, so music cannot be resumed from there.

### 8.2 New design

| Part | Change |
|---|---|
| Look | Cover 132 px. The card takes its colour from the cover, checked for contrast. Emperor keeps gold. |
| Movement | The card grows out of the bar button. Skipping slides the cover in the direction of the skip. Pausing lets the cover and bars settle. |
| Track line | Draws the loudness actually heard, so quiet and loud parts are visible. Drag to seek, with the time shown. |
| Keyboard | Space plays or pauses, left and right move 5 s |
| Useful | Pick the player by name, volume for this player, choose the sound output, sleep timer, click the cover to open the player |
| Honest | Unsupported buttons are off. No "LIVE" label, no fake bars. |
| Battery | No redraw while paused. All movement follows the app's animation setting. |
| Desktop | Small and medium widgets with the same look |

One limit: EasyShell hears all sound from the PC, not only the player, so another program's sound also shows in the track line.

## 9. User experience by feature

| Feature | Main problems | Improvement |
|---|---|---|
| EasyNote | Opens without the cursor in it. No selection, undo or moving through text. Trash clears at once. One note only. | Use the text box that Start already uses. Undo for Trash. Several notes. |
| EasySnip | Selection cannot be adjusted. "Saved" does not say where. Copy Hex can take the wrong colour. | Drag handles, Enter, Ctrl+C and Ctrl+S, magnifier, "Open folder" |
| EasyClip | If Windows' list does not open, nothing is said. The app's own list is unused. | See the decision in PLAN.md |
| EasyPocket | The bar button takes no drops. Clear has no undo. The limit of 24 is silent. | Drop on the button, undo, file icons, message at the limit |
| Hot corners | Work over full-screen apps, with no sign before they act | Ignore full screen, short cue, delay setting, more actions |
| EasyStats | One click ends a program without asking. Chart has no scale. Badge can show disk space as if it were load. | Ask first, add a scale, separate disk space. Show fan, disk temperature and GPU memory, which are already read. |
| EasyBattery | Status messages are never drawn. Buttons stay on where they cannot work. | Show the messages, explain what is unsupported, add time left, mark estimates |
| Volume and brightness pop-up | Says "Copy Failed OFF" and "Next Space ON" for one-time events | Separate success and error styles, name of the space, no flicker |
| Weather | No forecast unless the Weather widget is on. No condition name or update time. | Load it when opened, units setting, outside click and Esc close it |
| Calendar | Focus timer runs slow and ends silently. A broken calendar link shows "No events". | Real clock time, a notification, a clear error, working "+N more" |
| Notifications | Cannot clear one app. Text is cut at three lines. | Group by app with clear and count, expand text |
| Dock | Failed start only shakes. No name on idle apps. Unpin has no undo. | Say why, show names, undo |
| App menu | No window list. End task acts at once. | Window list, mark and confirm End task |
| Previews and Alt+Tab | Windows that do not fit are left out silently | "+N more", app names, minimised mark |
| Start and search | The box promises file search that does not exist. The calculator is written but not connected. | Connect the calculator, then add files or change the text |
| Control centre | Failed Wi-Fi and Bluetooth connections say nothing. Four tiles only open Windows Settings. | Show the reason, mark tiles that open Settings |
| EasyBar | Missing tooltips. Clicking the app title minimises the window. | Tooltips everywhere, a menu on the title |
| Tray | Keyboard mode is written but not connected. Hiding works only by drag. | Connect it, add "Hide" to the menu, show a count |
| Eject | USB hard disks are not listed. Every failure says "in use". | List them, give the real reason, confirm success |
| First run | None. Alt+Tab and the Windows key are replaced without a word. | Short setup with a clear choice |

**One shared fix covers much of this:** a common pop-up frame with the same Esc, outside click, movement and closing rules, and one common way to show an error.

## 10. What was not checked

- No measured figures for lag, CPU, battery or memory.
- The full shell was not run, because it replaces the taskbar. All mockups were drawn in a browser, not in EasyShell.
- Not reviewed: most of `rf-shellguard`, file copy and jump lists, wallpaper memory, the inner parts of the Alt+Tab switcher, and parts of the largest dock files.
- Needs a live test: Tab key in the Hub, screen readers, a second monitor with a different scale, HDR screenshots, and dragging in the Now Playing mockup.
