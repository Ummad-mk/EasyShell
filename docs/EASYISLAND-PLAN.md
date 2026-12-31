# EasyIsland improvement plan

Fix duplicate Windows and EasyIsland banners first. Follow with timer and panel fixes, then an optional next-event card and improved media controls. EasyPocket already stages files and supports dragging them back out. A shortcut from an Island file alert is a possible follow-up.

## Issues found in the original implementation

- **Timers** — Pausing stores the remaining seconds, but resuming rounds them up to a whole minute and rebuilds the timer. The timeout callback also emits its alert and sound outside the check that validates the timer is still current. [Timer implementation](../crates/easydock/src/dock/easy_island.rs#L896)
- **Alerts** — Every slider update goes into the same 24-entry history as actionable alerts. The latest alert also becomes the active banner unconditionally, so rapid volume changes can displace a timer completion or download. App hush uses a process-local set, and the Alerts view exposes it through right-click. [Alert insertion](../crates/easydock/src/dock/easy_island.rs#L737), [Alerts view](../crates/easydock/src/dock/easy_island.rs#L2777)
- **Panel interaction** — The expanded panel opens through mouse-driven controls without a panel-level keyboard handler. Placement clamps horizontal origin but uses fixed tab dimensions and no bottom-edge clamp. When the panel is already open, the resize path uses its original monitor. These are source findings for live verification. [Panel placement and opening](../crates/easydock/src/dock/easy_island.rs#L1560)
- **Refresh cadence** — The Island loop runs every 120 ms at rest and requests a redraw on each tick while a timer is active. The loop already accounts for suspension and Energy Saver. Measure shell idle and playing CPU before changing cadence. [Live tick](../crates/easydock/src/dock/easy_island.rs#L268)

## Ideas from comparable products

| Reference | What to adapt |
| --- | --- |
| WinIsland and Boring Notch document file shelves and calendar integration. | EasyPocket already covers the file shelf. Adapt the calendar idea by surfacing the next EasyCalendar event. [WinIsland](https://github.com/zHeuzy2/WinIsland), [Boring Notch](https://github.com/TheBoredTeam/boring.notch#readme) |
| ModernFlyouts documents per-module settings, monitor selection, and adjustable timeouts. | Give volume, brightness, and status alerts separate controls, with a clear Windows flyout fallback. [ModernFlyouts](https://github.com/ModernFlyouts-Community/ModernFlyouts#features--) |
| Apple’s Live Activities guidance uses compact and expanded presentations for different levels of detail. | Keep one primary activity visible, show a secondary indicator only when it helps, and put actions in the panel. [Apple Live Activities](https://developer.apple.com/design/human-interface-guidelines/live-activities) |

## Delivery order

### One banner per app notification

EasyIsland previously mirrored the latest Windows app notification after the notification count rose. Windows could show its own banner for the same event. Count changes could also miss an update at the same count or reduce several arrivals to one preview. [Notification bridge](../crates/easydock/src/dock/notif_state.rs)

Put **App notification banners** in Hub under Notifications. Default to Windows banners and keep the EasyNotifications bell and history available. Offer EasyIsland banners per app after the user turns off that app’s Windows banners and leaves Notification Center enabled. The Hub can open the relevant Windows settings and explain how to switch back. The documented Windows listener observes notifications and supports dismissal. It provides no pre-display interception for another app’s banner. [Microsoft notification listener](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener), [Windows notification settings](https://support.microsoft.com/en-us/windows/experience/notifications-and-do-not-disturb-in-windows)

Track notification IDs from the listener and reconcile the current list when multiple changes arrive together. Use that same list for the bell and Island previews. Group bursts by app, open the app’s group in EasyNotifications from the preview, and honor Do Not Disturb for Island banners while keeping history accessible. When listener access is denied or revoked, surface that status with a route to restore Windows banners for apps configured for EasyIsland.

Verify one banner per event in both configurations on Windows 10 and 11. Cover bursts from one and several apps, replacements at the same count, opening or clearing the notification panel, app mute, Do Not Disturb, sleep, and permission loss. Check that existing installs stop mirroring on upgrade and that users can re-enable Island banners by app.

| Priority | Work | Acceptance check |
| --- | --- | --- |
| P0 · First release | **Fix timer resume and completion.** Preserve the original duration and exact remaining time. Use one active completion identity and validate it before updating state, displaying an alert, or playing a sound. | Pause at 23 seconds and resume at 23 seconds. Reset or replace a timer near expiry and see exactly one completion from the active timer. |
| P0 · First release | **Separate system feedback from actionable alerts.** Coalesce repeated slider updates into one transient display. Give timer completion and actionable alerts priority over sliders, retain recent downloads and screenshots, and add visible mute and unmute controls. Keep OTP content short-lived and out of persisted history. | Hold a volume key through a timer completion. The timer alert remains discoverable, a recent download stays in history, and DND suppresses ordinary app banners. |
| P0 · First release | **Make the panel usable on any supported display.** Add a configurable shortcut, visible keyboard focus, tab and control navigation, Escape, and focus return. Respect reduced motion. Fit the panel within the monitor work area and anchor it to the initiating monitor. | Open, change tabs, act, and close using only the keyboard. Repeat on mixed-DPI monitors, after display removal, and after sleep. |
| P1 · Feature release | **Add an optional Up Next card.** Show the next timed event from the existing EasyCalendar feed with its start time and an Open Calendar action. Let users hide titles in the collapsed pill. | A changed or canceled event updates from the existing feed. With no upcoming event or no feed, the pill falls back to its configured idle display. |
| P1 · Feature release | **Improve media controls.** Explore a picker for simultaneous Windows media sessions. Make seek and transport controls reflect session capabilities. | With a browser and Spotify both active, actions follow the selected session. |
| P2 · Follow-up | **Clarify AI Usage and GitHub status.** Show last refresh and distinguish disconnected, stale, and empty data. | A failed connector refresh preserves the timestamp on the last successful result and offers a retry. |
| P2 · Optional | **Add an EasyPocket shortcut to file alerts.** Offer **Stage in EasyPocket** on completed downloads and saved screenshots, using the existing staging action. | Choose the action on a download alert and find the file in EasyPocket. |
| P2 · Prototype | **Add Bluetooth headset status.** Surface connection changes and battery percentage when Windows exposes it. | Test a headset with and without battery reporting, including sleep and reconnect. An unavailable reading never appears as zero. |

Use the existing [Island presentation model](../crates/rf-win/src/island_model.rs) for priority tests and [Hub Island settings](../crates/easydock/src/settings_app/pages.rs#L527) for new preferences. Share state with [EasyPocket](../crates/easydock/src/dock/drop_pocket.rs#L154) and EasyCalendar so actions and event data stay consistent across surfaces.

Run the first-release checks on Windows 10 and 11 in side-by-side preview and normal mode. Include fullscreen exit, sleep and Safe Wake, Energy Saver, and 100% and 150% scaling. Record idle CPU and visible playback CPU before and after the refresh changes. Candidate optimizations are stopping waveform updates when hidden and redrawing a settled countdown when its displayed second changes.

The implementation keeps Windows as the default banner surface. A selected app shows Island banners after the user confirms that its Windows banners are off. The Hub lists the routed apps so the user can mute them or switch back even when the notification listener has lost permission. The volume and brightness replacement shares a switch because Windows draws both through the same native flyout. Keyboard and charger alerts have their own switch.

The settings and rollout steps are in the [feature guide](../README.md#notifications-widgets-and-media). End-to-end Windows 10 and Windows 11 behavior and before/after CPU measurements require live sessions with the updated build.
