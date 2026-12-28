# EasyShell v1.3.1

- **Safe Wake** closes EasyShell normally for sleep or when the locked display turns off. In Windows Explorer mode, a lightweight companion relaunches it after Windows unlocks and Explorer answers responsiveness checks. Safe Wake is on by default and can be switched off under **EasyShell Hub → System**.
- **Tray recovery** retains the local icon list during slow Explorer replies. Transient forwarding failures no longer trigger repeated system-wide requests to re-register tray icons.
- **Wake diagnostics** now write the trace to disk as it is recorded. The recorder targets a 35-minute arming window and a 4 GiB file budget. If the helper stops before merging, the report's recording subfolder retains the raw data for recovery.

The previous long-sleep trace showed EasyShell's main thread ready to run while Windows delayed scheduling it. Safe Wake keeps the shell out of the early wake period. The Windows scheduling cause remains under investigation.

Exit the older version normally and keep the three executables together in the new release folder. Restart EasyShell and verify a full lid sleep and password unlock. **Start with Windows** continues to control automatic launch on a fresh sign-in after boot.
