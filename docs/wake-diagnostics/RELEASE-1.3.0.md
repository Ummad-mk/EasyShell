# EasyShell v1.3.0

This Windows x64 release adds emergency recovery and on-demand recording for slow or frozen desktops after Modern Standby.

- **Emergency exit.** When EasyShell is hiding the Windows taskbar, press **Ctrl+Alt+Shift+E** using left Alt. Shell Guard requests a normal exit and gives EasyShell two seconds to respond. If the process remains alive, the guard ends that process and restores the Windows taskbar. Start EasyShell again when ready.
- **Diagnose next wake.** Open **EasyShell Hub → System → Diagnose next wake** and approve the administrator prompt. A separate process records Windows thread scheduling and wait stacks. After wake, it probes EasyShell and Explorer separately. It saves the trace after three minutes or when it receives an emergency save request. It also attempts to save if it observes the original EasyShell process exit during the wake.
- **Local reports.** Open **EasyShell Hub → System → Wake reports** to find the timeline and Windows Performance Recorder trace. The recorder uses bounded memory and cancels if it observes no wake within an hour. Review a trace before sharing it because it can contain process names and paths.

## Update

Exit the older EasyShell normally. Extract the Windows ZIP into a new folder and keep all three executables together. Launch `EasyShell.exe`. Existing settings and notes carry over.

## Verify the wake issue on the affected laptop

Use the same sleep method, power source and sign-in steps for both recordings.

1. Save work, arm a recording with EasyShell running and reproduce the stall. Record the local time and what appeared to be blocked. If the desktop freezes and EasyShell is hiding the taskbar, use **Ctrl+Alt+Shift+E**. Check the report folder after recovery.
2. Close EasyShell, arm another recording from the Hub and repeat the same sleep and wake steps.
3. Compare the timeline timestamps with **CPU Usage (Precise)** in Windows Performance Analyzer. Examine the EasyShell UI thread, the Explorer taskbar thread and any dependency that is running, blocked or ready but unscheduled during the stall. Use the same recordings to verify a targeted change.

The earlier logs confirm EasyShell UI stalls and a subsequent Explorer crash. The root cause of the laptop-wide freeze still requires the matched wake recordings.
