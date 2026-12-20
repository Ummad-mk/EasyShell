<div align="center">

<img src="assests/EasyShell.jpeg" alt="EasyShell — Native Hardware-Accelerated Desktop Shell, EasyBar, and System Telemetry for Windows" width="100%" />

<br />

<img src="assests/EasyShell_logo.png" alt="EasyShell Logo" width="92" />

# EasyShell

**A native, hardware-accelerated desktop shell for Windows — built in Rust.**
Replace the static bottom taskbar with an edge-to-edge **EasyBar**, an adaptive **Dynamic-Island Top Pill**, a liquid-glass **Apps Edge Panel**, **EasyStats Menus**, **EasyBattery** (direct Lenovo Bypass Charging), **EasyAwake**, and the tabbed **EasyShell Hub**.

[![Latest Release](https://img.shields.io/github/v/release/Ummad-mk/EasyShell?style=for-the-badge&color=0078D4&label=Release)](https://github.com/Ummad-mk/EasyShell/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-0078D4?style=for-the-badge&logo=windows)](https://github.com/Ummad-mk/EasyShell/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-2ea44f?style=for-the-badge)](Cargo.toml)

<p>
  <a href="https://github.com/Ummad-mk/EasyShell/releases/latest"><strong>Download v2.7.0</strong></a>
  &nbsp;&bull;&nbsp;
  <a href="#live-demos">Live Demos</a>
  &nbsp;&bull;&nbsp;
  <a href="#visual-tour">Visual Tour</a>
  &nbsp;&bull;&nbsp;
  <a href="#key-features">Key Features</a>
  &nbsp;&bull;&nbsp;
  <a href="#quick-start">Quick Start</a>
  &nbsp;&bull;&nbsp;
  <a href="#building-from-source">Build from Source</a>
</p>

</div>

---

## Why EasyShell?

Built from the ground up with **GPUI**, **Direct3D 11**, and **DirectComposition**, EasyShell gives Windows 10 and 11 a fast, cohesive, and deeply customizable desktop experience without Electron bloat or background overhead.

| Everyday Windows Friction | How EasyShell Solves It |
| --- | --- |
| **Static bottom taskbar wastes vertical space** | Choose **EasyBar** (a sharp, edge-to-edge macOS-style top bar that reserves its own top work area) or **Edge Panel + Adaptive Top Pill** (a minimal 1–24 px side trigger and live-clock capsule). |
| **Scattered Start, Search, Tray, and Quick Settings** | Access **Start**, **Search**, **EasyAwake**, **CPU / Memory / Sensors / Battery**, expandable **System Tray (`^`)**, **Security**, **Wi-Fi**, **Volume**, **Fixed-Width Clock**, and **Notifications** from one unified surface. |
| **No built-in performance monitor or charge limiter** | **EasyStats Menus** and **EasyBattery** provide native Win32 telemetry (zero admin required), direct Lenovo **Bypass / Conservation Mode (80% cap)** without Vantage, **Top Up** force charging, real-sensor **40°C Heat Guard**, and **°C / °F** switching. |
| **Generic, rigid Windows visual themes** | Switch live between **Liquid Glass**, **Translucent**, **Acrylic**, **Dark**, **Light**, **Black (OLED)**, and **Emperor (100% Pure White & Royal Gold)** — with independent theme control for EasyBar, Dock, and Hub. |
| **Risky taskbar hiding tools that break Explorer** | An out-of-process recovery guard (`easydock-shellguard.exe`) restores your native Windows taskbar, auto-hide preference, minimized window metrics, and monitor work areas automatically on exit or crash — backed by a one-click **Restore Windows Taskbar** action in Hub. |
| **Editing config files or restarting for changes** | **EasyShell Hub (`EasyShellHub.exe`)** features clean top-level tabs, a 4-pill **Quick Control Strip**, and **Live Interactive Search** that lets you toggle or tune any setting directly from search results. |

---

## Live Demos

Powered by velocity-preserving, critically damped springs across every hover glide, expansion, and flyout transition.

<table>
  <tr>
    <td width="35%" align="center" valign="top">
      <strong>Apps Edge Panel</strong><br /><br />
      <img src="assests/videos/Screen%20Recording%202026-12-16%20014411.gif" alt="EasyShell Apps Edge Panel hover demo" /><br /><br />
      <sub>Slim customizable Edge Handle (1–24 px, visible or invisible) glides into the full Apps Edge Panel on hover and collapses cleanly when idle.</sub>
    </td>
    <td width="65%" align="center" valign="top">
      <strong>Dynamic-Island Top Pill &amp; Liquid Glass Flyouts</strong><br /><br />
      <img src="assests/videos/Screen%20Recording%202026-12-16%20014449.gif" alt="EasyShell desktop workflow demo" /><br /><br />
      <sub>Fluid transitions between the idle Top Pill, expanded Search &amp; System Tools, Edge Panel magnification, and frosted flyouts.</sub>
    </td>
  </tr>
</table>

---

## Visual Tour

### 1. EasyBar — Edge-to-Edge Top Menu Bar
Replace the floating Top Pill with a sharp, flat, edge-to-edge top bar that reserves screen space so maximized windows and desktop icons always sit cleanly below it.

<div align="center">
  <img src="assests/screenshots/Screenshot%202026-12-18%20002519.png" alt="EasyBar edge-to-edge top menu bar with dedicated CPU, Memory, Sensors, Battery, EasyAwake, Tray, and fixed-width single-line Clock" width="100%" /><br /><br />
  <sub><strong>EasyBar</strong> with <strong>EasyShell</strong> Start &amp; Search on the left, dedicated color-accented <strong>EasyAwake</strong>, <strong>CPU</strong>, <strong>Memory</strong>, <strong>Sensors</strong>, <strong>Battery</strong>, and <strong>System Tray (<code>^</code>)</strong> icons, quick status indicators, a fixed-width single-line clock (zero layout shift), Notifications badge, and an independent theme.</sub>
</div>

### 2. Adaptive Dynamic-Island Top Pill
Compact and distraction-free at rest with a double-line capsule bevel and live clock — expanding smoothly on hover to surface every system control.

<table>
  <tr>
    <td width="35%" align="center" valign="middle">
      <strong>Unhovered Idle Pill</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013747.gif" alt="Unhovered idle Top-Center Pill showing live time" /><br /><br />
      <sub>Concentric double-line rim with live clock and optional unread notification indicator.</sub>
    </td>
    <td width="65%" align="center" valign="middle">
      <strong>Expanded Pill on Hover</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013751.gif" alt="Expanded Top-Center Pill with Start, Search, Tray, Quick Status, Clock, and Notifications" /><br /><br />
      <sub>Instant access to Start, Search, Tray Overflow (<code>^</code>), Security, Wi-Fi, Volume, Battery %, Clock, and Notifications.</sub>
    </td>
  </tr>
</table>

### 3. Apps Edge Panel & Integrated Flyouts
Every system flyout anchors directly beneath its trigger icon with matching **Liquid Glass**, **Translucent**, **Acrylic**, **Solid**, or **Emperor** styling.

<table>
  <tr>
    <td width="28%" align="center" valign="top">
      <strong>Apps Edge Panel &amp; Previews</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013735.gif" alt="Apps Edge Panel with live window hover preview thumbnail" /><br /><br />
      <sub>Live window thumbnails, active indicators, drag-to-reorder pins, Recycle Bin, and Downloads shortcuts.</sub>
    </td>
    <td width="36%" align="center" valign="top">
      <strong>Start &amp; Unified Search</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013757.gif" alt="EasyShell Start and Search Liquid Glass flyout" /><br /><br />
      <sub>Instant app &amp; file search, pinned app grid, recent items, and quick power / Hub actions.</sub>
    </td>
    <td width="36%" align="center" valign="top">
      <strong>Control Centre</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013803.gif" alt="EasyShell Control Centre flyout with Wi-Fi, Bluetooth, Battery, Audio, and Brightness" /><br /><br />
      <sub>One-click Wi-Fi, Bluetooth, Ethernet, Battery, live Audio &amp; Brightness sliders, and Night Light / Focus toggles.</sub>
    </td>
  </tr>
  <tr>
    <td align="center" valign="top">
      <strong>Calendar &amp; Clock</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013807.gif" alt="EasyShell Calendar flyout" /><br /><br />
      <sub>Interactive month navigator with accent-highlighted today marker and live digital readout.</sub>
    </td>
    <td colspan="2" align="center" valign="top">
      <strong>Notification Centre</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013814.gif" alt="EasyShell Notification Centre flyout" height="420" /><br /><br />
      <sub>Grouped Windows app notifications with per-app icons, timestamps, and one-click clear actions.</sub>
    </td>
  </tr>
</table>

### 4. EasyStats Menus, EasyBattery & EasyAwake
Background-threaded native Win32 telemetry with **iStat Menus**-inspired hardware views, **AlDente**-inspired battery controls, and one-click keep-awake.

<table>
  <tr>
    <td width="33%" align="center" valign="top">
      <strong>EasyStats Menus — CPU &amp; GPU</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223335.png" alt="EasyStats Menus CPU and GPU view" /><br /><br />
      <sub>Live User/System history chart, per-core load rings, Top 5 CPU processes, GPU/Disk rings, Load average, and Uptime.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyStats Menus — Memory</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223329.png" alt="EasyStats Menus Memory view" /><br /><br />
      <sub>Memory Pressure &amp; multi-segment RAM breakdown (App, Kernel, Cached, Free), Top 5 RAM processes, Swap, and Disk C:.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyStats Menus — Sensors</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223323.png" alt="EasyStats Menus Sensors view" /><br /><br />
      <sub>CPU &amp; GPU thermal rings, live ACPI &amp; battery sensors (°C or °F), Power (W), Voltage (V), Current (A), and CPU clocks.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Bypass &amp; Heat Guard</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223301.png" alt="EasyBattery Bypass Mode and 40C Heat Guard" /><br /><br />
      <sub>Direct Lenovo Conservation / Bypass Mode (80% cap) without Lenovo Vantage, plus real-sensor 40°C Heat Protection.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Top Up Force Charging</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223315.png" alt="EasyBattery Top Up Force Charging" /><br /><br />
      <sub>One-click <strong>Top Up</strong> disables Bypass and forces charging to 100% with live wattage readout.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Live Sankey Power Flow</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-18%20002213.png" alt="EasyBattery Liquid Glass view with live 7.2 W discharging Sankey power flow" /><br /><br />
      <sub>Curved glass Sankey ribbons splitting active power across <strong>CPU</strong>, <strong>Display/GPU</strong>, and <strong>Other</strong> — every tile is clickable to jump straight to Details, CPU, Sensors, or Memory.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Compact Sankey</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223355.png" alt="EasyBattery expanded Sankey power flow compact view" /><br /><br />
      <sub>Click the Laptop node (<code>3</code> badge) to expand or collapse the power-flow breakdown anytime.</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <strong>EasyBattery — Details Drawer</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223438.png" alt="EasyBattery details drawer with Health, Cycles, Capacity, Heat Guard, and EasyAwake" /><br /><br />
      <sub>Inspect Battery Health ring, Cycle Count, Capacity (Wh), Voltage (V), Heat Guard switch, and EasyAwake toggle.</sub>
    </td>
    <td width="33%" align="center" valign="middle">
      <strong>EasyAwake (Keep Screen Awake)</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-17%20223402.png" alt="EasyAwake amber Coffee button" width="96" /><br /><br />
      <sub>Dedicated amber-lit Coffee icon on EasyBar and the Top Pill to prevent Windows display sleep with a single click.</sub>
    </td>
  </tr>
</table>

---

## Key Features

### Themes & Materials
- **7 Built-In Themes**: **System**, **Light**, **Dark**, **Black (OLED)**, **Translucent** (flat glass, zero edge bending), **Acrylic**, and **Emperor** (100% pure `#FFFFFF` white with `#D4AF37` royal gold outlines on every surface and control).
- **Independent Theme Control**: Style **Dock & Pill**, **EasyBar**, and **EasyShell Hub** independently, tune glass opacity (`15%–85%`), corner roundness (`0–32 px`), and toggle **Seasonal Snow** caps.

### Navigation & Power-User Controls
- **Three Layout Modes**: **EasyBar + Edge Panel**, **Adaptive Top Pill + Edge Panel**, or **Classic 3-Island Dock**.
- **Edge Handle Precision**: Dock on Left or Right edge; adjust width down to `1 px` (default `4 px`), height (`60–900 px`), vertical offset (`10%–90%`), hover delays, or make the handle completely invisible.
- **Mouse-Wheel Audio & Shortcuts**: Scroll over **Volume** for master audio, scroll over any app icon for per-app mixer volume, press `Win + 1..9` to switch/launch dock apps, and right-click any surface for quick shell controls.

### EasyShell Hub & Reliability
- **Tabbed Hub with Live Interactive Search**: Clean top-level tabs (`Layout`, `Appearance`, `Edge Panel`, `EasyBar & Pill`, `Power & Stats`, `System`, `Help`), a 4-pill **Quick Control Strip**, and live search that renders interactive controls directly in search results.
- **Crash-Safe Taskbar Restoration**: `easydock-shellguard.exe` guarantees Windows taskbar visibility, auto-hide restoration, and work-area recovery on exit or crash — plus a **Restore Windows Taskbar** button in Hub and `easydock-shellguard.exe --restore-taskbar` CLI recovery.

---

## Quick Start

1. Download **`EasyShell-v2.7.0-win-x64.zip`** (or the individual executables) from [**GitHub Releases**](https://github.com/Ummad-mk/EasyShell/releases/latest).
2. Extract **`EasyShell.exe`**, **`EasyShellHub.exe`**, and **`easydock-shellguard.exe`** into the same folder.
3. Run **`EasyShell.exe`** to start the shell, or open **`EasyShellHub.exe`** to configure EasyBar, themes, startup auto-launch, and power settings.

---

## Architecture

| Crate | Responsibility |
| --- | --- |
| `crates/easydock` | `EasyShell.exe` & `EasyShellHub.exe` binaries, EasyBar, Top Pill, Edge Panel, Classic Dock, EasyStats Menus, EasyBattery, flyouts, themes, and Hub UI |
| `crates/rf-glass` | Custom DirectComposition + Desktop Duplication HLSL engine for Liquid Glass, Translucent, and frosted Acrylic rendering |
| `crates/rf-win` | Windows shell integration, AppBar work-area math, spring physics, native system/battery telemetry, Lenovo `EnergyDrv` bridge, and audio/media controls |
| `crates/rf-shellguard` | Out-of-process `easydock-shellguard.exe` supervisor for crash-safe taskbar and multi-monitor work-area restoration |
| `crates/rf-core` | Shared low-level Windows and imaging utilities |

---

## Building from Source

### Prerequisites
- Windows 10 or Windows 11 (x64)
- [Rust toolchain](https://rustup.rs/) (Edition 2024) with MSVC build tools (`x86_64-pc-windows-msvc`)

### Build Release Binaries
```powershell
cargo build --release --bins
```
Outputs (`target/release/`):
- `EasyDock.exe` (rename to `EasyShell.exe`)
- `EasyDockHub.exe` (rename to `EasyShellHub.exe`)
- `easydock-shellguard.exe`

### Run Unit Tests
```powershell
cargo test -p rf-shellguard
cargo test -p rf-win --lib dock::band::
cargo test -p rf-win --lib dock::layout::
```

---

## License

MIT — see [Cargo.toml](Cargo.toml) for details.
