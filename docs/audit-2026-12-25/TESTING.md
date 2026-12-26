# Testing on a real PC

For the `claude'plan` branch. `main` holds the same code, with the version set to 1.1.0-beta, so the same list fits the
`v1.1.0-beta` release. None of it has been run as a live shell: it was built and unit-tested only. What each
item covers is in [PLAN.md](PLAN.md), and the state of each row is in [PROGRESS.md](PROGRESS.md).

EasyShell hides the Windows taskbar while it runs. Test on a second Windows account or a spare PC if you can.

## 1. Build

```powershell
git fetch origin
git checkout "claude'plan"
git pull
cargo build --release --workspace --bins
```

The programs are in `target\release`: `EasyDock.exe`, `EasyDockHub.exe` and `easydock-shellguard.exe`. Keep the three in
one folder.

## 2. Before you start

- Close any EasyShell or EasyDock that is already running.
- Use a settings folder of its own, so your normal settings stay as they are and the first-run setup appears. Run this in
  the same PowerShell window, before starting the program:

```powershell
$env:EASYDOCK_CONFIG_DIR = "$env:USERPROFILE\EasyShell-test"
```

```powershell
.\target\release\EasyDock.exe
```

To get the Windows taskbar back, any one of these:

- In the Hub: **Restore the Windows taskbar** in the sidebar, or turn **EasyShell on** off on the System page.
- In a terminal:

```powershell
.\target\release\easydock-shellguard.exe --restore-taskbar
```

## 3. The two reported problems (do these first)

**Removing a widget** (it used to close the app)

- [ ] Add every widget from the drawer, then remove them one by one with the right-click menu.
- [ ] Remove one while dragging another. Remove all of them.
- [ ] With the Hub open, remove a widget on the desktop: the Hub shows it as off, and it stays removed.
- [ ] After each step the bar and the other widgets keep updating. Undo puts a removed widget back.

**Lag after sleep**

- [ ] 10 sleeps on mains and 10 on battery. Right after each wake: does the pointer, the Start panel and typing feel
      normal? Note the seconds until it does.
- [ ] Change the volume, then sleep. After the wake, no `EasyDock.exe` thread holds a CPU core.
- [ ] Change the network while asleep: the Wi-Fi icon and media card are right after the wake.
- [ ] Lock for a minute and unlock: the clock and meters are current at once.
- [ ] With two screens: unplug one while asleep, then wake. One dock per screen, in the right place.

## 4. CPU, battery and memory

- [ ] Idle for 10 minutes on mains and on battery. Write down CPU % and memory of `EasyDock.exe` from Task Manager, and
      the same for the released version, to compare.
- [ ] Open each pop-up once (Weather, EasyNote, EasyPocket, EasyClip, Stats, Battery, Now Playing), note the memory,
      wait 6 minutes and note it again: it should be lower, and each pop-up still opens.
- [ ] Battery profile (off by default; turn it on in the Hub, Power page): unplug, the power mode goes to efficiency;
      plug in, it goes back.

## 5. Display driver (changed in our copy of GPUI)

- [ ] Press **Win+Ctrl+Shift+B** a few times with a pop-up open and with none. The shell keeps running and redraws.
- [ ] Start an animation after a few idle seconds (open Start, hover the dock): no visible hitch at the start.

## 6. Pop-ups and Now Playing

- [ ] Weather, EasyNote, EasyPocket, EasyClip: open and close with the bar button; Esc; the X where there is one. They
      rise and fade in (not with Windows animations off).
- [ ] The same on a second screen with a different scale: the card opens by the button that was clicked.
- [ ] Now Playing with Spotify and with a browser: cover, seeking by drag, player list, per-player volume, sleep timer,
      keys (Space, arrows), click on the cover.

## 7. Features (mouse only, then keyboard only)

- [ ] Stats: ending a program asks first.
- [ ] App menu: list of windows, End task asks first.
- [ ] Start: calculator, arrow keys, Retry.
- [ ] Dock: a program that cannot start says why; Undo after unpin.
- [ ] EasySnip: Enter, Ctrl+C, Ctrl+S, window mode (W), arrow (A), blur (B), Ctrl+Z, all screens.
- [ ] EasyClip: search, pin, copy again. EasyPocket: drop on the bar button, items still there after a restart.
- [ ] Hot corners on every screen; nothing happens over a full-screen game or video.
- [ ] Next meeting on the bar (off by default; needs a calendar link).
- [ ] Window layout: right-click the Start button, save, move windows, restore.

## 8. Hub

- [ ] Every page at 1366x768 without long scrolling. Tab and Shift+Tab reach every control.
- [ ] Search finds a setting by its name. Changes apply without a restart.
- [ ] Export settings, change some, import: they come back.
- [ ] Reset, close the Hub, open it again, Undo.
- [ ] Turkish and English: no untranslated texts on the pages, apart from product names.

## 9. What to send back

For anything that fails: what you did, what you saw, and

- **Copy diagnostics** in the Hub's sidebar (no file names of yours are in it);
- the log, `rustyfiles.log` in the settings folder (`%USERPROFILE%\EasyShell-test`, or `%LOCALAPPDATA%\EasyDock`).
