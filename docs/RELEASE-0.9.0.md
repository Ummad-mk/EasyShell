# EasySpace v0.9.0

## Notifications

- Windows is the default for app banners. To move an app’s banner to EasyIsland, choose **Set up Island banners** beside the app in EasyNotifications. Turn off **Show notification banners** for that app in Windows Settings, keep Notification Center enabled, and confirm in EasyNotifications.
- EasyIsland groups bursts by app. Open a banner to jump to its group in EasyNotifications. Mute an app’s Island previews without losing its notification history.
- Repeated volume and brightness changes use a single transient display, leaving Island alert history available for timers, downloads, and screenshots.

## EasyIsland

- Quick timers resume with the exact time remaining. Resetting or replacing a timer cancels its previous completion.
- Use a configurable shortcut to open EasyIsland on the monitor under the pointer. Navigate with the keyboard and close with Escape. The panel respects reduced motion and fits the monitor’s work area.
- Enable **Calendar Up Next** to surface the next timed event from EasyCalendar. Choose between active media apps in the Media tab, and enable Bluetooth audio alerts to see headset connections and available battery readings.
- AI Usage and GitHub show refresh status. Download and saved screenshot alerts can stage files in the existing EasyPocket.

## Windows downloads

| File | Purpose |
| --- | --- |
| `EasySpace-Setup-v0.9.0-win64.exe` | Per-user Windows installer with optional startup and desktop shortcut. |
| `EasySpace-v0.9.0-win64.zip` | Portable bundle with the shell, Hub, shell guard, and release notes. |
| `SHA256SUMS.txt` | Checksums for the release files. |

Exit EasySpace before upgrading. For a portable upgrade, extract the ZIP to a fresh folder and start EasySpace from that folder.

The release build and automated tests were verified locally. Live testing across Windows 10 and 11, including mixed-DPI displays and Bluetooth devices, is pending.
