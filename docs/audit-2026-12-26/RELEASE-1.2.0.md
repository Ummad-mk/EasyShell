# EasyShell 1.2.0 validation build

- EasyNotes can search note text, filter by color and task status, delete one task, and remove a checkbox while keeping its text. It keeps a recovery journal and a copy of the previous saved revision.
- EasyNote and EasyPocket highlight their EasyBar buttons while open.
- Widgets has its own EasyBar button and panel. Notification Center keeps its bell and notification controls. The compact notification pill opens the center and shows unread count or Do Not Disturb.
- EasyStats labels committed memory correctly, separates GPU activity from memory use, skips some off-tab probes, and adds process search and a Last wake timing summary.
- Settings → Appearance can select an MP4 for silent desktop playback, pause it or restore the static background. Playback requires an available Windows wallpaper layer.
- Windows geometry callbacks are coalesced during app tasks. Wake logs report when layout and glass recovery complete and how long they ran on the UI thread.

Before publishing as stable, verify real sleep and wake on the affected Windows PC, reboot with unsaved and saved notes, and test the wallpaper with an audio-bearing video, Explorer restart and multiple displays. The logs and geometry change do not establish the cause of the reported minute of lag.

The full EasyStats history and hardware views, monitoring alerts, the Widgets shortcut and layout editing, and wallpaper preview and Fill controls remain in the [combined plan](PLAN.md).
