# Progress against PLAN.md

State on 2026-12-26, branch `claude'plan`, pushed to GitHub. Pull requests #22 and #23 merged it into `main` up to row 8.10
(`a2cba06`). Everything after that commit is on the branch only.

**Nothing here has been run as a live shell.** Every change was compiled and, where the logic can be tested, covered by
unit tests. The dock, the widgets, the pop-ups and the Hub have not been looked at on screen, and no real sleep and wake
cycle has been measured. The "Done when" checks in the plan that need a screen or a measurement are all still open.

## Done

| Plan rows | What |
|---|---|
| Phase 1 | Log file with a size limit; "Copy diagnostics" in the Hub |
| 2.1 to 2.6, 2.9 to 2.11 | Widget removal and settings crashes, safe calendar dates, restart after a crash |
| 3.1 to 3.6, 3.8 to 3.11 | Wake from sleep: capture delay and retries, frame cap, busy loops, hung shell calls, stale readings |
| Phase 4 | No more lost notes, screen time, settings or clipboard text; Heat Guard |
| 5.1 to 5.6, 5.8 | Less idle CPU, fewer redraws, album art released |
| 6.2 to 6.4 | One message style with reasons and Undo; a real text box in EasyNote; names on the bar's buttons |
| Phase 7 | One record per widget, three sizes, new look, right-click menu and click actions, nine new widgets |
| Phase 8 | New Now Playing card, movement, seeking, player list, per-player volume, sleep timer, control centre |
| Phase 9 | Every row from 9.1 to 9.18 |
| Phase 10 | One table of settings, ten pages, search, keyboard use, window size, the shell's state on Home |
| Phase 11 | First-run setup, battery profile, next meeting on the bar, export and import, update check, EasySnip window mode, arrows and blur, window layouts |

Audit bugs 15, 18, 19, 21, 23 and 24 are fixed.

## Partly done

| Plan row | Done | Left |
|---|---|---|
| 6.1 | Esc, X and clicks close the pop-ups that did not; three pop-ups use the right screen scale | One shared pop-up frame |
| 6.5 | No text under 11 px; the widgets share one type scale | One set of colours for widgets, Now Playing and pop-ups |
| 10.8 | No internal names; the Hub's pages are translated | Some Hub texts are still English only (preset names, bar module names, widget names), as are the EasySnip buttons and EasyBattery |

## Not done

- **3.7** one wake order. The loops already start at different times; changing it needs real sleep measurements.
- **5.7** free hidden pop-up memory. Needs measuring first.
- **2.7, 2.8, 5.9** and the other rows marked **G**: they need the patched GPUI, which is in another repository.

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

- Ten sleep and wake cycles on mains and ten on battery (Phase 3), and idle CPU and memory before and after (Phase 5).
- Every Phase 9 row with mouse only, keyboard only, animations off, light and dark theme, and a second screen.
- The Hub at 1366x768, with Tab and Shift+Tab.

## Tests

Run per crate with the test build of each library, `EASYDOCK_NO_DOCK=1` and a separate `EASYDOCK_CONFIG_DIR`.

| Crate | Passed | Failed | Ignored |
|---|---|---|---|
| easydock | 733 | 8 | 1 |
| rf-win | 2156 | 6 | 35 |
| rf-core | 383 | 0 | 1 |
| rf-glass | 186 | 0 | 0 |
| rf-shellguard | 289 | 0 | 0 |

The `easydock` tests did not compile before this branch; commit `2bc8a7d` fixes that. 13 of the 14 failing tests also
failed at `2bc8a7d`, before any fix. The other is `tasklist::tests::notices_a_new_window_quickly` in rf-win, a timing
test in a file this branch does not change; it passed in one of three further runs on battery.

## History

Every commit from `a4acc49` on was also built on its own. All 49 up to the 11.7 round build.

Commits up to `a4acc49` that did not build on their own were rebuilt before anything was pushed: three wake commits
(3.1, 3.5, 3.2) and two of 5.5 and 5.6. The final files were not changed by either rebuild.
