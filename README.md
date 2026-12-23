<div align="center">

<img src="assests/EasyShell.jpeg" alt="EasyShell — Native Hardware-Accelerated Desktop Shell, EasyBar, and System Telemetry for Windows" width="100%" />

<br />

<img src="assests/EasyShell_logo.png" alt="EasyShell Logo" width="96" />

# EasyShell

**A native, hardware-accelerated desktop shell for Windows 10 & 11 — crafted in Rust.**

Replace the static Windows taskbar with the edge-to-edge **EasyBar**, adaptive **EasyPill** (Dynamic-Island Top Pill), liquid-glass **EasyEdge** Apps Panel, **EasyPlay** (Now Playing & 30-band WASAPI FFT deck), **EasyPocket** (copy-only drag-out staging shelf), **EasySnip** (subtle-outline screenshot, OCR & eyedropper), **EasyClip** (privacy-safe clipboard history), **6 Detailed EasyWidgets**, **EasyStats Menus**, **EasyBattery** (direct Lenovo Bypass Charging), **8 Built-In Themes**, and the 5-tab **EasyShell Hub**.

[![Latest Release](https://img.shields.io/github/v/release/Ummad-mk/EasyShell?style=for-the-badge&color=0078D4&label=Release)](https://github.com/Ummad-mk/EasyShell/releases/tag/v1.0.5)
[![Built with Rust](https://img.shields.io/badge/Rust-Edition%202024-F74C00?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Rendering](https://img.shields.io/badge/GPUI%20%2B%20D3D11-DirectComposition-111827?style=for-the-badge&logo=windows&logoColor=38BDF8)](crates/rf-glass)
[![Platform](https://img.shields.io/badge/Windows%2010%20%2F%2011-x64-0078D4?style=for-the-badge&logo=windows)](https://github.com/Ummad-mk/EasyShell/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-2EA44F?style=for-the-badge)](Cargo.toml)

<p>
  <a href="https://github.com/Ummad-mk/EasyShell/releases/tag/v1.0.5"><strong>Download v1.0.5</strong></a>
  &nbsp;&bull;&nbsp;
  <a href="#whats-new-in-v105">What's New</a>
  &nbsp;&bull;&nbsp;
  <a href="#live-demos">Live Demos</a>
  &nbsp;&bull;&nbsp;
  <a href="#visual-tour">Visual Tour</a>
  &nbsp;&bull;&nbsp;
  <a href="#easyshell-hub-gallery">Hub Gallery</a>
  &nbsp;&bull;&nbsp;
  <a href="#complete-easy-feature-suite">All Features</a>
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
| **Static taskbar wastes screen height** | Choose **EasyBar** (edge-to-edge top bar reserving its own work area), **EasyEdge + EasyPill** (1–24 px edge trigger + expanding Dynamic Island), or the **Classic 3-Island EasyDock**. |
| **Scattered controls & utilities** | Unify **EasyStart**, **EasySearch**, **EasyPlay**, **EasyPocket**, **EasySnip**, **EasyClip**, **EasyStats** (`NET/SSD/MEM/CPU/GPU/Temp`), **EasyBattery** (`[Icon] [%] [AC/CHG/ETA]`), **EasyPower**, **EasyAwake**, **EasyWeather**, **EasyPrivacy**, **EasyTray (`^`)**, **EasyClock**, and **EasyNotifications** on one bar. |
| **Clumsy file moving across folders** | Drop files into **EasyPocket** to stage them across apps & desktops, then **drag any file (or Drag All) out to any folder to COPY** (`DROPEFFECT_COPY` only — originals never get cut or moved). |
| **Laptop battery & sleep drain** | **EcoQoS** (`ThreadPowerThrottling`), **EasySleep Shield** (`S0ix` & lock-screen pausing), **D3cold-safe** lazy NVML GPU guards, **3×-faster `PSGlass` fast-path shader**, and **event-driven Win32/Registry watchers** eliminate idle wakeups. |
| **Rigid, uninspired OS themes** | Switch live across **8 curated themes** — including **Black (OLED)**, **Emperor** (Pure White + Royal Gold `#D4AF37`), **Emperor Dark** (Obsidian `#09090B` + Royal Gold), **Acrylic**, and **Translucent** — applied everywhere. |
| **Risky taskbar replacement tools** | An out-of-process watchdog (`easydock-shellguard.exe`) automatically restores Windows' native taskbar, auto-hide state, and monitor work areas on exit or unexpected termination. |

---

## What's New in v1.0.5

- **EasyPocket Drag-to-Copy Out (`DROPEFFECT_COPY` Only):** Stage files from one or **multiple different folders** in **EasyPocket**, then drag any individual file row—or click-drag **`Drag All`**—straight into any Explorer folder or Desktop to **COPY** (never cut/move, never link). Uses `SHCreateDataObject` for same-folder drags and `CIDLData_CreateFromIDArray` for multi-folder bundles; originals remain safely staged in EasyPocket. Upgraded to full 8-theme parity with readable cards, `COPY` badges, click-to-reveal in Explorer, and drag-threshold protection.
- **Refined EasySnip Subtle Outline:** Replaced the bright blue border with a crisp, understated `1 px` frosted hairline + subtle dark halo and delicate L-corner precision brackets, cleaner dark-glass dimension pill (`W × H`), neutral `EasySnip` HUD pill, and refined action bar (`Copy`, `OCR Text`, `Save PNG`, `Cancel`).
- **Unified `Easy*` Branding Across the Suite:** Renamed features consistently across EasyBar, EasyShell Hub, overlays, and dialogs (`EasyPocket`, `EasySnip`, `EasyClip`, `EasyPlay`, `EasyWidgets`, `EasyStats`, `EasyPower`, `EasyBattery`, `EasyAwake`, `EasyWeather`, `EasyPrivacy`, `EasyStart`, `EasySearch`, `EasyClock`, `EasyBell`, `EasyTray`, `EasySleep Shield`, `EasySequoia Pure`, `EasyMinimal Classic`, `EasyStats Pro`, `EasyEco Saver`, and `EasyGuide`).
- **Expanded README & Latest Screenshots:** Embedded all 10 new screenshots from `assests/screenshots/` and documented every single EasyShell feature end-to-end.

<details>
<summary><strong>Previous Releases (v1.0.4 &amp; v1.0.3)</strong></summary>

- **v1.0.4:** Overhauled **EasyPlay (Now Playing)** audio deck (`420 × 280`, 8 themes, `76 × 76` artwork halo + live 3-bar corner EQ badge, borderless 30-bar harmonic WASAPI FFT spectrum, precision halo seekbar, borderless transport controls with arrowed Shuffle/Repeat glyphs, encapsulated output-device & volume capsule). Fixed **Translucent / Acrylic** Edge Panel ghost mark (`physical_glass` wash scaling, empty `SetWindowRgn` when collapsed/hidden, and DirectComposition swapchain clearing on `NO_SHAPE` in `rf-glass`).
- **v1.0.3:** Full battery & sleep engineering overhaul (`PowerTier`, EcoQoS, `wait_while_suspended`, `PSGlass` single-tap blur fast-path, lazy NVML, `SampleMask`, event-driven `inuse` & `watch_dir`, unified weather polling, event-driven `EasyOSD` with 8-theme parity), detailed 6-card **EasyWidgets**, removed FPS counter from EasyBar, and aligned **EasyBattery** side-by-side (`[Icon] [%] [Text]`).

</details>

---

## Live Demos

Driven by velocity-preserving, critically damped springs across every hover glide, island expansion, and glass flyout.

<table>
  <tr>
    <td width="35%" align="center" valign="top">
      <strong>EasyEdge Apps Panel</strong><br /><br />
      <img src="assests/videos/Screen%20Recording%202026-12-16%20014411.gif" alt="EasyShell EasyEdge Apps Panel hover demo" /><br /><br />
      <sub>Slim customizable edge handle (1–24 px, visible or invisible) glides into the full Apps Edge Panel on hover and tucks cleanly with zero ghost mark in Translucent &amp; Acrylic modes.</sub>
    </td>
    <td width="65%" align="center" valign="top">
      <strong>EasyPill &amp; Liquid Glass Flyouts</strong><br /><br />
      <img src="assests/videos/Screen%20Recording%202026-12-16%20014449.gif" alt="EasyShell desktop workflow demo" /><br /><br />
      <sub>Fluid transitions between the idle EasyPill, expanded EasySearch &amp; System Tools, EasyEdge magnification, and frosted HyperGlass flyouts.</sub>
    </td>
  </tr>
</table>

---

## Visual Tour

### 1. EasyBar — Edge-to-Edge Top Menu Bar (Latest)
Replace the floating Top Pill with a crisp edge-to-edge top bar that reserves its own top work area so maximized windows and desktop icons sit cleanly beneath it.

<div align="center">
  <img src="assests/screenshots/Pasted%20image%202026-12-23%20222228.png" alt="Latest EasyBar with EasyPlay pill, side-by-side EasyBattery, EasyPower, EasySnip, EasyClip, EasyPocket, and EasyStats" width="100%" /><br /><br />
  <sub><strong>Latest EasyBar (v1.0.5):</strong> <strong>EasyStart</strong>, vertical <strong>EasyStats</strong> meters (<code>NET/SSD/MEM/CPU/GPU</code> + Thermal), side-by-side <strong>EasyBattery</strong> (<code>[Icon] 80% AC</code>), centered active-only <strong>EasyPlay</strong> pill with live progress underline, <strong>EasyWeather</strong> (<code>13°</code>), <strong>EasyPower</strong> (<code>Bal</code>), <strong>EasySnip</strong>, <strong>EasyClip</strong>, <strong>EasyPocket</strong>, <strong>EasyTray (<code>^</code>)</strong>, <strong>EasyAwake</strong>, <strong>EasyPrivacy</strong>, Wi-Fi, Volume, fixed-width <strong>EasyClock</strong>, and <strong>EasyNotifications</strong>.</sub>
</div>

<br />

<div align="center">
  <img src="assests/screenshots/Screenshot%202026-12-18%20002519.png" alt="EasyBar edge-to-edge top menu bar classic layout" width="100%" /><br />
  <sub>Earlier EasyBar configuration showing foreground app window-snap menu, inline telemetry, and compact system tray.</sub>
</div>

### 2. Adaptive EasyPill (Dynamic-Island Top Pill)
Minimal at rest with a concentric bevel and live clock — expanding smoothly on hover to expose every quick action.

<table>
  <tr>
    <td width="35%" align="center" valign="middle">
      <strong>Unhovered Idle EasyPill</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013747.gif" alt="Unhovered idle EasyPill showing live time" /><br /><br />
      <sub>Double-line capsule rim with live clock and optional unread notification indicator.</sub>
    </td>
    <td width="65%" align="center" valign="middle">
      <strong>Expanded EasyPill on Hover</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013751.gif" alt="Expanded EasyPill with EasyStart, EasySearch, EasyTray, Quick Status, EasyClock, and EasyNotifications" /><br /><br />
      <sub>Instant access to EasyStart, EasySearch, EasyTray Overflow (<code>^</code>), Security, Wi-Fi, Volume, EasyBattery, EasyClock, and EasyNotifications.</sub>
    </td>
  </tr>
</table>

### 3. EasyEdge Panel & Integrated Glass Flyouts
Every flyout anchors directly below its trigger icon with matching material, blur radius, and border accents.

<table>
  <tr>
    <td width="28%" align="center" valign="top">
      <strong>EasyEdge &amp; Live Previews</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013735.gif" alt="EasyEdge Panel with live window hover preview thumbnail" /><br /><br />
      <sub>Live window thumbnails, active app indicators, drag-to-reorder pins, Recycle Bin, and Downloads stacks.</sub>
    </td>
    <td width="36%" align="center" valign="top">
      <strong>EasyStart &amp; EasySearch</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013757.gif" alt="EasyShell EasyStart and EasySearch Liquid Glass flyout" /><br /><br />
      <sub>Instant app, bookmark, and file search, pinned app grid, recent items, and quick power actions.</sub>
    </td>
    <td width="36%" align="center" valign="top">
      <strong>EasyControl Centre</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013803.gif" alt="EasyShell Control Centre flyout with Wi-Fi, Bluetooth, Battery, Audio, and Brightness" /><br /><br />
      <sub>One-click Wi-Fi, Bluetooth, Ethernet, Battery, live Audio &amp; DDC/CI Brightness sliders, and Night Light / Focus toggles.</sub>
    </td>
  </tr>
  <tr>
    <td align="center" valign="top">
      <strong>EasyCalendar, Pomodoro &amp; iCal</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013807.gif" alt="EasyShell Calendar flyout" /><br /><br />
      <sub>Interactive month view, WebCal/<code>.ics</code> Google Calendar feed sync, and built-in Pomodoro timer.</sub>
    </td>
    <td colspan="2" align="center" valign="top">
      <strong>EasyNotifications &amp; EasyWidgets Drawer</strong><br /><br />
      <img src="assests/screenshots/Screenshot%202026-12-16%20013814.gif" alt="EasyShell Notification Centre flyout" height="420" /><br /><br />
      <sub>Grouped Windows toast notifications with per-app icons, clear actions, and 6 toggleable EasyWidgets.</sub>
    </td>
  </tr>
</table>

### 4. EasyStats Menus, EasyBattery & EasyAwake
Multi-threaded native Win32 telemetry with detailed drilldowns, **AlDente**-style battery conservation, and instant keep-awake.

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
      <sub>Timed or indefinite amber Coffee toggle on EasyBar &amp; EasyPill to keep display awake in one click.</sub>
    </td>
  </tr>
</table>

---

## EasyShell Hub Gallery

Configure every bar slot, material, theme, spring curve, widget, and startup rule inside **`EasyDockHub.exe`** — no manual config editing required.

<table>
  <tr>
    <td width="22%" rowspan="2" align="center" valign="top">
      <strong>Sidebar Navigation</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222309.png" alt="EasyShell Hub sidebar navigation and live search" /><br /><br />
      <sub>Live settings search, 5-tab cockpit, 1-click shell restart, and Emergency Taskbar Restore.</sub>
    </td>
    <td width="39%" align="center" valign="top">
      <strong>EasyHome &amp; Live Preview</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222555.png" alt="EasyShell Hub Live Workspace Preview, Presets, and EasySleep Shield" /><br /><br />
      <sub>Interactive mini desktop preview, 1-click workspace presets, and <strong>EasySleep Shield</strong> status.</sub>
    </td>
    <td width="39%" align="center" valign="top">
      <strong>EasyBar Visual Slot Customizer</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222249.png" alt="EasyShell Hub Workspace Mode, EasyBar Slot Customizer, and Material Presets" /><br /><br />
      <sub>Toggle any EasyBar module in 1 click and switch workspace modes or material presets live.</sub>
    </td>
  </tr>
  <tr>
    <td align="center" valign="top">
      <strong>8 Built-In Themes &amp; Scaling</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222301.png" alt="EasyShell Hub 8 themes gallery, Glass/Acrylic opacity, Dock/Bar size, corner radius, and magnification" /><br /><br />
      <sub>Live visual theme cards, Glass/Acrylic opacity (15–85%), Dock/Bar scaling (50–150%), corner radius, and magnification.</sub>
    </td>
    <td align="center" valign="top">
      <strong>EasyEdge &amp; Layout Controls</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222321.png" alt="EasyShell Hub EasyBar opacity, Hub theme, dock edge, handle dimensions, and hover delay" /><br /><br />
      <sub>Independent EasyBar opacity, Hub window theme, edge side, 1–24 px handle thickness, height, and hover delay.</sub>
    </td>
  </tr>
  <tr>
    <td colspan="2" align="center" valign="top">
      <strong>Surface Behavior &amp; Dock Options</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222332.png" alt="EasyShell Hub Show Edge Handle, Adaptive Glass Contrast, Solid Surface Mode, Hover Previews, and Stacks" /><br /><br />
      <sub>Visible/invisible edge handle, Adaptive Glass Contrast, Solid Surface Mode, app labels, hover previews, Places/Downloads stacks, and Lock App Order.</sub>
    </td>
    <td align="center" valign="top">
      <strong>EasyWidgets Gallery</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222344.png" alt="EasyShell Hub EasyWidgets gallery with desktop and drawer toggles" /><br /><br />
      <sub>Pin any of the 6 EasyWidgets to Desktop and/or Notification Drawer independently, with World Clock &amp; location setup.</sub>
    </td>
  </tr>
  <tr>
    <td colspan="3" align="center" valign="top">
      <strong>EasyStartup, Springs &amp; EasyGuide</strong><br /><br />
      <img src="assests/screenshots/Pasted%20image%202026-12-23%20222629.png" alt="EasyShell Hub Startup, Taskbar Hide, Emergency Restore, Springs, and Quick Guide" width="90%" /><br /><br />
      <sub>Zero-delay LogonTrigger Windows startup, native taskbar hiding, multi-monitor toggle, Auto-Hide, Work-Area Reserve, Emergency Restore Taskbar, Apple HIG spring physics, and built-in EasyGuide.</sub>
    </td>
  </tr>
</table>

---

## Complete Easy* Feature Suite

Every module across EasyShell shares unified **8-theme HyperGlass styling**, **EcoQoS background pacing**, and **zero-Electron native Win32/GPUI performance**:

| Feature | What It Does |
| --- | --- |
| **EasyBar** | Edge-to-edge top menu bar reserving its own Windows AppBar work area, featuring 20+ individually toggleable slots, foreground app title + window snap menu, independent theme & opacity override, and fixed-width clock so icons never jitter. |
| **EasyPill** | Adaptive Dynamic-Island top capsule (`idle` ↔ `expanded` on hover) with double-line rim, optional clock/sysmon/notification dot in idle mode, and smooth velocity-preserving spring morphing. |
| **EasyEdge** | Left or right edge-pinned app launcher with customizable handle thickness (`1–24 px`), height (`40–960 px`), vertical anchor, hover open/close delays, visible or invisible trigger strip, live window hover previews, drag-to-reorder pins, jump lists, and Downloads/Recycle Bin stacks. |
| **EasyDock** | Classic 3-island floating bottom or right dock (`Start/Search`, `Apps + Magnification`, `Tray/Status/Clock/Bell`) with auto-hide slide, thin-dock squeeze when maximized, and merge-bar / blur / solid maximized backdrops. |
| **EasyPlay** | Active-playback-only centered EasyBar media pill (`248 px` fixed width, live progress underline, inline Prev/Play/Next & multi-source switch) opening a flagship **`420 × 280` 8-theme deck**: `76 × 76` artwork squircle with accent halo & live 3-bar corner EQ badge, borderless **30-bar harmonic WASAPI loopback FFT spectrum**, precision halo seekbar, arrowed Shuffle/Repeat glyphs, `-15s`/`+15s`, luminous Play/Pause button, and encapsulated output-device + volume capsule. |
| **EasyPocket** | Floating 8-theme drag-and-drop staging shelf across windows and virtual desktops. Drop files from **one or multiple different folders** to stage them; **drag any individual row—or `Drag All`—straight into any folder or Desktop to COPY** (`DROPEFFECT_COPY` only, never cut/move!). Originals remain safely staged in EasyPocket; single-click reveals in Explorer or copies staged text. |
| **EasySnip** | Instant full-screen capture overlay with a **subtle frosted-white hairline outline + delicate L-corner brackets** (zero harsh neon border), live pixel dimensions pill (`W × H`), hex color eyedropper (`Copy Hex`), off-UI-thread **`Save PNG`**, offline WinRT **`OCR Text`** extraction, **`Copy`** image to clipboard, and instant `Esc` / right-click / `Cancel` dismissal. |
| **EasyClip** | Privacy-safe clipboard history popup backed by `AddClipboardFormatListener` — automatically skips password managers and Windows excluded clipboard formats, supports search/filter, pinned favorites, 1-click re-copy, remove, and clear unpinned. |
| **EasyStats** | Detailed hardware telemetry menus (`CPU`, `Memory`, `Sensors`, `Battery`) with User/System charts, per-core rings, Top 5 CPU & RAM processes, multi-segment RAM breakdown, swap/disk rings, NVMe & ACPI thermals (°C/°F), HWiNFO64/LibreHardwareMonitor bridges, wattage, voltage, and clocks. |
| **EasyBattery** | Direct **Lenovo Conservation / Bypass Charging (80% cap)** via `EnergyDrv` without Lenovo Vantage, **40°C Heat Protection** guard, 1-click **Top Up** to 100%, live **Sankey Power Flow** ribbons (`CPU`, `Display/GPU`, `Other`), health ring, cycle count, capacity (Wh), voltage, and side-by-side EasyBar gauge (`[Icon] [%] [AC/CHG/ETA]`). |
| **EasyPower** | 1-click EasyBar power-mode button cycling **Balanced ↔ Best Performance ↔ Best Power Efficiency** cleanly through Windows power overlays. |
| **EasyAwake** | Timed or indefinite amber coffee toggle keeping the display and system awake in one click from EasyBar, EasyPill, or EasyBattery. |
| **EasyWeather** | Open-Meteo inline temperature & condition chip on EasyBar plus detailed forecast card (feels-like, High/Low, humidity, wind, rain chance/UV, and 6-hour forecast strip) with optional Windows Location detection. |
| **EasyPrivacy** | Event-driven Win32 Registry watcher (`RegNotifyChangeKeyValue`) highlighting live microphone or camera usage directly on EasyBar and Control Centre. |
| **EasyStart & EasySearch** | Liquid-glass Start panel with pinned app grid, recent files, drag-to-pin, calculator, instant app/bookmark/file search, and quick power actions (`Sleep`, `Restart`, `Shut down`, `Lock`). |
| **EasyControl Centre** | One-click Wi-Fi, Bluetooth (with per-device sound connect/disconnect), Ethernet, Battery, live Audio output device switcher, per-app volume scroll, DDC/CI external monitor brightness/contrast + presets (`Work` / `Movie` / `Night`), Night Light, and Focus Assist. |
| **EasyCalendar & Pomodoro** | Interactive month view with WebCal/iCal (`.ics`) Google Calendar sync and built-in Pomodoro focus timer. |
| **EasyNotifications** | Grouped Windows toast notifications with per-app icons, unread pill badge, DND toggle, clear actions, and embedded EasyWidgets drawer. |
| **EasyWidgets (6 Cards)** | **Digital Clock** (60 perimeter ticks, cardinal marks, AM/PM pill), **Month Calendar** (month-year + today badge), **Batteries** (4 PC + Bluetooth ring gauges with charging bolts), **World Clock** (4 analog city dials with Sun/Moon day-night faces), **Screen Time** (24h activity bars + yesterday delta + Top Apps bars), and **Weather** (conditions + 6-hour forecast). Pin to desktop with magnetic snapping (hold `Alt` to place freely) or keep in drawer. |
| **EasySpaces** | Virtual desktop switcher pill (click = next space, middle-click = previous, right-click = Task View). |
| **EasyOSD** | Floating click-through 8-theme HyperGlass OSD pill for volume, brightness, power mode, EasyAwake, EasySnip, EasyPocket, EasyClip, and Caps/Num Lock states — event-driven with zero idle CPU wakes. |
| **EasyTray** | Native Windows system tray icon host and overflow chevron (`^`) with clean tooltip/click forwarding. |
| **EasySleep Shield** | Modern Standby (`S0ix`) & lock-screen lifecycle shield pausing telemetry, glass capture, and background workers while sleeping, with staggered post-wake GPU recovery and D3cold-safe guards. |
| **EasyShell Hub** | 5-tab `EasyDockHub.exe` studio cockpit with live workspace preview, 4 one-click presets (`EasySequoia Pure`, `EasyMinimal Classic`, `EasyStats Pro`, `EasyEco Saver`), live settings search, zero-delay LogonTrigger autostart, spring physics tuning, and Emergency Restore Taskbar. |

---

## Themes & Materials

Switch themes live across **EasyDock**, **EasyBar**, **EasyShell Hub**, **EasyPlay**, **EasyPocket**, **EasyWidgets**, and **EasyOSD**:

| Theme | Surface & Material | Border & Accent Behavior |
| --- | --- | --- |
| **System** | Follows Windows Light/Dark mode on Mica / Liquid Glass | Adaptive dark/light text with system Windows accent |
| **Light** | Frosted daylight glass (`#F5F5F7` fallback) | Crisp subtle dark borders + Windows accent |
| **Dark** | Deep studio dark glass (`#1C1C1E` fallback) | Luminous subtle highlights + Windows accent |
| **Black (OLED)** | Pure `#000000` opaque black for zero OLED pixel glow | High-contrast white borders + Windows accent |
| **Translucent** | Clear tinted glass with live opacity slider (`15%–85%`) | Specular border rim + clean wash (zero ghost mark on collapse) |
| **Acrylic** | Deeper frosted blur glass with live opacity (`15%–85%`) | Crisp frosted specular edge |
| **Emperor** | 100% pure `#FFFFFF` surface | Royal `#D4AF37` gold outlines & accents on every control |
| **Emperor Dark** | 100% obsidian `#09090B` black surface | Royal `#D4AF37` gold outlines & luminous gold highlights |

---

## Battery, Sleep & Performance Engineering

EasyShell `v1.0.5` is engineered for laptops running on battery without disabling features or degrading any theme's appearance:

| Subsystem | Engineering Optimization |
| --- | --- |
| **EasySleep Shield (`S0ix`) & Lock Screen** | Subscribes to `GUID_CONSOLE_DISPLAY_STATE`, `GUID_MONITOR_POWER_ON`, `GUID_ACDC_POWER_SOURCE`, `GUID_POWER_SAVING_STATUS`, and `WTS_SESSION_LOCK` in `rf-win/power_lifecycle.rs`, pausing telemetry, glass capture, and background workers (`wait_while_suspended` Condvar) while sleeping, locked, or display-off, with 600 ms resume debouncing. |
| **Windows EcoQoS & Power Tiers** | Applies `SetThreadInformation(..., THREAD_POWER_THROTTLING_EXECUTION_SPEED)` to background worker threads (`rf-tray-host`, `ui-watch`, `rf-screentime`, `rf-calendar-feed`, `rf-spectrum`, `ime-session`, `rf-osd-locks`) so Windows schedules them onto efficiency cores. |
| **HyperGlass GPU Shader & Capture** | `glass.hlsl` checks `abs(uB.x) < 1e-4` to sample `TapSmooth(rp + v * s)` once instead of 3× when chromatic dispersion is zero (~3× fewer texture fetches, bit-identical output). Clears DXGI swapchains cleanly on `NO_SHAPE` (`clear_and_present`), caps behind-window capture on battery (`10 FPS`), and checks WGC permissions every `60s`. |
| **D3cold-Safe dGPU & Sensor Gating** | `Sampler` lazy-opens `nvml.dll` only when `should_poll_nvml` is active, gates `read_gpu_vram` DXGI enumeration on battery, skips unused process/FPS/NVMe work via `SampleMask`, caches `detect_oem_vendor()` once (`OnceLock`), skips `EnergyDrv` on non-Lenovo hardware, and backs off LHM `127.0.0.1:8085` probes to `60s`. |
| **Event-Driven OS Watchers** | Uses `RegNotifyChangeKeyValue` (`inuse::subscribe`) instead of 2s ConsentStore polling, `ReadDirectoryChangesW` (`watch_dir`) instead of 5s `settings.toml` `stat` polling, event-driven `EasyOSD` (`0` idle `cx.update` wakes & timer-gated static holds), fixed `taskbar_hide` `5s` `ABM_GETSTATE` cache, and `KillTimer` cleanup in `explorer_catch`. |

---

## Controls & Shortcuts

| Control / Shortcut | Action |
| --- | --- |
| `Win + 1..9` | Launch or switch to pinned EasyDock / EasyEdge apps |
| Scroll on **Volume** | Adjust system master volume |
| Scroll on any **App Icon** | Adjust that app's per-application audio volume |
| Drag from **EasyPocket** | Strictly **COPY** one file or `Drag All` staged files into any folder / Desktop (never cuts) |
| Click **EasyPower** (or middle-click **EasyBattery**) | Cycle Windows Power Mode (`Balanced` → `Best Performance` → `Best Power Efficiency`) |
| Middle-click **EasyClock** | View system uptime & ISO week details |
| Hold `Alt` while dragging an **EasyWidget** | Free placement without magnetic edge/sibling snapping |
| Right-click any **Island / Bar / Gap** | Open shell quick actions & EasyShell Hub launcher |
| `Esc` or Right-click in **EasySnip** | Cancel snip capture overlay cleanly |

---

## Quick Start

1. Download **`EasyDock-v1.0.5-win64.zip`** (or the individual executables) from [**GitHub Releases (`v1.0.5`)**](https://github.com/Ummad-mk/EasyShell/releases/tag/v1.0.5).
2. Extract **`EasyDock.exe`**, **`EasyDockHub.exe`**, and **`easydock-shellguard.exe`** into the same folder.
3. Launch **`EasyDock.exe`** to start EasyShell, or open **`EasyDockHub.exe`** to customize EasyBar, themes, EasyWidgets, startup autostart, and power settings.

### Crash-Safe Taskbar Recovery
If Windows' taskbar ever needs manual restoration outside the Hub UI:
```powershell
.\easydock-shellguard.exe --restore-taskbar
```

---

## Architecture

| Crate | Responsibility |
| --- | --- |
| `crates/easydock` | `EasyDock.exe` & `EasyDockHub.exe` binaries — EasyBar, EasyPill, EasyEdge, EasyDock, EasyPlay, EasyPocket, EasySnip, EasyClip, 6 EasyWidgets, EasyOSD, EasyStats, EasyBattery, 8 themes, and EasyShell Hub UI |
| `crates/rf-glass` | Direct3D 11 + DirectComposition + Windows.Graphics.Capture / Desktop Duplication HLSL blur/refraction engine |
| `crates/rf-win` | Windows shell integration, OLE copy-only multi-folder drag-and-drop (`dnd.rs`), Modern Standby power lifecycle & EcoQoS, AppBar work-area reservations, WASAPI FFT spectrum, SMTC media, WinRT Bluetooth/OCR/Weather, Lenovo `EnergyDrv`, and telemetry `Sampler` |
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
