# Progress against PLAN.md

State on 2026-12-25, branch `claude'plan`. Commits are local only; nothing is pushed.

**Nothing here has been run as a live shell.** Every change was compiled and, where the logic can be tested, covered by
unit tests. The dock, the widgets and the pop-ups have not been looked at on screen, and no real sleep and wake cycle has
been measured.

## Done

| Plan rows | What |
|---|---|
| 1.1, 1.2 | Log file with a size limit; "Copy diagnostics" in the Hub |
| 2.1 to 2.6, 2.9 to 2.11 | Widget removal and settings crashes, safe calendar dates, restart after a crash |
| 3.1 to 3.6, 3.8 to 3.11 | Wake from sleep: capture delay and retries, frame cap, busy loops, hung shell calls, stale readings |
| 4.1 to 4.6 | No more lost notes, screen time, settings or clipboard text; Heat Guard |
| 5.1 to 5.6, 5.8 | Less idle CPU, fewer redraws, album art released |
| 7.5, 7.8 | Widget content fixes; Undo after removing a widget |
| 8.2, 8.9 | Now Playing: no "LIVE" label or made-up bars, unsupported buttons off, stays after pause |
| 9.3 (part), 9.4 | End task asks first; "done" and "failed" pop-ups |
| 10.2, 10.7 | Dock settings apply at once; reset asks first and can be undone |

Audit bugs 15, 18, 19, 21, 23 and 24 are fixed.

## Partly done

| Plan row | Done | Left |
|---|---|---|
| 6.1 | Esc, X and clicks close the pop-ups that did not; three pop-ups use the right screen scale | One shared pop-up frame |
| 8.3 | The bars follow the current sound output | Track line from the real sound, drag to seek |
| 8.7 | Space, arrows, Esc, wheel on the track line | Click the cover to open the player. The keys need the card to have been clicked; not tried live |
| 9.1 | Ask before ending a program; fan readings | Chart scale, disk space out of the load badge, disk temperature, GPU memory |
| 9.2 | Status messages drawn; broken characters | Explain unsupported features, time left, PCs without a battery |
| 9.3 | End task asks first | List of windows, mark on the line |
| 9.9 | Forecast starts at the city's hour | Load on open, units, condition name, update time |
| 9.10 | Focus timer on real time with a pop-up and sound; broken link message | "+N more" opens nothing |
| 9.12 | A cancelled text scan does nothing | The rest of the row |
| 9.15 | Real screen corners on every screen | Full-screen apps, delay setting, more actions |
| 9.16 | The notification banner process is found again after a restart | Clear and count per app, expand long text |
| 10.1 | Dead switches removed; GPU fan shown | Conservation and Rapid Charge on PCs without them; one shared EasyAwake state |
| 10.8 | Internal names replaced | Translated text |

The focus timer's end is a pop-up of the shell with Windows' notification sound, not an entry in the Windows
notification centre.

## Not done

- **3.7** one wake order. The loops already start at different times; changing it needs real sleep measurements.
- **5.7** free hidden pop-up memory. Needs measuring first.
- **2.7, 2.8, 5.9** and the other rows marked **G**: they need the patched GPUI, which is in another repository.
- **6.2 to 6.5** shared message style, text box, tooltips, 11 px text.
- **7.1 to 7.4, 7.6, 7.7, 7.9 to 7.17** widget storage, new look, menu, click actions and the new widgets.
- **8.1, 8.4, 8.5, 8.6, 8.8, 8.10** the new Now Playing card, movement, player list, per-player volume, sleep timer.
- **9.5 to 9.8, 9.11, 9.13, 9.14, 9.17, 9.18**.
- **10.3 to 10.6, 10.9, 10.10** and **Phase 11**.

The visual rows (7.4, 8.1, 8.4) should be built while looking at them, which means running the dock. It takes the
Windows taskbar's place while it runs.

## Tests

Run per crate with `cargo test --locked -p <crate> --lib --no-fail-fast`, `EASYDOCK_NO_DOCK=1` and a separate
`EASYDOCK_CONFIG_DIR`.

| Crate | Passed | Failed | Ignored |
|---|---|---|---|
| easydock | 697 | 8 | 1 |
| rf-win | 2150 | 6 | 35 |
| rf-core | 383 | 0 | 1 |
| rf-glass | 186 | 0 | 0 |
| rf-shellguard | 289 | 0 | 0 |

The `easydock` tests did not compile before this branch; commit `eeed004` fixes that. The failing tests are the same ones
that failed at `eeed004`, before any fix.

## History

Commits that did not build on their own were rebuilt on this branch before anything was pushed: three wake commits
(3.1, 3.5, 3.2) and two of 5.5 and 5.6. The final files were not changed by either rebuild.
