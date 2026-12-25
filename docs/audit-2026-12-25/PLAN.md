# EasyShell plan

Based on v1.0.10-beta, 2026-12-25. This is the one plan to work from: it joins the first audit with everything found later. Causes and evidence are in [AUDIT.md](AUDIT.md). Designs are in [widgets-redesign.html](widgets-redesign.html) and [now-playing-redesign.html](now-playing-redesign.html).

Nothing here has been built yet.

## Overview

| Phase | Goal | Size | Needs |
|---|---|---|---|
| 1 | Be able to see what went wrong | Small | - |
| 2 | Stop the app closing | Small | 1 |
| 3 | Remove the lag after sleep | Medium | 1 |
| 4 | Stop losing data | Small | - |
| 5 | Use less CPU and battery | Small to medium | - |
| 6 | Shared parts: pop-up frame, messages, text box | Medium | - |
| 7 | Widgets: new design and new widgets | Large | 2, 5 |
| 8 | Now Playing | Medium to large | 6 |
| 9 | Better use of every feature | Large, in small pieces | 6 |
| 10 | Hub | Large | 2, 6 |
| 11 | New features | Pick one at a time | 6, 10 |

**First release: phases 1 to 4.** They fix the reported crash path and lag, and add no new design. Phases 5 to 8 make the second release, 9 to 11 the ones after.

Keep each row below as its own small pull request, so a problem can be traced and undone.

## Decisions needed from you

| # | Question | Suggestion |
|---|---|---|
| 1 | EasyClip: keep opening the Windows list, or use EasyShell's own? | Own list. It is mostly written, and it can have search and pins. Keep Win+V as the fallback. |
| 2 | Lyrics in Now Playing? This sends song and artist names to an outside service. | Leave out for now. If added, off by default. |
| 3 | Should Alt+Tab and the Windows key be replaced on a new install? | Ask in the first-run setup |
| 4 | Can you change the `gpui-pre-windows` repository? Rows marked **G** need it. | Make your own copy if not |

## Phase 1: See what went wrong

| # | Task | Where | Done when |
|---|---|---|---|
| 1.1 | Write a log file with a size limit, and keep the previous one | `easydock/src/lib.rs` | The file holds the "shell host exits" line after a normal stop and after a forced panic |
| 1.2 | "Copy diagnostics" in the Hub: version, Windows build, graphics card, last exit, last wake. No personal file names. | `settings_app.rs` | The text can be pasted into a GitHub issue |

## Phase 2: Stop the app closing

| # | Task | Where | Done when |
|---|---|---|---|
| 2.1 | Save `dock_enabled = true` at a normal start | `lib.rs` | With no settings file, start the dock, open the Hub, change any setting: the dock keeps running |
| 2.2 | Send Stop only when the user changed that switch | `control.rs`, `settings.rs` | Test: a widget change never gives a Stop step |
| 2.3 | Hub follows the settings file | `settings_app.rs` | A widget removed on the desktop shows as off in an open Hub, and stays removed |
| 2.4 | Close a widget after its click has finished, and clear `dragging` | `dock/widgets.rs` | Remove all widgets by click and during a drag: the rest keep updating |
| 2.5 | Drawer buttons refresh the desktop | `notif_view.rs` | The widget appears and goes away at once |
| 2.6 | Do not place a widget behind itself: keep its order when it is already above the desktop | `rf-win/src/dock/island.rs` | A new widget takes the right place and size on an empty desktop |
| 2.7 | Ignore a close for an unknown window **G** | patched GPUI | No `unwrap` on that path |
| 2.8 | Retry after a lost graphics device instead of ending the program **G** | patched GPUI | A forced driver reset leaves the shell running |
| 2.9 | Read calendar dates safely | `ical.rs` | Test with a non-English date text |
| 2.10 | Wait for the old shell to end before starting the new one | `control.rs` | Restart works when closing takes 5 s |
| 2.11 | Restart after a crash, at most 3 times in 5 minutes | new, small | A forced crash brings the shell back, repeated crashes stop with a message |

**Check on an affected PC:** remove a widget and read the log. If the line says "a panic", the cause is a different one, and the line says where. Fix that before the release.

## Phase 3: Lag after sleep

Do 3.1 to 3.4 first, then test before going on.

| # | Task | Where | Done when |
|---|---|---|---|
| 3.1 | Wait 1.5-2 s after wake, and for the desktop, before opening the screen capture | `engine.rs` | The log shows the wait on every wake |
| 3.2 | A capture that breaks goes through the same retries as one that fails to open | `engine.rs` | One break no longer starts the heavy mode |
| 3.3 | Cap the heavy mode at 60 fps, 30 on battery | `capture.rs` | Measured frame rate |
| 3.4 | Pause in the volume pop-up loop during sleep and wake | `osd.rs` | Change the volume, then sleep: no core at 100 % after wake |
| 3.5 | No heavy mode for 60 s after wake. Keep the last picture and retry. | `engine.rs`, `retry.rs` | The log shows no fallback in the first minute |
| 3.6 | Shorter limit for Explorer's tray after one timeout, and no efficiency mode on that thread | `trayhost/win.rs` | Tray icons update while Explorer is slow |
| 3.7 | One wake order in place of many fixed delays | `power_lifecycle.rs`, `host.rs` | One layout pass, tasks start one after another |
| 3.8 | Clear old glass targets after a graphics reset | `engine.rs` | Glass returns after a forced reset |
| 3.9 | Never lose a wake signal after two quick sleeps | `power_lifecycle.rs` | Unit test |
| 3.10 | Read network, media and Wi-Fi again after wake and unlock | `network.rs`, `media.rs`, `wifi.rs` | Values are right after changing network during sleep |
| 3.11 | One hung Windows shell call must not block the others | `sta.rs` | Test with a call that never returns |

**Check:** 10 sleeps on mains and 10 on battery, on one laptop and one PC with two screens. Record a Windows performance trace of the first two minutes, before and after.

## Phase 4: Stop losing data

| # | Task | Where | Done when |
|---|---|---|---|
| 4.1 | EasyNote: write to a new file, then swap. Never save over a file that could not be read. | `quick_note.rs` | Ending the program during a save keeps the old note |
| 4.2 | Screen time: keep a copy of a damaged file | `screentime.rs` | Test with half a file |
| 4.3 | Save settings in order, through one worker | `settings.rs` | Test with 100 quick changes: the last one wins |
| 4.4 | Show a message when saving fails | `settings.rs` | Tested with a read-only folder |
| 4.5 | Clipboard: keep long text, and try again when another program holds it | `clipboard.rs` | 100,000 characters come back complete |
| 4.6 | Heat Guard: turn charging on again at 38 °C, and work with the panel closed | `sysmon_panel.rs` | Test with given temperatures |

## Phase 5: CPU, battery and memory

No feature or visual quality is lost.

| # | Task | Where | Done when |
|---|---|---|---|
| 5.1 | Hot corners loop runs only when the feature is on | `hot_corners.rs` | No checks while off |
| 5.2 | EasyBar redraws only when a shown value changes | `sysstate.rs`, `right.rs` | Redraw count on an idle PC |
| 5.3 | Each widget redraws only for its own data | `dock/widgets.rs` | About 63 redraws a minute with the seconds ring, against about 360 today |
| 5.4 | Split mode uses the slower battery interval it already works out | `host.rs` | Interval in the log |
| 5.5 | Now Playing does not redraw while paused, and time stamps do not count as changes | `now_playing.rs`, `media.rs` | No redraw while paused |
| 5.6 | One shared pause for loops while the PC is locked or the screen is off | several | No timer wakes while locked, except the needed ones |
| 5.7 | Free a pop-up's memory after a few minutes hidden | `popup_win.rs` | Memory falls again after opening each pop-up |
| 5.8 | Measure memory over 100 songs, then fix the album art cache if it grows | `now_playing.rs` | Memory stays level |
| 5.9 | Stop the display thread after 2-3 still frames, and stop unused GPU sampling **G** | patched GPUI | CPU after one redraw, before and after |

**Check:** idle CPU, wakes per second and memory for 10 minutes, before and after, on mains and on battery.

## Phase 6: Shared parts

These come before the feature work, because most features need them.

| # | Task | Used by |
|---|---|---|
| 6.1 | One pop-up frame: Esc, outside click, X, opening movement, reduced motion, correct screen and scale | Weather, EasyNote, EasyPocket, EasyClip, Stats, Battery, Now Playing |
| 6.2 | One message style: success, error with a reason, and Undo | Everything that fails silently today |
| 6.3 | Use the text box from Start in other places | EasyNote, EasyClip search |
| 6.4 | Tooltips on every bar button | EasyBar, tray, dock |
| 6.5 | One set of colours and text sizes per theme, smallest text 11 px | Widgets, Now Playing, pop-ups |

**Done when** the weather X, Esc in EasyNote and EasyPocket, and pop-ups on a second screen all work through 6.1.

## Phase 7: Widgets

### 7a. Storage first

| # | Task | Done when |
|---|---|---|
| 7.1 | One record per widget: kind, size, place, monitor | An old settings file loads with every widget in its old place. Test with files from v1.0.6 and v1.0.10-beta. |
| 7.2 | Keep the old keys for one release | Going back to the older version keeps the layout |

### 7b. Current widgets

| # | Task | Done when |
|---|---|---|
| 7.3 | Three sizes: 164x164, 340x164 and 340x340, 12 px gap | All cards line up |
| 7.4 | New look for Clock, World Clock, Weather, Batteries, Calendar and Screen Time | Matches the mockup in every theme, small text at 4.5:1 contrast |
| 7.5 | Fix wrong content: weather names, missing weather, screen time axis and comparison, empty battery slots, first day of week, 12 or 24 hours | One test per item |
| 7.6 | Right-click menu: size, settings, remove. Move and pin controls only in edit mode. | Nothing covers the content |
| 7.7 | A click opens the matching panel | All widgets |
| 7.8 | Undo after removing a widget | It returns to the same place |
| 7.9 | Keep the normal desktop layer when the screen scale changes | Widget never covers a window |

### 7c. New widgets, in this order

| # | Widget | Sizes | Why this order |
|---|---|---|---|
| 7.10 | Now Playing | S, M | Asked for most directly, shares work with phase 8 |
| 7.11 | Up next | M, L | Data is ready |
| 7.12 | System | S, M | Data is ready |
| 7.13 | To do | M, L | Needs 4.1 |
| 7.14 | Quick controls | M | Needs errors from 6.2 |
| 7.15 | Focus timer | S | Needs the timer fix in 9.10 |
| 7.16 | Network, Storage | S, M | Data is ready |
| 7.17 | Photo | S, M, L | The only one with new data |

A widget reads its data only while it is on the desktop, so an unused one costs nothing.

## Phase 8: Now Playing

| # | Task | Done when |
|---|---|---|
| 8.1 | New card: 132 px cover, larger text, colour from the cover | Matches the mockup. Contrast holds with white, black and very bright covers. |
| 8.2 | Remove the "LIVE" label and the fake bars. Turn off buttons the player does not support. | Tested with Spotify and a browser |
| 8.3 | Track line from the real sound, with drag to seek | Seeking lands within 1 s. Sound is read only while the card is open, and keeps working after the output changes. |
| 8.4 | Movement: grow from the button (about 220 ms), slide on skip (about 280 ms), settle on pause | No movement when animations are off, no redraw while paused |
| 8.5 | Pick the player by name | Works with three players open |
| 8.6 | Volume for this player, and choice of sound output | The Windows mixer shows the same value |
| 8.7 | Space and arrow keys, wheel to seek, click the cover to open the player | Works without a mouse |
| 8.8 | Sleep timer: 15 min, 30 min, end of track | Pauses on time |
| 8.9 | Keep the bar button after pause, so music can be resumed | Hidden only when the player closes |
| 8.10 | Open the same card from the control centre, on the correct screen | Works in every bar layout |

## Phase 9: Every other feature

Each row is a separate piece of work. The order puts misleading or risky controls first.

| # | Feature | Tasks |
|---|---|---|
| 9.1 | EasyStats | Ask before ending a program. Chart scale. Keep disk space out of the load badge. Show fan, disk temperature and GPU memory. |
| 9.2 | EasyBattery | Draw the status messages. Explain what the PC does not support. Fix broken characters. Time left, and a view for PCs without a battery. |
| 9.3 | App menu | List of windows. Mark End task and ask first. |
| 9.4 | Volume pop-up | Separate success and error styles. No ON or OFF for one-time events. |
| 9.5 | Control centre | Say why Wi-Fi or Bluetooth failed. Mark tiles that only open Windows Settings. |
| 9.6 | Start and search | Connect the calculator. Correct the search box text until files can be searched. Arrow keys follow what is on screen. Retry button. |
| 9.7 | Dock | Say why an app did not start. Names on idle apps. Undo for unpin. |
| 9.8 | Previews and Alt+Tab | "+N more", app names, minimised mark |
| 9.9 | Weather | Load on open. Correct city hour. Units, condition name and update time. |
| 9.10 | Calendar | Focus timer on real time, with a notification. Error for a broken link. Working "+N more". |
| 9.11 | EasyNote | New text box with undo. Undo for Trash. Several notes. |
| 9.12 | EasySnip | Adjust the selection. Enter, Ctrl+C and Ctrl+S. Magnifier with the correct colour. "Open folder". All screens. Fix the cancelled text scan. |
| 9.13 | EasyClip | Decision 1. Then search, pins, time and keyboard. |
| 9.14 | EasyPocket | Drop on the bar button. Undo. Message at the limit. Keep items after a restart. |
| 9.15 | Hot corners | Real screen corners, every screen. Ignore full-screen apps. Delay setting and more actions. |
| 9.16 | Notifications | Clear and count per app. Expand long text. Find the Windows process again after it restarts. |
| 9.17 | EasyBar and tray | Menu on the app title. Connect the tray's keyboard mode. "Hide" in the menu, count on the arrow. |
| 9.18 | Eject | List USB hard disks. Give the real reason for a failure. Confirm success. |

**Check for every row:** mouse only, keyboard only, animations off, light and dark theme, second screen.

## Phase 10: Hub

| # | Task | Done when |
|---|---|---|
| 10.1 | Finish or remove switches that do nothing: Icon Style, Show All Fixed Drives, GPU Fan, Sleep Shield. Turn off Conservation and Rapid Charge on PCs that cannot use them. One shared state for EasyAwake. | Every switch has an effect that can be seen |
| 10.2 | Settings apply at once: clock seconds, compact when maximised, desktop strip, springs, Recycle Bin | No restart needed |
| 10.3 | One table of settings that builds pages and search | A test fails if a setting is missing from search |
| 10.4 | Ten short pages: Home, Appearance, Bar, Dock and edge panel, Start and search, Widgets, Shortcuts and corners, Notifications and sound, Power and stats, System | No page needs long scrolling at 1366x768 |
| 10.5 | Add weather city, calendar link and language | No hand edit of the file is needed |
| 10.6 | Full keyboard use, visible focus | All pages work without a mouse |
| 10.7 | Reset asks first, covers everything, and can be undone after closing the Hub | Tested with theme, widgets and corners |
| 10.8 | Plain words, and translated text | No internal names such as "PT0S" |
| 10.9 | Fit small screens and remember the window size | 1366x768 |
| 10.10 | Home shows real state: dock running, last wake, last crash, setup left to finish | Uses 1.1 |

## Phase 11: New features

| # | Feature | Size |
|---|---|---|
| 11.1 | First-run setup: layout, theme, weather city, start with Windows, Alt+Tab and Windows key | Medium |
| 11.2 | Automatic battery profile | Small to medium |
| 11.3 | Next meeting on the bar | Small to medium |
| 11.4 | Settings export and import | Small |
| 11.5 | Update check | Medium |
| 11.6 | EasySnip: window mode, arrow and blur | Medium to large |
| 11.7 | Saved window layouts | Medium |

## Rules for every phase

- Run the existing tests, and add one for each fixed bug that can be tested without a screen.
- Try changes on a second Windows account or test PC first, because EasyShell replaces the taskbar.
- Test on Windows 11 with 100 %, 125 % and 150 % scale, and with two screens of different scale.
- Compare before and after with a measurement whenever a change is about speed or battery.

## Where to start

1. Do 1.1 and 2.1 to 2.6 as the first pull requests.
2. Give that build to a person who sees the crash, and read the log.
3. Go on with 3.1 to 3.4, and test sleep.
