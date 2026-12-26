# Progress against PLAN.md

State on 2026-12-26, branch `claude'plan`, pushed to GitHub. [TESTING.md](TESTING.md) lists what to check on a real PC. Pull requests #22 to #24 merged all of the
code (up to `98447f0`) into `main`, and the pre-release `v1.1.0-beta` was published from `main` the same day. Only the
commits to these documents after `98447f0` are on the branch alone.

**Nothing here has been run as a live shell.** Every change was compiled and, where the logic can be tested, covered by
unit tests. The dock, the widgets, the pop-ups and the Hub have not been looked at on screen, and no real sleep and wake
cycle has been measured. The "Done when" checks in the plan that need a screen or a measurement are all still open.

## Done

| Plan rows | What |
|---|---|
| Phase 1 | Log file with a size limit; "Copy diagnostics" in the Hub |
| 2.7, 2.8, 5.9 | In our own copy of GPUI (`vendor/gpui-pre-windows`): no crash on an unknown close or a lost graphics device, the display thread parks after 50 ms, GPU load read only in auto mode |
| 2.1 to 2.6, 2.9 to 2.11 | Widget removal and settings crashes, safe calendar dates, restart after a crash |
| 3.1 to 3.11 | Wake from sleep: capture delay and retries, frame cap, busy loops, hung shell calls, stale readings, one wake order with one layout pass |
| Phase 4 | No more lost notes, screen time, settings or clipboard text; Heat Guard |
| 5.1 to 5.8 | Less idle CPU, fewer redraws, album art released, unused pop-up windows freed after five minutes |
| 6.2 to 6.4 | One message style with reasons and Undo; a real text box in EasyNote; names on the bar's buttons |
| Phase 7 | One record per widget, three sizes, new look, right-click menu and click actions, nine new widgets |
| Phase 8 | New Now Playing card, movement, seeking, player list, per-player volume, sleep timer, control centre |
| Phase 9 | Every row from 9.1 to 9.18 |
| Phase 10 | One table of settings, ten pages, search, keyboard use, window size, the shell's state on Home, translated texts |
| Phase 11 | First-run setup, battery profile, next meeting on the bar, export and import, update check, EasySnip window mode, arrows and blur, window layouts |

Audit bugs 15, 18, 19, 21, 23 and 24 are fixed.

## Partly done

| Plan row | Done | Left |
|---|---|---|
| 6.1 | Esc, X and clicks close the pop-ups that did not; three pop-ups use the right screen scale; EasyClip, EasyPocket, EasyNote and Weather share one frame with an opening movement | Stats, Battery and Now Playing still have their own frames |
| 6.5 | No text under 11 px; the widgets share one type scale; the four cards share their button colours | Widgets and Now Playing keep their own colours |

## Choices made while building

The plan's own suggestions were used for its four decisions: EasyClip has its own list, there are no lyrics, and Alt+Tab
and the Windows key are asked about in the first-run setup.

- Dragging a widget still works without edit mode.
- A click on the weather widget switches to the large card; on screen time it opens the system panel.
- The nine new widgets are in one commit, not one each.
- A click on the app's name on EasyBar now opens a menu; it no longer minimises.
- EasyClip records copied text in memory while its button is on the bar. Text a program marks as private is skipped.
  Pins are not kept after a restart.
- EasyPocket keeps the paths of the files put in it in `pocket.json`.
- An EasySnip selection cannot cross from one screen to another.
- A window layout is kept for each set of screens, in `window-layouts.json`. Restoring moves open windows; it starts
  nothing, and leaves windows of programs that run as administrator.
- Settings export leaves the calendar link out.
- The focus timer's end is a pop-up of the shell with Windows' notification sound, not an entry in the Windows
  notification centre.

The widget-removal crash was not reproduced. Its most likely cause is fixed (2.1 and 2.2); the log will name any other.

## Still to check on a real PC

- The memory 5.7 frees and the CPU 5.9 saves have not been measured.
- Ten sleep and wake cycles on mains and ten on battery (Phase 3), and idle CPU and memory before and after (Phase 5).
- Every Phase 9 row with mouse only, keyboard only, animations off, light and dark theme, and a second screen.
- The Hub at 1366x768, with Tab and Shift+Tab.

## Tests

Run per crate with the test build of each library, `EASYDOCK_NO_DOCK=1` and a separate `EASYDOCK_CONFIG_DIR`.

| Crate | Passed | Failed | Ignored |
|---|---|---|---|
| easydock | 735 | 8 | 1 |
| rf-win | 2156 | 7 | 35 |
| rf-core | 383 | 0 | 1 |
| rf-glass | 186 | 0 | 0 |
| rf-shellguard | 289 | 0 | 0 |
| gpui-pre-windows | 37 | 1 | 0 |

The `easydock` tests did not compile before this branch; commit `2bc8a7d` fixes that. 13 of the 16 failing tests also
failed at `2bc8a7d`, before any fix. The other three:

- `tasklist::tests::notices_a_new_window_quickly` and `look::hook::tests::hook_work_under_one_ms` in rf-win are timing
  tests in files this branch does not change. The first passed in one of three further runs on battery, the second in
  five of five.
- `platform::tests::test_clipboard` in the GPUI copy uses the real Windows clipboard, which read back empty once. The
  code it tests is unchanged.

A release build of `EasyDock.exe`, `EasyDockHub.exe` and `easydock-shellguard.exe` succeeded.

## History

Every commit from `a4acc49` up to the 11.7 round was also built on its own: all 49 build. The later ones were checked
before each commit, except the unchanged GPUI copy, which holds the same source the project used before.

Commits up to `a4acc49` that did not build on their own were rebuilt before anything was pushed: three wake commits
(3.1, 3.5, 3.2) and two of 5.5 and 5.6. The final files were not changed by either rebuild.
