# EasyShell v1.2.0 | Desktop stalls after Modern Standby

**27 December 2026 · High severity · Root cause open**

Reviewed Windows records, a three-day SleepStudy, two generations of EasyShell logs, current settings and [source at fd9c913](https://github.com/Ummad-mk/EasyShell/tree/fd9c913ad0456d3dbb9451ccf84ae39eac92615a). All times below are local UTC+05. The app logs use UTC.

## What the evidence supports

The reported symptom is a laptop that becomes almost unusable for 2–3 minutes after waking with EasyShell running. The strongest EasyShell lead is the **tray relay between other applications and Windows Explorer**. It remained active when Explorer communication failed during a power change. Other programs requesting synchronous tray updates can wait on that path. We have no thread trace showing how long they waited or what initially delayed Explorer.

The strongest recurring Windows lead is **LenovoFnAndFunctionKeys**. Its service missed 30-second deadlines around several wakes across multiple app versions. This could reflect a service problem or a shared bottleneck affecting the service and Explorer. No direct dependency on that service was found in the reviewed EasyShell paths.

The latest incident contains two separate delays. A wake was followed quickly by a power-off request, then a measured **128.840-second shutdown**. Only 20 seconds elapsed between keyboard wake and that request. The previous day's lid wake had **129 seconds before power-off**, providing a better window for investigating a long desktop stall. Neither interval measures continuous unresponsiveness. There is no matched run with EasyShell closed.

**First action** — Compare the native Windows tray with EasyShell's tray under the same sleep and power conditions. Keep the Windows taskbar visible for both tests. Leave Lenovo services unchanged so the comparison isolates one EasyShell feature.

## Incident reconstruction

The laptop reports S0 Low Power Idle with networking disconnected under standby policy. S3 is unavailable and hibernation is disabled. The running build and the pre-shutdown log both identify EasyShell 1.2.0. Current settings enable glass, tray hosting and taskbar hiding. Video wallpaper is off. These are the settings observed during the audit, without a historical settings snapshot.

| Dec 27 | Evidence | Interpretation |
|---|---|---|
| 18:19:29 | Kernel-Power 506, idle timeout. EasyShell and the glass engine log suspend. | The application entered its pause path. |
| 18:28:53–58 | Windows exits and returns to standby for battery budget handling. A tray warning follows. | Explorer communication was already unreliable before keyboard input. |
| 19:17:11–12 | Kernel-Power 105 power-source change and 507 AC/DC display burst. | SleepStudy shows battery followed by AC. |
| 19:17:13 | Tray relay reports no timely Explorer answer. | First warning in the final power transition. |
| 19:17:18 | Kernel-Power 506 returns to standby. | A short cycle occurred before user wake. |
| 19:17:28–29 | Two more tray relay warnings. | Both precede the keyboard wake. |
| 19:17:32 | Kernel-Power 507, keyboard input. | Start of the user-wake comparison window. Unlock time is unknown. |
| 19:17:41 | Service Control Manager 7011, LenovoFnAndFunctionKeys, 30,000 ms. | Logged nine seconds after keyboard wake. The whole timeout cannot be assigned to those nine seconds. |
| 19:17:45 | Tray counters still advancing. No EasyShell wake or glass-resumed entry before the old process log ends. | At least part of the app was active. The state of its UI thread is unknown. |
| 19:17:52 | User32 1074 and Diagnostics-Performance 200 start time. | Windows begins power-off. |
| 19:18:03 | winsrvext 100 names EasyShell after 7,125 ms. | Confirmed shutdown responsiveness issue. This warning gives a checkpoint, not the final duration attributable to the app. |
| 19:19:17 and 19:19:34 | Service Control Manager 7043 names Energy Server Service queencreek and Windows Biometric Service. | Both failed to stop cleanly during preshutdown. |
| 19:20:01 | Diagnostic shutdown end time. | Total 128.840 s. Next EasyShell startup at 19:29:25 belongs to a new Windows session. |

### Where the two minutes went during shutdown

Diagnostics-Performance event 200 reports 58.142 s in the user session, 53.128 s in system sessions and 17.569 s in the kernel. The 43.644 s for preshutdown notifications is a subphase. Do not add it again. Windows recorded 35 event-100 delay warnings across ten executable names, including 26 Chrome entries and one EasyShell entry. These can overlap. They cannot be added together or used to divide responsibility by process.

### Cross-checks against earlier activity

* **Dec 26, 16:52:03** — Lid wake on the earlier build. SleepStudy session 77 reports 1,129 ms exit latency. The app logged wake 18 s after the Windows event. Move and resize errors followed at 16:52:34, Start opened at 16:52:35, and the key hook reinstalled at 16:52:54. Lenovo service timeouts appeared at 16:52:32 and 16:53:13. Another app startup was logged at 16:53:59. Power-off began at 16:54:12. Windows flagged EasyDock 1.1.0 at 16:54:27. The UI watchdog's 10.95 s delay overlaps shutdown and another startup, so attribution is ambiguous.
* **Dec 27, 11:03:27** — Keyboard wake. EasyShell logged its own wake at 11:03:37. The ten-second difference can include lock-screen time. Across all five completed app recovery sequences that day, layout finished 798–807 ms and glass 1,800–1,806 ms after the app's own wake. Recorded callback work took 0–1 ms. These timings exclude time before the callback, GPU completion and most workers. App transitions also include screen and lock changes.
* **Dec 20–27** — Of 32 System event 507 records with messages matching Input, Lid or Power Button, 13 had a LenovoFnAndFunctionKeys 7011 within the following 120 seconds. There were 18 such service errors overall. Windows can issue closely spaced events, so windows can overlap. This is a correlation count, not a hang rate. Historical app state and user-perceived lag are unknown for many rows.
* **SleepStudy** — Session 99 reports 1,623 ms exit latency for the AC/DC burst, including 1,379 ms in screen-on. Session 101 ends on keyboard input with no separate exit latency value. Session 102 spans 117.64 s of active time including shutdown. It lacks usable per-process detail. Active time does not measure a freeze. See [Microsoft's SleepStudy guide](https://learn.microsoft.com/en-us/windows-hardware/design/device-experiences/modern-standby-sleepstudy).

## Code audit and recommended changes

### 1. High priority — Limit how much other applications can wait for Explorer

[Tray ownership](../../crates/easydock/src/shell/mod.rs#L16) places EasyShell's Shell_TrayWnd ahead of Explorer's. [WM_COPYDATA handling](../../crates/rf-win/src/trayhost/win.rs#L642) calls the relay before checking whether to skip raising the window. Both [main forwarding](../../crates/rf-win/src/trayhost/win.rs#L156) and [band forwarding](../../crates/rf-win/src/trayhost/win.rs#L585) can synchronously wait on Explorer. The relay continues during sleep transitions even when periodic maintenance pauses.

[Timeout policy](../../crates/rf-win/src/power_lifecycle.rs#L215) requests 100 ms while suspended, at most 250 ms for eight seconds after resume and normally up to 4,000 ms thereafter. [Slow mode](../../crates/rf-win/src/trayhost/win.rs#L69) caps waits at 400 ms but a single success clears it. No shared limit covers a burst of calls. The warning appears only when entering slow mode. A zero [SendMessageTimeoutW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagetimeoutw) result can also mean failure. The code does not distinguish all error causes.

**Evidence against a simple backlog theory** — Between 19:17:15 and 19:17:45, counted messages increased by 11, other forwarded messages by 63, and the main timeout counter stayed at one. The band path shares the warning flag without updating that main counter. No measured two-minute queue is present. The logged failures justify testing this path first.

**Change** — Record separate call counts, elapsed time, errors, maximum nesting and cumulative wait per second for each path. After repeated failures, temporarily stop optional synchronous probes and recover through spaced successful health checks. Preserve required replies, icon ownership and appbar semantics. Never queue borrowed WM_COPYDATA pointers beyond their lifetime. Test slow, disappearing and alternating healthy/unresponsive Explorer targets.

### 2. High priority — Make early wake and lock transitions observable

[Power state](../../crates/rf-win/src/power_lifecycle.rs#L45) remains suspended if any of OS suspend, display off or session locked is true. [Broadcast processing](../../crates/rf-win/src/dock/system.rs#L1320) combines two display signals into one flag and emits a user-facing wake only when the gates clear. [UI monitoring](../../crates/rf-win/src/ui_watch.rs#L40) skips probes while suspended. [Recovery timing](../../crates/easydock/src/dock/host.rs#L2220) starts only after the app receives the combined wake. This leaves the most important part of the latest incident unmeasured. Remaining locked is a valid explanation for the missing wake line.

**Change** — Log each raw transition, signal source, previous and new state, monotonic time and delivery delay. Record last UI heartbeat and first responsive frame separately. Reconcile conflicting display signals against current session and display state. Preserve privacy and power pauses while locked. Test repeated AC changes, missing display signals, both unlock orderings and a second sleep during recovery.

### 3. High priority — Separate window housekeeping from power messages

[Appbar callbacks](../../crates/rf-win/src/dock/system.rs#L1280) can apply reservations directly on the same window procedure that receives power events. [Timer paths](../../crates/rf-win/src/dock/system.rs#L1389) have suspend checks. The direct callback lacks that guard. [Toolbar communication](../../crates/rf-win/src/dock/system.rs#L652) includes synchronous Explorer calls and shell-library fallbacks. [Tray geometry](../../crates/rf-win/src/trayhost/win.rs#L665) is mirrored immediately on display, DPI and settings changes.

**Change** — Accumulate one pending layout change per display generation. Return promptly from broadcasts, perform optional geometry updates only once the display is stable and bound retry work. Measure actual reservation time and fallback calls. No toolbar timeout was logged in the latest incident, so this is a code risk with weaker incident evidence.

### 4. Medium priority — Isolate keyboard hooks, graphics and shutdown

* The [key watchdog](../../crates/rf-win/src/winkey/service.rs#L306) has sleep handling, yet hooks reinstalled about five seconds after two earlier Dec 27 app wakes. No equivalent entry appears during the evening incident. Record hook callback delay and reinstallation reason without collecting key contents. Compare with Win-key and switcher integration disabled separately.
* Glass paused at sleep. Video wallpaper was disabled in the observed settings. No evidence identifies the decoder, temperature polling or GPU as the trigger. Compare a solid backdrop with glass and capture graphics waits before changing rendering or drivers.
* Trace query-end-session, end-session, taskbar restoration and worker exit separately. Give shutdown one shared deadline, preserve note durability and guarantee Explorer recovery. Address the 7.125 s warning independently of wake work.

## Controlled verification

Use the same power plan, peripherals, open applications and sign-in method. Save work first. For each configuration compare a short sleep and a long battery sleep followed by AC reconnection before keyboard wake. Repeat at least three times per condition. Stop if the desktop becomes unusable. Record any shutdown request separately.

| Run | Configuration | What it distinguishes |
|---|---|---|
| A | Exit EasyShell normally and confirm the native taskbar is available | Windows and Lenovo baseline |
| B | EasyShell running, Hub System settings **Hide the Windows taskbar** off and **EasyShell shows the tray icons** off | Other EasyShell components |
| C | Same as B, enable only **EasyShell shows the tray icons** | Tray relay effect |
| D | Same as C, restore taskbar hiding | Taskbar interaction and current configuration |
| E | Repeat the slowest run, changing one feature at a time | Keyboard hooks, switcher, then glass |

Confirm each setting is active after a normal app restart. If A also stalls, prioritize service, Explorer and driver stacks. If C consistently regresses from B, prioritize tray forwarding. If D alone regresses, inspect taskbar restoration, work-area negotiation and display changes. A service timeout in both fast and slow trials weakens it as a stand-alone explanation.

**Capture** — For a failing run and matched control, use Windows Performance Recorder with CPU sampling, thread scheduling and waits, disk I/O and GPU activity. Start before sleep and stop after recovery or 180 seconds after input. In Windows Performance Analyzer compare Explorer, EasyShell, desktop compositor, Lenovo service and idle time. Identify the waiting thread, dependency and elapsed time before attributing the delay. Keep traces private because they may include file paths and application activity.

**Measure** — Log physical wake, screen-on, unlock, first accepted typing in a local editor, first Explorer window response and first EasyShell click separately. Record longest input stall and total tray wait during the first 180 seconds. Proposed release criteria are no multi-second input pauses, first usable desktop within two seconds of the matched Windows baseline, no lost tray icons or duplicate hooks, and successful repeated lock/sleep cycles. Require a reproduced failure and a matching passing run before declaring a fix.

## Evidence handling

Sources were Windows System and Application logs, Diagnostics-Performance/Operational event 200 XML, powercfg /a, powercfg /sleepstudy /duration 3, local EasyDock settings and rustyfiles.log plus its rotated copy. The compatibility directory names persist in v1.2.0. Raw logs and SleepStudy contain machine-specific information and are excluded from the repository. No service, driver, startup setting or running shell was changed. No forced sleep, reboot or live performance recording was performed.
