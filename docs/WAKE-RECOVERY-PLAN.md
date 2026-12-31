# EasySpace 0.9.1 Modern Standby investigation

## Next session

Repeat a 17–20 minute lid sleep on Balanced with EasySpace running. Windows and Intel graphics were updated after the last completed test. The planned follow-up recording was stopped before sleep. Start a fresh recording. Confirm the current Lenovo power controller and function-key driver versions before testing because both updates were still offered at the last check.

Keep the charger, peripherals, open apps and unlock steps consistent. Record whether the original host survives sleep. Collect the same parking counters on both power plans. Compare several cycles with the same host behavior before changing defaults. The temporary plan has been removed and Balanced restored.

## Evidence from one laptop

| Run | EasySpace behavior | Power plan | Scheduling recovery after wake |
| --- | --- | --- | ---: |
| Initial | Host survived sleep, then received a stop request | Balanced | 125 s |
| Closed control | Host and helpers absent | Balanced | 81 s |
| After BIOS update | Host survived sleep and remained open | Balanced | 51 s |
| After BIOS update | Safe Wake closed the host and relaunched it after wake | Temporary | 1 s |

Recovery is the first of two consecutive one-second intervals where logical processors 0–15 together ran more than one CPU-second of non-idle work per interval. It measures scheduling distribution, not perceived input latency. Derived from Windows context switches. All four traces reported zero lost events.

During the three slow periods, logical processors 16–19 were over 99% busy while 0–15 averaged under 0.1% busy until recovery. Ready threads waited seconds to run. The closed control shows the slowdown can occur without EasySpace running. The Lenovo function-key service timed out in all three slow runs. Its timeout could be a consequence of delayed scheduling.

During the smooth run, processors 0–15 averaged 38.72% busy over seconds 1–6, before the companion launched the new host. Its windows opened in 843 ms. The temporary Balanced copy set CPMINCORES and CPMINCORES1 to 100 on AC and battery. A separate observer still measured parked processors. The host lifecycle also changed, so this single result cannot establish that the power settings fixed the problem. Sleep durations varied from about 17 to 22 minutes.

## Application issues to address separately

- Shell Guard rejected EasySpace.exe before arming the emergency shortcut. Add the renamed executable to the sibling identity check in crates/rf-shellguard/src/win/procs.rs. Preserve file identity checks and test both accepted and unrelated executables. Verify that registration and hook failures are reported. Do not rely on the shortcut until tested.
- Safe Wake received different host-side lock and display sequences across runs. In the first run the stop command arrived about a minute after wake. Its sender is unknown. Log companion signals, stop sender, confirmed exit and relaunch decisions. Test delayed notifications, shutdown beyond the readiness deadline, missing unlock events, duplicate launch attempts and explicit quit.
- In Explorer mode, keep the Windows taskbar available during failed appbar exchanges or slow startup. Verify tray recovery and shortcuts before changing startup timing. Keep replacement-shell behavior separate.

## Standalone recorder

Build from the repository root on Windows x64 using the .NET Framework compiler. The recorder runs independently of the host and follows both EasyShell and EasySpace UI windows.

~~~powershell
New-Item -ItemType Directory -Force target/WakeRecorder | Out-Null
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /out:target\WakeRecorder\EasySpaceDiagnostics.exe "/resource:tools\WakeRecorder\wake.wprp,wake.wprp" tools\WakeRecorder\Recorder.cs
if ($LASTEXITCODE -ne 0) { throw 'Recorder build failed' }
Start-Process -FilePath .\target\WakeRecorder\EasySpaceDiagnostics.exe -ArgumentList '--elevate'
~~~

Add --test to the arguments for a five-second simulated wake instead. Check the newest report under %LOCALAPPDATA%\EasyDock\WakeReports for ARMED trace=True in timeline.txt before closing the lid. Windows Performance Recorder requires elevation and more than 16 GB free. Without a trace the recorder can still collect CSV samples. GPU counters depend on availability.

Wake detection uses a power event or a sampling gap over 15 seconds plus recent input. A stall can trigger it. The recorder observes three minutes after detection, with a 35-minute arming window and a soft 4 GB raw trace limit. Create an empty stop.txt in the active report folder to save early. Verify the trace save result in the timeline. Keep all reports local because traces may contain process names, paths and other private data.
