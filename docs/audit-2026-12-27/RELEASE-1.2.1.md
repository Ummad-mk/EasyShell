# EasyShell v1.2.1

This Windows x64 patch addresses the EasyShell paths that could prolong a desktop stall during Modern Standby recovery.

- Tray and taskband requests use a 200 ms Explorer timeout, with a lower limit while suspended. A failed send pauses synchronous forwarding for two seconds. Nested requests return without waiting, and EasyShell handles supported icon updates locally during the pause. Once Explorer responds again, EasyShell asks apps to refresh their registrations.
- EasyShell defers tray geometry and coalesces taskbar layout changes during resume. Direct appbar requests use a shorter timeout. During Windows session shutdown, the system window stops requesting appbar removal from Explorer.
- The power listener uses one display signal, preserves the recovery clock across duplicate resume broadcasts and logs separate suspend, display and session transitions.

## Update

Exit the running EasyShell normally. Extract the ZIP into a new folder and keep `EasyShell.exe`, `EasyShellHub.exe` and `easyshell-shellguard.exe` together. Launch `EasyShell.exe`. Existing settings and notes carry over.

## Verification

The 298 targeted tests passed across tray forwarding, the tray message protocol, power transitions, appbar layout and the UI watchdog.

The patch addresses blocking paths found in the [wake audit](WAKE-HANG.md). The reported two-to-three-minute stall still needs a controlled sleep and wake replay on the affected laptop. Windows also recorded recurring Lenovo function-key service timeouts.
