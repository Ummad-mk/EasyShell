#define MyAppName "EasySpace"
#define MyAppVersion "0.9.4"
#define MyAppPublisher "EasySpace"
#define MyAppURL "https://github.com/Ummad-mk/EasySpace"
#define MyAppExeName "EasySpace.exe"
#define MyHubExeName "EasySpaceHub.exe"
#define MyGuardExeName "easyshell-shellguard.exe"
#define ReleaseDir "..\releases\0.9.4-stable"

#if GetVersionNumbersString(AddBackslash(SourcePath) + ReleaseDir + "\" + MyAppExeName) != MyAppVersion + ".0"
  #error EasySpace.exe does not match the installer version
#endif
#if GetVersionNumbersString(AddBackslash(SourcePath) + ReleaseDir + "\" + MyHubExeName) != MyAppVersion + ".0"
  #error EasySpaceHub.exe does not match the installer version
#endif
#if GetVersionNumbersString(AddBackslash(SourcePath) + ReleaseDir + "\" + MyGuardExeName) != MyAppVersion + ".0"
  #error ShellGuard does not match the installer version
#endif

[Setup]
AppId={{8D6B4F1A-7C9E-4A31-9B5E-2F41A6E0C813}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
VersionInfoVersion={#MyAppVersion}.0
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#ReleaseDir}
OutputBaseFilename=EasySpace-Setup-v{#MyAppVersion}-win64
SetupIconFile=..\assests\EasyShell.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Start {#MyAppName} automatically when I sign in to Windows"; GroupDescription: "Startup:"

[Files]
Source: "{#ReleaseDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\{#MyHubExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\{#MyGuardExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\RELEASE-NOTES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{group}\{#MyAppName} Hub"; Filename: "{app}\{#MyHubExeName}"; IconFilename: "{app}\{#MyHubExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "EasySpace"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyGuardExeName}"; Parameters: "--restore-taskbar"; Flags: runhidden skipifdoesntexist; RunOnceId: "RestoreTaskbar"
