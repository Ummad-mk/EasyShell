# EasyShell 1.2.0

- EasyNotes keeps checkboxes visible while you type a task. Press Enter to add another checkbox. Search, color and task filters, row actions, and recovery are also included.
- EasyNote and EasyPocket highlight their EasyBar buttons while open.
- Widgets has its own EasyBar button and panel. Notification Center keeps its bell and notification controls. The compact notification pill opens the center and shows unread count or Do Not Disturb.
- EasyStats labels committed memory correctly, separates GPU activity from memory use, skips some off-tab probes, and adds process search and a Last wake timing summary.
- EasyBattery shows apps ranked by recent CPU activity, battery, CPU and GPU temperatures where available, and a Heat Guard switch on the Battery tab.
- Settings → Appearance can select an MP4 for silent desktop playback, pause it or restore the static background. Playback requires an available Windows wallpaper layer.
- Windows geometry callbacks are coalesced during app tasks. Wake logs report when layout and glass recovery complete and how long they ran on the UI thread.
- The Windows package uses `EasyShell.exe`, `EasyShellHub.exe`, and `easyshell-shellguard.exe`. The app still reads the existing settings directory and recognizes older companion names.

The reported minute of lag still needs a controlled sleep and wake comparison on the affected PC. Reboot recovery and live video playback also need hands-on Windows verification.

The full EasyStats history and hardware views, monitoring alerts, the Widgets shortcut and layout editing, and wallpaper preview and Fill controls remain in the [combined plan](PLAN.md).
