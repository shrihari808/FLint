; FLint for Windows installer. Needs administrator rights (one UAC prompt).
;
; Built by .github/workflows/release.yml:
;   iscc /DAppVersion=0.3.0-beta.2 /DStageDir=<staging folder> /DOutputDir=<output folder> FLint.iss
;
; The staging folder holds: flint-daemon.exe, flintd.exe, FLint.vst3\ (bundle folder),
; LICENSE.txt, and docs\ (README, licences, third-party notices).
;
; Installs:
;   C:\Program Files\FLint\flint-daemon.exe, flintd.exe, docs\
;   C:\Program Files\Common Files\VST3\FLint.vst3   (the only VST3 folder FL Studio scans)
;   HKCU\...\Run "FLint" = "...\flintd.exe"          (optional: start at login, for the user who
;                                                     ran the installer, written by
;                                                     `flint-daemon autostart enable`)
; Why admin: FL Studio ignores the per-user VST3 folder (%LOCALAPPDATA%\Programs\Common\VST3)
; that beta.1 used, so the plugin never showed up (beta.1 bug #1). Writing to Common Files needs
; admin, and with admin rights per-user folders could resolve to the admin's profile, so the
; daemon goes to Program Files too.
; The plugin finds the daemon in Program Files (DaemonClient::findDaemonExecutable).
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
DefaultDirName={autopf}\FLint
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=no
PrivilegesRequired=admin
; The only per-user areas used are the beta.1 leftovers removed below and the Run value written
; as the original user, both on purpose.
UsedUserAreasWarning=no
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
WelcomeLabel2=This installs FLint {#AppVersion}. Windows will ask for administrator permission, because FL Studio only finds VST3 plugins in C:\Program Files\Common Files\VST3.%n%nPlease close FL Studio before continuing.

[Tasks]
Name: "autostart"; Description: "Start FLint in the background when I log in (recommended, so collaborators' versions arrive while FL Studio is closed)"

[Files]
Source: "{#StageDir}\flint-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\flintd.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\FLint.vst3\*"; DestDir: "{commoncf64}\VST3\FLint.vst3"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
; Remove the previous plugin bundle completely so no stale files remain inside it.
Type: filesandordirs; Name: "{commoncf64}\VST3\FLint.vst3"
; beta.1 installed per user: its plugin copy (which FL Studio never scanned) and its daemon
; folder. Left in place, the plugin would keep launching the old daemon.
Type: filesandordirs; Name: "{localappdata}\Programs\Common\VST3\FLint.vst3"
Type: filesandordirs; Name: "{localappdata}\Programs\FLint"

[UninstallDelete]
Type: filesandordirs; Name: "{commoncf64}\VST3\FLint.vst3"

[Run]
; Start at login for the user who ran the installer (not the admin account that elevated it).
; This also rewrites a beta.1 Run value that points at the old per-user daemon.
Filename: "{app}\flint-daemon.exe"; Parameters: "autostart enable"; Flags: runhidden runasoriginaluser waituntilterminated; Tasks: autostart
Filename: "{app}\flintd.exe"; Description: "Start FLint now"; Flags: nowait postinstall

[UninstallRun]
Filename: "{app}\flint-daemon.exe"; Parameters: "autostart disable"; Flags: runhidden waituntilterminated; RunOnceId: "DisableAutostart"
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

// beta.1 installed per user and registered its uninstaller under HKCU. Its files are removed by
// [InstallDelete]; drop the entry too so "Apps & features" does not list FLint twice.
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{C379C854-376D-4D44-90BD-94DE8F783047}_is1');
end;
