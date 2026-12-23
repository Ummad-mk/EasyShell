<div align="center">

<img src="assests/EasyShell.jpeg" alt="EasyShell — Native Hardware-Accelerated Desktop Shell, EasyBar, and System Telemetry for Windows" width="100%" />

<br />

<img src="assests/EasyShell_logo.png" alt="EasyShell Logo" width="96" />

# EasyShell

**A native, hardware-accelerated desktop shell for Windows 10 & 11 — crafted in Rust.**

Replace the static Windows taskbar with an edge-to-edge **EasyBar**, an adaptive **Dynamic-Island Top Pill**, a liquid-glass **Apps Edge Panel**, live **Now Playing & 24-Band FFT Deck**, **6 Detailed EasyWidgets**, **EasyStats Menus**, **EasyBattery** (direct Lenovo Bypass Charging), **Region Snip + Windows OCR**, **8 Built-In Themes**, and the 5-tab **EasyShell Hub**.

[![Latest Release](https://img.shields.io/github/v/release/Ummad-mk/EasyShell?style=for-the-badge&color=0078D4&label=Release)](https://github.com/Ummad-mk/EasyShell/releases/tag/v1.0.4)
[![Built with Rust](https://img.shields.io/badge/Rust-Edition%202024-F74C00?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Rendering](https://img.shields.io/badge/GPUI%20%2B%20D3D11-DirectComposition-111827?style=for-the-badge&logo=windows&logoColor=38BDF8)](crates/rf-glass)
[![Platform](https://img.shields.io/badge/Windows%2010%20%2F%2011-x64-0078D4?style=for-the-badge&logo=windows)](https://github.com/Ummad-mk/EasyShell/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-2EA44F?style=for-the-badge)](Cargo.toml)

<p>
  <a href="https://github.com/Ummad-mk/EasyShell/releases/tag/v1.0.4"><strong>Download v1.0.4</strong></a>
  &nbsp;&bull;&nbsp;
  <a href="#whats-new-in-v104">What's New</a>
  &nbsp;&bull;&nbsp;
  <a href="#live-demos">Live Demos</a>
  &nbsp;&bull;&nbsp;
  <a href="#visual-tour">Visual Tour</a>
  &nbsp;&bull;&nbsp;
  <a href="#complete-feature-suite">Features</a>
  &nbsp;&bull;&nbsp;
  <a href="#themes--materials">8 Themes</a>
  &nbsp;&bull;&nbsp;
  <a href="#battery-sleep--performance-engineering">Battery &amp; Sleep</a>
  &nbsp;&bull;&nbsp;
  <a href="#quick-start">Quick Start</a>
</p>

</div>

---

## Why EasyShell?

Built from scratch on **GPUI**, **Direct3D 11**, **Windows.Graphics.Capture**, and **DirectComposition**, EasyShell gives Windows 10 and 11 a cohesive, spring-animated desktop environment with **zero Electron runtime**, **zero background wake storms**, and **crash-safe Explorer recovery**.

| Everyday Windows Friction | How EasyShell Solves It |
| --- | --- |
| **Static taskbar wastes screen height** | Pick **EasyBar** (edge-to-edge macOS-style menu bar reserving its own top work area), **Edge Panel + Adaptive Top Pill** (1–24 px edge trigger + expanding Dynamic Island), or the **Classic 3-Island Dock**. |
| **Scattered controls & telemetry** | Unify **Start**, **Search**, **Now Playing + WASAPI FFT**, **NET/SSD/MEM/CPU/GPU/Sensors**, side-by-side **Battery** (`[Icon] [%] [AC/CHG/ETA]`), **EasyAwake**, **System Tray (`^`)**, **Mic/Cam Privacy**, **Wi-Fi**, **Volume**, **Weather**, and **Notifications** on one surface. |
| **Laptop battery & sleep drain** | **EcoQoS** (`ThreadPowerThrottling`), **Modern Standby (`S0ix`)** & lock-screen pausing, **D3cold-safe** lazy NVML GPU guards, **3x-faster `PSGlass` fast-path shader**, and **event-driven Win32/Registry watchers** eliminate idle wakeups. |
| **Rigid, uninspired OS themes** | Switch live across **8 curated themes** — including **Black (OLED)**, **Emperor** (Pure White + Royal Gold `#D4AF37`), **Emperor Dark** (Obsidian `#09090B` + Royal Gold), **Acrylic**, and **Translucent** — applied across Dock, EasyBar, Now Playing, Widgets, and the OSD Pill. |
| **Risky taskbar replacement tools** | An out-of-process watchdog (`easydock-shellguard.exe`) automatically restores Windows' native taskbar, auto-hide state, and monitor work areas on exit or unexpected termination. |

---

## What's New in v1.0.4

- **Overhauled Now Playing Audio Deck:** Rebuilt into a clean macOS Control Centre-style deck (`420x280`) across all 8 themes — featuring a framed `76x76` artwork squircle with subtle accent halo & live corner EQ indicator, borderless 30-bar harmonic WASAPI FFT spectrum, precision halo seekbar, refined borderless transport controls with proper arrowed Shuffle/Repeat glyphs and luminous center Play/Pause button, and an encapsulated output-device + volume capsule bar.
- **Translucent / Acrylic Dock Ghost Mark Fix:** Fixed the faint expanded vertical pill mark left behind after collapsing the Edge Panel in Translucent/Acrylic modes by scaling `glass_wash` to the animated `physical_glass` rect, clearing Win32 `SetWindowRgn` when contracted to empty or when the handle is hidden, and clearing DirectComposition swapchains cleanly on empty glass shapes in `rf-glass`.

### Previously in v1.0.3

- **Battery & Power Optimization Overhaul:** Global `PowerTier` (`Ac` / `Battery` / `EnergySaver`) scaling, Windows **EcoQoS** on background worker threads, zero-sleep WASAPI loop fixes, D3cold-safe lazy NVML initialization, `PSGlass` single-tap blur fast-path (~3x lower shader texture bandwidth), `RegNotifyChangeKeyValue` for privacy sensors, `ReadDirectoryChangesW` for settings reloads, and `Condvar`-parked sleep waits.
- **Upgraded 8-Theme HyperGlass OSD Pill:** Floating click-through pill with subtle inner specular rim, glowing icon badge, status/lock pills, smooth slider tracks, full 8-theme parity + `PopupGlass`, zero idle UI wakes while hidden, and no animation frames during static holds.
- **Detailed 6-Card EasyWidgets:** Upgraded **Digital Clock** (60 perimeter ticks, cardinal marks, AM/PM pill, weekday/date), **Month Calendar** (full month-year + today badge), **Batteries** (4 Bluetooth/laptop ring gauges with device names & charging bolt badges), **World Clock** (Sun/Moon day-night dials + digital readouts), **Screen Time** (24h activity bars + yesterday delta + Top Apps progress bars), and **Weather** (Feels-like, humidity, wind, rain/UV + recessed 6-hour forecast card).
- **Streamlined EasyBar Telemetry:** Removed the FPS counter from EasyBar and laid out the Battery meter with **icon, percentage, and status text side-by-side** (`[Icon] [%] [AC/CHG/3:08]`).

---

## Live Demos

Driven by velocity-preserving, critically damped springs across every hover glide, island expansion, and glass flyout.

<table>
  <tr>
    <td width="35%" align="center" valign="top">
      <strong>Apps Edge Panel</strong><br /><br />
      <img src="assests/videos/Screen%20Recording%202026-12-16%20014411.gif" alt="EasyShell Apps Edge Panel hover demo" /><br /><br />
      <sub>Slim customizable Edge Handle (1–24 px, visible or invisible) glides into the full Apps Edge Panel on hover and tucks cleanly when idle.</sub>
    </td>
    <td width="65%" align="center" valign="top">
      <strong>Dynamic-Island Top Pill &amp; Liquid Glass Flyouts</strong><br /><br />
      <img src="assests/videos/Screen%20Recording%202026-12-16%20014449.gif" alt="EasyShell desktop workflow demo" /><br /><br />
      <sub>Fluid transitions between the idle Top Pill, expanded Search &amp; System Tools, Edge Panel magnification, and frosted glass flyouts.</sub>
    </td>
  </tr>
</table>

---

## Visual Tour

### 1. EasyBar — Edge-to-Edge Top Menu Bar
Replace the floating Top Pill with a crisp edge-to-edge top bar that reserves its own top work area so maximized windows and desktop icons sit cleanly beneath it.

<div align="center">
  <img src="assests/screenshots/Screenshot%202026-12-18%20002519.png" alt="EasyBar edge-to-edge top menu bar" width="100%" /><br /><br />
  <sub><strong>EasyBar</strong> featuring <strong>Start &amp; Foreground App Menu</strong>, centered <strong>Now Playing</strong> pill, inline <strong>Weather</strong> chip, live <strong>Mic/Camera Privacy</strong> badge, <strong>NET / SSD / MEM / CPU / GPU / Thermal</strong> vertical meters, side-by-side <strong>Battery</strong> (<code>[Icon] [%] [Text]</code>), <strong>EasyAwake</strong>, <strong>System Tray (<code>^</code>)</strong>, status icons, fixed-width clock, and Notifications badge.</sub>
</div>

### 2. Adaptive Dynamic-Island Top Pill
Minimal at rest with a concentric bevel and live clock — expanding smoothly on hover to expose every quick action.

<table>
  <tr>
    <td width="35%" align="center" valign="middle">
      <strong>Unhovered Idle Pill</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013747.gif" alt="Unhovered idle Top-Center Pill showing live time" /><br /><br />
      <sub>Double-line capsule rim with live clock and optional unread notification indicator.</sub>
    </td>
    <td width="65%" align="center" valign="middle">
      <strong>Expanded Pill on Hover</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013751.gif" alt="Expanded Top-Center Pill with Start, Search, Tray, Quick Status, Clock, and Notifications" /><br /><br />
      <sub>Instant access to Start, Search, Tray Overflow (<code>^</code>), Security, Wi-Fi, Volume, Battery, Clock, and Notifications.</sub>
    </td>
  </tr>
</table>

### 3. Apps Edge Panel & Integrated Glass Flyouts
Every flyout anchors directly below its trigger icon with matching material, blur radius, and border accents.

<table>
  <tr>
    <td width="28%" align="center" valign="top">
      <strong>Apps Edge Panel &amp; Previews</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013735.gif" alt="Apps Edge Panel with live window hover preview thumbnail" /><br /><br />
      <sub>Live window thumbnails, active app indicators, drag-to-reorder pins, Recycle Bin, and Downloads shortcuts.</sub>
    </td>
    <td width="36%" align="center" valign="top">
      <strong>Start &amp; Unified Search</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013757.gif" alt="EasyShell Start and Search Liquid Glass flyout" /><br /><br />
      <sub>Instant app, bookmark, and file search, pinned app grid, recent items, and quick power actions.</sub>
    </td>
    <td width="36%" align="center" valign="top">
      <strong>Control Centre</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013803.gif" alt="EasyShell Control Centre flyout with Wi-Fi, Bluetooth, Battery, Audio, and Brightness" /><br /><br />
      <sub>One-click Wi-Fi, Bluetooth, Ethernet, Battery, live Audio &amp; DDC/CI Brightness sliders, and Night Light / Focus toggles.</sub>
    </td>
  </tr>
  <tr>
    <td align="center" valign="top">
      <strong>Calendar, Pomodoro &amp; iCal</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013807.gif" alt="EasyShell Calendar flyout" /><br /><br />
      <sub>Interactive month view, WebCal/<code>.ics</code> Google Calendar feed sync, and built-in Pomodoro timer.</sub>
    </td>
    <td colspan="2" align="center" valign="top">
      <strong>Notification Centre &amp; EasyWidgets Drawer</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013814.gif" alt="EasyShell Notification Centre flyout" height="420" /><br /><br />
      <sub>Grouped Windows toast notifications with per-app icons, clear actions, and pinned-style macOS Sequoia widgets.</sub>
    </td>
  </tr>
</table>

### 4. EasyStats Menus, EasyBattery & EasyAwake
Multi-threaded native Win32 telemetry with **iStat Menus**-inspired drilldowns, **AlDente**-style battery conservation, and instant keep-awake.

<table>
  <tr>
    <td width="33%" align="center" valign="top">
      <strong>EasyStats — CPU &amp; GPU</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223335.png" alt="EasyStats Menus CPU and GPU view" /><br /><br />
      <sub>User/System chart, per-core rings, Top 5 CPU processes, GPU/Disk rings, Load average, and Uptime.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyStats — Memory</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223329.png" alt="EasyStats Menus Memory view" /><br /><br />
      <sub>Memory Pressure &amp; multi-segment RAM breakdown (App, Kernel, Cached, Free), Top 5 RAM processes, Swap, and Disk C:.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyStats — Sensors</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223323.png" alt="EasyStats Menus Sensors view" /><br /><br />
      <sub>CPU/GPU thermals, NVMe &amp; ACPI sensors (°C / °F), HWiNFO64 / LibreHardwareMonitor bridges, Power (W), Voltage, and Clocks.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Bypass &amp; Heat Guard</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223301.png" alt="EasyBattery Bypass Mode and 40C Heat Guard" /><br /><br />
      <sub>Direct Lenovo Conservation / Bypass Mode (80% cap) via <code>EnergyDrv</code> without Vantage, plus 40°C Heat Protection.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Top Up</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223315.png" alt="EasyBattery Top Up Force Charging" /><br /><br />
      <sub>One-click <strong>Top Up</strong> overrides Bypass and charges to 100% with live wattage telemetry.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Sankey Power Flow</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-18%20002213.png" alt="EasyBattery live Sankey power flow" /><br /><br />
      <sub>Glass Sankey ribbons splitting power across <strong>CPU</strong>, <strong>Display/GPU</strong>, and <strong>Other</strong> — click any node to drill in.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Compact Sankey</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223355.png" alt="EasyBattery compact Sankey view" /><br /><br />
      <sub>Click the Laptop node (<code>3</code> badge) to expand or collapse power-flow lanes on demand.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Details Drawer</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223438.png" alt="EasyBattery details drawer" /><br /><br />
      <sub>Battery Health ring, Cycle Count, Design/Full Capacity (Wh), Voltage (V), Heat Guard, and EasyAwake controls.</sub>
    </td>
    <td width="33%" align="center" valign="middle">
      <strong>EasyAwake</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223402.png" alt="EasyAwake amber Coffee button" width="96" /><br /><br />
      <sub>Timed or indefinite amber Coffee toggle on EasyBar &amp; Top Pill to keep display awake in one click.</sub>
    </td>
  </tr>
</table>

---

## Complete Feature Suite

<details open>
<summary><strong>Now Playing Deck &amp; Live Audio Equalizer</strong></summary>

* **Active-Only EasyBar Pill:** Appears cleanly centered in EasyBar while media plays (`PILL_W = 248 px`, zero layout shift on track change).
* **Rich Media Card (`408 × 290`):** Framed `82×82` artwork with a peeking grooved vinyl disc, multi-session SMTC switcher (`CHROME`, Spotify, etc.), playback-rate badge, track/artist/album metadata, interactive progress scrubber, 7 transport buttons (`Shuffle`, `Prev`, `-15s`, `Play/Pause`, `+15s`, `Next`, `Repeat`), and integrated output-device + master-volume bar.
* **24-Band WASAPI Loopback FFT:** Real-time 512-point loopback FFT spectrum rendered as rounded capsule bars inside a recessed well (automatically throttled on battery).

</details>

<details open>
<summary><strong>6 Detailed Desktop &amp; Drawer EasyWidgets</strong></summary>

Pin any widget directly onto the desktop (magnetic `16 px` work-area / `10 px` sibling edge snap, or hold `Alt` for free drag) or browse them inside the Notification Centre drawer:

| Widget | Details Displayed |
| --- | --- |
| **Digital Clock** | 60 perimeter squircle second ticks, emphasized 12/3/6/9 cardinal ticks, glowing active second marker, `AM`/`PM` badge, bold time, and `WEEKDAY · MON DAY` subtitle. |
| **Month Calendar** | Full `MONTH YEAR` header with today chip, Monday-first grid, muted weekend columns, and theme-accent today pill. |
| **Batteries** | 4 circular progress arcs for Laptop + connected Bluetooth audio/peripherals (`Earbuds`, `Mouse`, `Keyboard`, `Gamepad`, `Case`), device labels, and live charging bolt badges. |
| **World Clock** | 4 analog city dials backed by Windows Time Zone registry data, 12 hour markers, Sun/Moon day-night badges, digital `HH:MM` readouts, and relative `Today / +/-HRS` labels. |
| **Screen Time** | Daily active total, yesterday comparison badge (`↑`/`↓ %`), 24-hour capsule bar chart (`12 AM`–`6 PM`), and Top 4 Apps breakdown with proportional usage bars. |
| **Weather** | Open-Meteo current temperature, feels-like temp, condition icon & label, High/Low, Relative Humidity, Wind speed (`km/h`), Rain chance / UV index, and a recessed 6-hour forecast card. |

</details>

<details open>
<summary><strong>Region Snip, Clipboard, Spaces &amp; Desktop Utilities</strong></summary>

* **Region Snip + Windows OCR + Eyedropper:** Drag-to-snip overlay with live pixel dimensions (`W × H`), color hex inspector (`Copy Hex`), off-UI-thread `Save PNG`, WinRT `OCR Text` extraction (`Init MTA`), `Copy` to clipboard, and instant `Esc` / `Cancel` dismissal.
* **Clipboard History:** Background `AddClipboardFormatListener` history drawer with quick paste/copy.
* **Drop Pocket Shelf:** Drag-and-drop temporary file staging shelf.
* **Virtual Desktop Spaces Switcher:** View, switch, and manage Windows virtual desktops cleanly from the shell.
* **Offline Converters &amp; Camera Check:** Built-in unit, color, and radix converters plus MediaFoundation camera status / mirror preview.
* **Monitor Controls (DDC/CI):** Adjust external monitor contrast/brightness and switch `Work` / `Movie` / `Night` profiles.
* **EasyShell Hub (`EasyDockHub.exe`):** 5-tab configuration cockpit (`Home`, `BarAndDock`, `WidgetsAndSnow`, `Performance`, `SystemAndHelp`) with 1-click Presets (`BatterySaver`, etc.), `Essential`/`Advanced` filter, Live Interactive Search, and Save Point / Safe Restore.

</details>

---

## Themes & Materials

Switch themes live across **Dock**, **EasyBar**, **EasyShell Hub**, **Now Playing**, **EasyWidgets**, and the **HyperGlass OSD Pill**:

| Theme | Surface & Material | Border & Accent Behavior |
| --- | --- | --- |
| **System** | Follows Windows Light/Dark mode on Mica / Liquid Glass | Adaptive dark/light text with system Windows accent |
| **Light** | Frosted daylight glass (`#F5F5F7` fallback) | Crisp subtle dark borders + Windows accent |
| **Dark** | Deep studio dark glass (`#1C1C1E` fallback) | Luminous subtle highlights + Windows accent |
| **Black (OLED)** | Pure `#000000` opaque black for zero OLED pixel glow | High-contrast white borders + Windows accent |
| **Translucent** | Clear tinted glass with live opacity slider (`15%–85%`) | Specular border rim + surface wash |
| **Acrylic** | Deeper frosted blur glass with live opacity (`15%–85%`) | Crisp frosted specular edge |
| **Emperor** | 100% pure `#FFFFFF` surface | Royal `#D4AF37` gold outlines & accents on every control |
| **Emperor Dark** | 100% obsidian `#09090B` black surface | Royal `#D4AF37` gold outlines & luminous gold highlights |

---

## Battery, Sleep & Performance Engineering

EasyShell `v1.0.4` is engineered for laptops running on battery without disabling features or degrading any theme's appearance:

| Subsystem | Engineering Optimization |
| --- | --- |
| **Modern Standby (`S0ix`) & Lock Screen** | Subscribes to `GUID_CONSOLE_DISPLAY_STATE`, `GUID_MONITOR_POWER_ON`, `GUID_ACDC_POWER_SOURCE`, `GUID_POWER_SAVING_STATUS`, and `WTS_SESSION_LOCK` in `rf-win/power_lifecycle.rs`, pausing telemetry, glass capture, and background workers (`wait_while_suspended` Condvar) while sleeping, locked, or display-off, with 600 ms resume debouncing. |
| **Windows EcoQoS & Power Tiers** | Applies `SetThreadInformation(..., THREAD_POWER_THROTTLING_EXECUTION_SPEED)` to background worker threads (`rf-tray-host`, `ui-watch`, `rf-screentime`, `rf-calendar-feed`, `rf-spectrum`, `ime-session`, `rf-osd-locks`) so Windows schedules them onto efficiency cores. |
| **HyperGlass GPU Shader & Capture** | `glass.hlsl` checks `abs(uB.x) < 1e-4` to sample `TapSmooth(rp + v * s)` once instead of 3x when chromatic dispersion is zero (~3x fewer texture fetches, bit-identical output). Caps behind-window capture on battery (`10 FPS`) and checks WGC permissions every `60s`. |
| **D3cold-Safe dGPU & Sensor Gating** | `Sampler` lazy-opens `nvml.dll` only when `should_poll_nvml` is active, gates `read_gpu_vram` DXGI enumeration on battery, skips unused process/FPS/NVMe work via `SampleMask`, caches `detect_oem_vendor()` once (`OnceLock`), skips `EnergyDrv` on non-Lenovo hardware, and backs off LHM `127.0.0.1:8085` probes to `60s`. |
| **Event-Driven OS Watchers** | Uses `RegNotifyChangeKeyValue` (`inuse::subscribe`) instead of 2s ConsentStore polling, `ReadDirectoryChangesW` (`watch_dir`) instead of 5s `settings.toml` `stat` polling, event-driven `osd.rs` (`0` idle `cx.update` wakes & timer-gated static holds), fixed `taskbar_hide` `5s` `ABM_GETSTATE` cache, and `KillTimer` cleanup in `explorer_catch`. |

---

## Controls & Shortcuts

| Control / Shortcut | Action |
| --- | --- |
| `Win + 1..9` | Launch or switch to pinned Dock apps |
| Scroll on **Volume** | Adjust system master volume |
| Scroll on any **App Icon** | Adjust that app's per-application audio volume |
| Middle-click **Battery** (EasyBar) | Cycle Windows Power Mode (`Balanced` → `Best Performance` → `Best Power Efficiency`) |
| Middle-click **Clock** (EasyBar) | View system uptime & ISO week details |
| Hold `Alt` while dragging an **EasyWidget** | Free placement without magnetic edge/sibling snapping |
| Right-click any **Island / Bar / Gap** | Open shell quick actions & Hub launcher |

---

## Quick Start

1. Download **`EasyDock-v1.0.4-win64.zip`** (or the individual executables) from [**GitHub Releases (`v1.0.4`)**](https://github.com/Ummad-mk/EasyShell/releases/tag/v1.0.4).
2. Extract **`EasyDock.exe`**, **`EasyDockHub.exe`**, and **`easydock-shellguard.exe`** into the same folder.
3. Launch **`EasyDock.exe`** to start EasyShell, or open **`EasyDockHub.exe`** to customize EasyBar, themes, widgets, startup autostart, and power settings.

### Crash-Safe Taskbar Recovery
If Windows' taskbar ever needs manual restoration outside the Hub UI:
```powershell
.\easydock-shellguard.exe --restore-taskbar
```

---

## Architecture

| Crate | Responsibility |
| --- | --- |
| `crates/easydock` | `EasyDock.exe` & `EasyDockHub.exe` binaries — EasyBar, Top Pill, Edge Panel, Classic Dock, Now Playing deck, 6 EasyWidgets, OSD Pill, Snip overlay, EasyStats, EasyBattery, 8 themes, and Hub UI |
| `crates/rf-glass` | Direct3D 11 + DirectComposition + Windows.Graphics.Capture / Desktop Duplication HLSL blur/refraction engine |
| `crates/rf-win` | Windows shell integration, Modern Standby power lifecycle & EcoQoS, AppBar work-area reservations, WASAPI FFT spectrum, SMTC media, WinRT Bluetooth/OCR/Weather, Lenovo `EnergyDrv`, and telemetry `Sampler` |
| `crates/rf-shellguard` | Out-of-process `easydock-shellguard.exe` supervisor guaranteeing taskbar and multi-monitor work-area restoration |
| `crates/rf-core` | Shared pure formatting, iCalendar parsing, shortcut, and imaging utilities |

---

## Building & Testing from Source

### Prerequisites
- Windows 10 or Windows 11 (x64)
- [Rust toolchain](https://rustup.rs/) (Edition 2024) with MSVC (`x86_64-pc-windows-msvc`)

### Build Release Binaries
```powershell
cargo build --release -p easydock -p rf-shellguard --bins
```
Outputs in `target/release/`:
- `EasyDock.exe`
- `EasyDockHub.exe`
- `easydock-shellguard.exe`

### Run Unit Tests
```powershell
cargo test -p rf-core --lib
cargo test -p rf-shellguard --lib
cargo test -p rf-glass --lib
cargo test -p easydock --lib
cargo test -p rf-win --lib
```

---

## License

MIT — see [Cargo.toml](Cargo.toml) for details.
