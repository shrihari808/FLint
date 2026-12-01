; FLint for Windows: per-user installer (no admin rights).
;
; Built by .github/workflows/release.yml:
;   iscc /DAppVersion=0.3.0-beta.1 /DStageDir=<staging folder> /DOutputDir=<output folder> FLint.iss
;
; The staging folder holds: flint-daemon.exe, flintd.exe, FLint.vst3\ (bundle folder),
; LICENSE.txt, and docs\ (README, licences, third-party notices).
;
; Installs:
;   %LOCALAPPDATA%\Programs\FLint\flint-daemon.exe, flintd.exe, docs\
;   %LOCALAPPDATA%\Programs\Common\VST3\FLint.vst3   (per-user VST3 folder from the VST3 spec)
;   HKCU\...\Run "FLint" = "...\flintd.exe"          (optional: start at login)
; The plugin finds the daemon in %LOCALAPPDATA%\Programs\FLint (DaemonClient::findDaemonExecutable).
; User data (%LOCALAPPDATA%\FLint\FLint\data) is never touched by install or uninstall.

#ifndef AppVersion
  #define AppVersion "0.0.0-dev"
#endif
#ifndef StageDir
  #define StageDir "stage"
#endif
#ifndef OutputDir
  #define OutputDir "out"
#endif

[Setup]
; Keep this AppId forever: it is how upgrades and the uninstaller find an existing install.
AppId={{C379C854-376D-4D44-90BD-94DE8F783047}
AppName=FLint
AppVersion={#AppVersion}
AppVerName=FLint {#AppVersion}
AppPublisher=The FLint authors
AppPublisherURL=https://github.com/shrihari808/FLint
AppSupportURL=https://github.com/shrihari808/FLint/issues
AppUpdatesURL=https://github.com/shrihari808/FLint/releases
DefaultDirName={localappdata}\Programs\FLint
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=FLint-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
LicenseFile={#StageDir}\LICENSE.txt
UninstallDisplayName=FLint
UninstallDisplayIcon={app}\flint-daemon.exe
VersionInfoVersion=0.0.0.0
SetupLogging=yes

[Messages]
WelcomeLabel2=This installs FLint {#AppVersion} for your user account only (no administrator rights needed).%n%nPlease close FL Studio before continuing.

[Tasks]
Name: "autostart"; Description: "Start FLint in the background when I log in (recommended, so collaborators' versions arrive while FL Studio is closed)"

[Files]
Source: "{#StageDir}\flint-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\flintd.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\FLint.vst3\*"; DestDir: "{localappdata}\Programs\Common\VST3\FLint.vst3"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
; Remove the previous plugin bundle completely so no stale files remain inside it.
Type: filesandordirs; Name: "{localappdata}\Programs\Common\VST3\FLint.vst3"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\Programs\Common\VST3\FLint.vst3"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FLint"; ValueData: """{app}\flintd.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\flintd.exe"; Description: "Start FLint now"; Flags: nowait postinstall

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM flintd.exe"; Flags: runhidden; RunOnceId: "StopFlintd"
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM flint-daemon.exe"; Flags: runhidden; RunOnceId: "StopFlintDaemon"

[Code]
// Stop a running daemon so its files can be replaced during an upgrade.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM flintd.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM flint-daemon.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := '';
end;
