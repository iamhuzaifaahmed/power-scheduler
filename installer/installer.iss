; Inno Setup script for Power Scheduler. Build with installer\build.ps1.

#define AppName "Power Scheduler"
#define AppVersion "1.0.0"
#define AppExe "PowerScheduler.exe"

[Setup]
AppId=com.tit.powerscheduler
AppName={#AppName}
AppVersion={#AppVersion}
DefaultDirName={autopf}\PowerSchedulerTIT
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
OutputDir=Output
OutputBaseFilename=PowerScheduler-Setup
Compression=lzma2
SolidCompression=yes
; Per-user install: no administrator password needed.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
UninstallDisplayIcon={app}\{#AppExe}
SetupIconFile=..\assets\app.ico

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Run]
Filename: "{app}\{#AppExe}"; Flags: nowait

[UninstallRun]
; Otherwise the scheduled tasks would stay behind.
Filename: "{app}\{#AppExe}"; Parameters: "--remove-tasks"; Flags: waituntilterminated; RunOnceId: "RemoveTasks"
