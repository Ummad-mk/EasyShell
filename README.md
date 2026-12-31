<div align="center">
  <img src="assests/EasyShell.png" alt="EasySpace logo" width="88" />

  <h1>EasySpace</h1>

  <p>A customizable Windows desktop shell with an app launcher, system monitors, and everyday tools.</p>

  <a href="https://github.com/Ummad-mk/EasySpace/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/Ummad-mk/EasySpace?label=stable&color=2563eb" /></a>
  <img alt="Windows 10 and 11 on x64" src="https://img.shields.io/badge/Windows%2010%20%2F%2011-x64-2563eb" />
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-b45309" />

  <p>
    <a href="https://github.com/Ummad-mk/EasySpace/releases/latest"><strong>Download for Windows</strong></a>
    · <a href="#feature-guide">Feature guide</a>
    · <a href="#troubleshooting">Troubleshooting</a>
    · <a href="#build-from-source">Build from source</a>
  </p>
</div>

![EasyBar at the top of the Windows desktop, with app controls, media playback, and system status](assests/screenshots/Pasted%20image%202026-12-23%20222228.png)

EasySpace runs alongside Windows Explorer. Use **EasyBar** for an always-available menu bar, **EasyPill** for a compact launcher and status display, or the **Classic dock** for a floating app dock. **EasySpace Hub** brings layout, appearance, startup, and system integration settings together. You can keep the Windows taskbar visible.

## Quick start

1. Download the installer (**`EasySpace-Setup-v0.9.0-win64.exe`**) or portable ZIP (**`EasySpace-v0.9.0-win64.zip`**) from the [latest stable release](https://github.com/Ummad-mk/EasySpace/releases/latest).
2. If using the ZIP, extract the whole archive to a folder you can keep. The three executables work together from that folder.
3. Run **`EasySpace.exe`** (or **`EasySpace.exe --try`** to preview safely beside the Windows taskbar). Open **`EasySpaceHub.exe`** to choose a layout, theme, or preset and customize the items that appear on the bar.

| File | Purpose |
| --- | --- |
| `EasySpace-Setup-v0.9.0-win64.exe` | Inno Setup 6 installer (per-user, optional autostart & desktop shortcut). |
| `EasySpace.exe` | Runs the desktop shell and its panels. |
| `EasySpaceHub.exe` | Opens the settings app. |
| `easyshell-shellguard.exe` | Helps restore Explorer’s taskbar and work areas if EasySpace exits unexpectedly. |
| `RELEASE-NOTES.md` | Describes the release and its verification status. |

**Updating an existing installation.** Exit EasySpace normally, extract the new ZIP to a fresh folder, then start EasySpace from that folder. Existing settings and EasyNote data carry over. If you use **Start with Windows**, check the setting in the new Hub so sign-in launches the updated copy.

To verify the v0.9.0 download, run the command below from the folder containing the ZIP and compare the hash with `SHA256SUMS.txt` on the release page.

```powershell
Get-FileHash -Algorithm SHA256 .\EasySpace-v0.9.0-win64.zip
```

## Feature guide

### Desktop layouts and app switching

| Feature | What you can do |
| --- | --- |
| **EasyBar** | Use a full-width top bar with configurable slots for apps, tools, telemetry, media, and system controls. Reserve screen space so maximized windows sit below the bar. |
| **EasyPill** | Keep a compact clock and status capsule on screen. Expand it on hover to reach launchers, tray icons, and quick settings. |
| **EasyEdge** | Launch pinned apps from the left or right edge. Adjust the trigger size and hover delay, reorder pins, and preview open windows. |
| **Classic dock** | Use separate launcher, apps, and status sections in a floating dock. Configure magnification, auto-hide, and maximized-window behavior. |
| **EasyStart and EasySearch** | Launch apps from a 3-mode macOS switcher (`1 Launchpad` · `2 Applications` · `3 Actions`) with category filters, inline date math (`today + 30`, `2026-12-25 - today`), quick timers (`timer 10`, `timer 45s`), and high-res icon loading (strips empty `SHIL_JUMBO` boxes & preserves crisp `256 px` frames). |
| **EasySpaces and Hot Corners** | Switch virtual desktops or assign screen corners to actions such as Show Desktop, Task View, EasyNote, or EasySnip. Add a modifier to avoid accidental triggers. |
| **Window controls** | Open the foreground app’s window controls from EasyBar to tile a window or keep it on top. |

### Notes, files, and capture

- **EasyNote.** Open the note button on EasyBar. If it is hidden, enable **EasyNote** in the Hub’s **Bar & Dock** settings. Use the Search button or `Ctrl+F` to combine text, color, and task-status filters. Notes save locally and can recover a pending write or the previous revision. An **Unsaved changes** message gives you a retry action if a write fails.
- **Checklists.** Use **+ Task** or `Ctrl+T` to add a checkbox and type beside it. Press `Enter` to add the next task. Use **Delete task** to remove one row or **Remove checkbox** to keep its text as a regular line. The latest row action can be undone before the next edit to that note.
- **EasyPocket.** Stage files temporarily, then drag a single file or use **Drag All** to copy them into another folder. The source files stay where they are. Closing the panel keeps staged items available.
- **EasySnip.** Capture a screen region, copy it, or save it as a PNG. The capture tools include text extraction through Windows OCR and an eyedropper that copies a hex color.
- **EasyClip.** Privacy-safe clipboard history sealed on disk with **Windows DPAPI** (`CryptProtectData`), screenshot previews, built-in **Image OCR (`Copy Text`)** directly inside screenshot rows and Quick Look, scannable **QR codes** in Quick Look for copied URLs, hex color swatches with 1-click `rgb(...)` / `hsl(...)` copy, **`Ctrl+Tab`** type filters (`All` / `Images` / `Text` / `Files`), click-to-paste (preserving history order when pasting multiple items), **`Ctrl+Space`** live Quick Look preview synced to mouse hover and arrow keys, and optional **EasyConnect** cross-device clipboard sync. Replaces `Win+V` when enabled.

### Notifications, widgets, and media

| Feature | What you can do |
| --- | --- |
| **EasyIsland (Dynamic Island)** | Unified Apple-style capsule & 5-tab frameless shaped-glass panel (`Media`, `Timer`, `Usage`, `GitHub`, `Alerts`) with interruptible spring morphing, real SMTC album art & seek bar, live waveform, Apple timer & stopwatch, **AI token usage tracking** (**5h / 24h / 7d / 30d rolling windows**, Codex 5h & 7d rate-limit progress bars with reset timers, Claude Code / Codex CLI / Gemini CLI / **Antigravity** auto-detection, local JSONL hook support, per-account **relaxed pill pinning**), **GitHub activity connector** (12×7 green contribution heatmap, month commits, active streak, year total via `gh` CLI or public username), **detailed multi-tick Volume & Brightness sliders** (scrollable directly inside the pill, automatically hiding Windows' native OSD flyout), **screenshot capture alerts** (`Win+Shift+S` / `Pictures\Screenshots`), Caps/Num/Scroll Lock & Charger OSDs, completed **Downloads** handoff, on-device multilingual **OTP/2FA** detection with click-to-copy, and app-specific banner routing and mute controls in EasyNotifications. |
| **Mission Control** | Full-screen macOS-style Exposé overlay with live DWM thumbnails, frosted top Spaces bar with miniature window silhouettes and window counts, **mode selector** (`All` / `App Exposé` / `Desktop`), **instant type-to-filter search**, per-window App Exposé isolate button, close `×`, app/title pill, dynamic re-layout on filter/close, and full keyboard navigation (`←`/`→`/`↑`/`↓`, `Enter`, `Delete`/`Ctrl+W`, `A`, `D`, `1`–`9`, `Esc`). |
| **EasyNotifications** | Open notification history from the bell or compact notification pill. The pill shows unread status and Do Not Disturb. Right-click the EasyBar bell to toggle Do Not Disturb. |
| **EasyWidgets** | Open the separate grid button beside the bell. Choose from Clock, Calendar, Batteries, World Clock, a detailed glassy **Screen Time** widget (24-hour frosted chart with guide lines, peak hour, yesterday delta badge, color-coded top 4 apps with `%` share, and 8h focus gauge), and Weather. Frameless shaped **Glass**, **Liquid Glass**, **Clear**, **Tinted**, **Translucent**, and **Acrylic** themes with zero boxy corner overhang (automatically skipped on Energy Saver). |
| **EasyPlay** | View active media and switch tracks from EasyBar. Open the larger panel for artwork, seeking, playback controls, output selection, and a spectrum display. |
| **EasyControl Centre** | Reach network, Bluetooth, audio, brightness, and other Windows controls. External monitor adjustments require DDC/CI support. |
| **EasyCalendar and Pomodoro** | Browse the month, add an iCalendar feed, or run a focus timer. |
| **EasyTray, EasyPrivacy, and EasyOSD** | Access tray icons, see microphone and camera indicators, and get on-screen feedback for EasySpace actions. |

To move an app's banner to EasyIsland, open **EasyNotifications** and choose **Set up Island banners** beside the app. In Windows notification settings, turn off **Show notification banners** for that app and keep **Notification Center** enabled. Return to EasyNotifications and confirm. Use **Mute Island** to pause previews while keeping history, or **Use Windows banners** and turn the Windows banner back on.

In **EasySpace Hub → Bar & Dock**, choose an Island keyboard shortcut and enable **Calendar Up Next** or **Bluetooth audio alerts**. The Calendar card uses your existing EasyCalendar feed. The **Timer** tab shows the next timed event, and the idle pill can show its start time with or without the title.

### System monitoring and battery

- **EasyStats** shows CPU and memory activity, committed memory, GPU usage, disk and network activity, and available sensors. Use the **CPU** or **Memory** tab to search processes. The overview includes the most recent EasySpace layout and glass recovery timings after wake.
- **EasyBattery** is the **Battery** tab in EasyStats. It shows charging status, battery health information, available battery, CPU, and GPU temperatures, and an **Apps using energy** list ranked by recent CPU activity. That ranking uses CPU activity as an estimate of which apps are busy.
- **Conservation, Bypass, and Top Up** depend on a supported Lenovo charge controller. **Heat Guard** also requires a battery temperature reading. **Top Up** can override Heat Guard. Temperature, cycle count, and other hardware readings vary by device.
- **EasyPower** cycles Windows power modes. **EasyAwake** keeps the display and system awake for a set time or until toggled off. **EasyWeather** provides current conditions and a forecast through Open-Meteo.

### Appearance and live wallpaper

The eight themes are **System**, **Light**, **Dark**, **Black (OLED)**, **Translucent**, **Acrylic**, **Emperor**, and **Emperor Dark**. Adjust surface opacity, bar and dock size, corner radius, hover behavior, and animation. Use the Hub’s settings search to find individual controls.

To set a video background, open **EasySpace Hub → Appearance → Video wallpaper** and choose a local **MP4** or **M4V**. Playback loops silently and pauses during sleep, Energy Saver, and fullscreen use. Use **Pause video wallpaper** to pause manually or **Restore static wallpaper** to return to your regular background. Video playback depends on Windows decoding support for the selected file.

To replace Windows' yellow desktop folder icons with **Liquid Glass folders**, open **EasySpace Hub → Appearance → Glass Desktop Folders**, choose **Frosted Glass**, **Liquid Clear**, **Midnight Glass**, or **Adaptive Accent**, and click **Apply to Desktop** (multi-resolution `16–256 px` PNG-in-ICO, zero admin required, original icons backed up so **Restore Yellow** reverts cleanly anytime).

## Screenshots and demos

<details>
<summary>Browse the EasySpace interface</summary>

| EasyStart | EasySpace Hub |
| --- | --- |
| ![EasyStart pinned apps grid](assests/screenshots/Pasted%20image%202026-12-25%20200833.png) | ![EasySpace Hub workspace preview and presets](assests/screenshots/Pasted%20image%202026-12-23%20222555.png) |

| EasyStats | EasyBattery |
| --- | --- |
| ![EasyStats system activity panel](assests/screenshots/Screenshot%202026-12-17%20223335.png) | ![EasyBattery charging state and temperature display](assests/screenshots/Screenshot%202026-12-17%20223301.png) |

| EasyClip |
| --- |
| ![EasyClip privacy-safe clipboard history with screenshot previews](assests/screenshots/easyclip.jpg) |

[EasyEdge hover demo](assests/videos/Screen%20Recording%202026-12-16%20014411.gif) · [EasyPill and flyout demo](assests/videos/Screen%20Recording%202026-12-16%20014449.gif) · [Theme settings](assests/screenshots/Pasted%20image%202026-12-23%20222301.png)

</details>

## Shortcuts

| Control | Action |
| --- | --- |
| `Win+1` through `Win+9` | Launch or switch to pinned apps when the EasySpace shortcut is enabled. |
| `Ctrl+F` in EasyNote | Open note search and filters. |
| `Ctrl+T` in EasyNote | Add a task beside a checkbox. |
| Scroll over **Volume** | Adjust system volume. |
| Middle-click **EasyClock** | Show the ISO week and system uptime. |
| Hold `Alt` while dragging a widget | Place it without snapping. |
| Right-click the **EasyBar bell** | Toggle Do Not Disturb. |
| `Win+V` | Open **EasyClip** clipboard history (when replacement is enabled). |
| `Ctrl+Space` in EasyClip | Toggle Quick Look preview (images with OCR, URLs as QR codes, hex colors with RGB/HSL). |
| `Ctrl+Tab` in EasyClip | Cycle type filter (`All` → `Images` → `Text` → `Files`). |
| `EasySpace.exe --try` | Safe side-by-side preview mode (leaves taskbar & global hotkeys untouched). |
| `←/→/↑/↓`, `Enter`, `Del`/`Ctrl+W`, `1–9` | Navigate windows, activate, close, or switch Desktops in **Mission Control**. |
| `Esc` in **EasySnip** | Cancel capture. |

## Troubleshooting

### Exit a frozen EasySpace

While EasySpace is hiding the Windows taskbar, press **Ctrl+Alt+Shift+E** using the left Alt key. Shell Guard requests an ordinary exit first. If EasySpace remains frozen after two seconds, the guard ends it and restores the taskbar. Open EasySpace again when you are ready.

### Restore the Windows taskbar

Use **EasySpace Hub → System → Restore the Windows taskbar**. If the Hub is unavailable, run this from the release folder.

```powershell
.\easyshell-shellguard.exe --restore-taskbar
```

In the same settings area, **Hide the Windows taskbar** controls the taskbar’s visibility and **EasySpace shows the tray icons** controls EasySpace’s tray integration.

### Slow desktop after sleep

**Safe Wake** is enabled by default when EasySpace runs alongside Windows Explorer. It gently closes EasySpace for sleep or when the locked display goes off. After Windows unlocks and Explorer responds, a small companion launches EasySpace again. Change it in **EasySpace Hub → System → Safe Wake**. **Start with Windows** still controls launch at a fresh sign-in after boot. See the [v1.3.1 release notes](docs/wake-diagnostics/RELEASE-1.3.1.md).

v1.2.1 limits how long the tray relay waits for Explorer, pauses forwarding after a failed send, and coalesces display changes during wake. The release passed targeted regression tests. The full Modern Standby stall on the affected laptop still needs live verification. For the test results and investigation, see the [v1.2.1 release notes](docs/audit-2026-12-27/RELEASE-1.2.1.md) and the [wake audit](docs/audit-2026-12-27/WAKE-HANG.md).

#### Record a wake

1. In **EasySpace Hub → System → Diagnose next wake**, select **Arm recorder** and approve Windows' administrator prompt. Open **Wake reports** and check that the newest `timeline.txt` says the recorder is armed.
2. Save your work, put the laptop to sleep, and wake it the same way that triggers the problem. The recorder samples EasySpace and Explorer separately and saves after three minutes. If you use **Ctrl+Alt+Shift+E** while EasySpace is hiding the taskbar, the recorder can save the trace as the guard brings the taskbar back.
3. Open **Wake reports** again. The trace is in `wake.etl` beside `timeline.txt`. These files stay local. The trace can include process names and file paths, so review it before sharing.

For a comparison, close EasySpace normally, then arm a new recording from the Hub and repeat under the same power and wake conditions. See the [v1.3.0 release notes and test steps](docs/wake-diagnostics/RELEASE-1.3.0.md).

If you report a wake issue, include the release version, Windows build, wake method, AC or battery state, and the approximate local time. Relevant sections of `%LOCALAPPDATA%\EasyDock\rustyfiles.log` show power transitions and Explorer communication errors. Review log excerpts for personal information before sharing them.

### Where EasySpace stores data

| Path | Contents |
| --- | --- |
| `%APPDATA%\EasyDock\` | Settings and shell state. |
| `%APPDATA%\rustyfiles\quick_notes.json` | EasyNote data. The same directory may contain `quick_notes.json.bak` or `quick_notes.json.pending` for recovery. |
| `%LOCALAPPDATA%\EasyDock\` | Logs and local cache data. |

The older folder names are retained for compatibility, so upgrades can reuse your existing settings and notes.

## Build from source

Use **Windows x64**, [stable Rust with the MSVC toolchain](https://rustup.rs/), and the Visual Studio Build Tools with the **Desktop development with C++** workload and a Windows SDK. Run these commands from the repository root.

```powershell
cargo build --release --workspace --bins --locked
cargo test --workspace --lib --locked
```

The release executables are written to `target/release/`. For a focused check of the sleep and wake changes, run the tray and power lifecycle suites separately.

```powershell
cargo test -p rf-win --lib --locked trayhost
cargo test -p rf-win --lib --locked power_lifecycle
cargo test -p rf-win --lib --locked dock::system
```

| Component | Responsibility |
| --- | --- |
| [`crates/easydock`](crates/easydock) | EasySpace and EasySpace Hub, built with Rust and GPUI. |
| [`crates/rf-win`](crates/rf-win) | Windows shell, appbar, media, telemetry, and power integration. |
| [`crates/rf-glass`](crates/rf-glass) | Glass rendering and capture with Direct3D 11 and DirectComposition. |
| [`crates/rf-shellguard`](crates/rf-shellguard) | Out-of-process taskbar and work-area recovery. |
| [`crates/rf-core`](crates/rf-core) | Shared configuration, imaging, and parsing utilities. |

## Releases and license

See the [release history](https://github.com/Ummad-mk/EasySpace/releases) or the [project issue tracker](https://github.com/Ummad-mk/EasySpace/issues).

The Rust workspace declares the MIT license in [`Cargo.toml`](Cargo.toml). Vendored components retain their own license notices.
