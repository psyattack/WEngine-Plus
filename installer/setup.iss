; WEngine-Plus installer (Inno Setup 7).
;
; Built only in CI by .github/workflows/release.yml; the compiler is never part of the product.
; The pinned compiler release and its SHA-256 live in that workflow.
;
; AppId must stay in sync with INSTALLER_APP_ID in crates/core/src/update.rs: the updater tells an
; installed copy from a portable one through the uninstall registry key Inno creates from it
; (`...\Uninstall\{AppId}_is1` and its InstallLocation value), and a unit test in that module reads
; the AppId line below so the two cannot drift apart unnoticed.
;
; Installation form: WEngine-Plus is either unzipped (portable) or installed by this script into
; `{autopf}\WEngine-Plus` (installed). Only an installed copy gets the setup EXE as an update
; package; a portable copy replaces its own EXE. The updater never falls back across the two modes.
;
; Where the app keeps its files:
;   * The installed program files live in `{app}`: WEngine-Plus.exe, LICENSE,
;     THIRD_PARTY_NOTICES.md and Inno's uninstaller. `{app}` is NOT made writable for standard users:
;     the launcher and the daemon never write there and run without elevation.
;   * All runtime data lives in `%LOCALAPPDATA%\WEngine-Plus`, the per-user data directory: the
;     launcher configuration, the API token, metadata, Steam session, download accounts, plugins,
;     the portable .NET runtime, daily logs, update-state.json, update staging (downloaded archive,
;     staged portable executable, staged setup) and the installer's own update log
;     `WEngine-Plus-update.log`. That directory is owned by the signed-in user, so the non-elevated
;     launcher and daemon can write there without an ACL change to the program folder.
;   * The only files that may transiently appear next to the installed executable are the rollback
;     images of a portable update (`WEngine-Plus.exe.old`, `.failed`, `.update`). An installed copy
;     updates through the setup and never creates them.
;
; Updates: the launcher downloads the release's WEngine-Plus-Setup-<version>-Windows-x64.exe into
; the data directory, verifies its size and SHA-256, re-hashes it from a read-only lock and runs it
; silently with
; `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both /LOG="<data_dir>\WEngine-Plus-update.log"`.
; PrepareToInstall closes every running WEngine-Plus process first, then [Run] restarts the app in
; the mode the update was started from:
;   * UpdateMode=gui  - restart only the launcher UI;
;   * UpdateMode=both - restart the daemon (`--daemon`) and the launcher UI;
;   * no UpdateMode   - a normal installation: the final page offers "Launch WEngine-Plus", which
;                       starts the launcher UI only (the user enables the daemon from the launcher,
;                       which also registers autostart; the installer never creates autostart).
;
; Uninstall: `[UninstallRun]` executes `{app}\WEngine-Plus.exe --uninstall` before any files are
; removed. That maintenance command stops the daemon, removes the autostart value, restores
; original Wallpaper Engine frontend by removing the loader line (and removes the overlay) and deletes the
; AppData runtime data directory. `[UninstallDelete]` removes `{localappdata}\WEngine-Plus` as a
; fallback in case `--uninstall` could not run. The uninstaller then deletes the installed files.
; The Wallpaper Engine scripts directory is never touched by `[UninstallDelete]`.
;
; Autostart is HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WEngine-Plus and is owned by the
; launcher: installing does not create it. The uninstaller deletes it in [Code] (and the app's
; `--uninstall` command removes it as well).

#define AppName "WEngine-Plus"
#define AppPublisher "psyattack"
#define AppUrl "https://github.com/psyattack/WEngine-Plus"

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppVersion4
  #define AppVersion4 "0.0.0.0"
#endif

[Setup]
; Keep in sync with INSTALLER_APP_ID in crates/core/src/update.rs.
AppId={{9E4B7C21-6D3A-4F85-B2E7-1C8A5D0F6B34}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
AppCopyright={#AppPublisher}
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} installer
VersionInfoProductName={#AppName}
VersionInfoVersion={#AppVersion4}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=auto
AllowNoIcons=yes
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
UsedUserAreasWarning=no
SetupMutex=WEnginePlusSetupMutex
Compression=lzma2/max
SolidCompression=yes
CloseApplications=no
RestartApplications=no
SetupLogging=yes
WizardStyle=modern
SetupIconFile=..\assets\logo.ico
UninstallDisplayIcon={app}\WEngine-Plus.exe
OutputDir=..\dist_artifacts
OutputBaseFilename=WEngine-Plus-Setup-{#AppVersion}-Windows-x64

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\WEngine-Plus.exe"; DestDir: "{app}"; Flags: ignoreversion
; License and third-party notices ship next to the executable; the same three files are in the
; portable zip (Synector composition: executable, LICENSE, THIRD_PARTY_NOTICES.md; no README).
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\WEngine-Plus.exe"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\WEngine-Plus.exe"; Tasks: desktopicon

[Registry]
; App Paths lets Win+R / Explorer / `start WEngine-Plus` find the launcher. No autostart value is
; written here: HKCU Run\WEngine-Plus is registered only when the user enables the daemon.
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\WEngine-Plus.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\WEngine-Plus.exe"; Flags: uninsdeletekey

[Run]
; Silent update restarts WEngine-Plus in the mode the update was started from. `runascurrentuser`
; starts the launcher and daemon as the user who ran the update, not as the elevated installer.
Filename: "{app}\WEngine-Plus.exe"; Parameters: "--daemon"; Flags: nowait runascurrentuser; Check: ShouldRestartDaemon
Filename: "{app}\WEngine-Plus.exe"; Flags: nowait runascurrentuser; Check: ShouldRestartGui
; An interactive install offers a "Launch WEngine-Plus" checkbox on the final page; silent installs
; without UpdateMode stay quiet (`skipifsilent`). This starts the launcher only, not the daemon.
Filename: "{app}\WEngine-Plus.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: postinstall nowait skipifsilent runascurrentuser; Check: IsNormalInstall

[UninstallRun]
; Inno runs [UninstallRun] before removing any files. `--uninstall` is the app's maintenance
; command: it stops the daemon, restores Wallpaper Engine's scripts.js by removing the loader line,
; removes the overlay, removes autostart and deletes the AppData runtime data directory. It runs
; elevated like the uninstaller itself, which is what restoring files under Program Files needs;
; the uninstaller then deletes the installed files below.
Filename: "{app}\WEngine-Plus.exe"; Parameters: "--uninstall"; Flags: runhidden waituntilterminated skipifdoesntexist; RunOnceId: "WEnginePlusRestore"

[UninstallDelete]
; Fallback for the per-user runtime data directory `%LOCALAPPDATA%\WEngine-Plus` (configuration,
; token, metadata, sessions, accounts, plugins, .NET runtime, logs, update-state.json, update
; staging and the installer's update log). `--uninstall` in [UninstallRun] removes it first; this
; catches whatever it could not remove, for example when the executable was missing or damaged.
; Only the app's own per-user data directory is deleted here. The Wallpaper Engine scripts
; directory is never touched by the uninstaller: only the app knows where it is and how to restore
; the original frontend.
Type: filesandordirs; Name: "{localappdata}\WEngine-Plus"

[Code]
var
  UpdateMode: String;

function InitializeSetup(): Boolean;
var
  CommandTail: String;
begin
  // "/UpdateMode=gui" or "/UpdateMode=both" is passed by the built-in updater; empty means a normal
  // installation started by the user or by deployment tooling. Inno's parameter handling is
  // case-insensitive; the command-tail parse is a fallback in case the parameter constant cannot be
  // read this early.
  UpdateMode := ExpandConstant('{param:UpdateMode|}');
  if UpdateMode = '' then
  begin
    CommandTail := Uppercase(GetCmdTail);
    if Pos('/UPDATEMODE=BOTH', CommandTail) > 0 then
      UpdateMode := 'both'
    else if Pos('/UPDATEMODE=GUI', CommandTail) > 0 then
      UpdateMode := 'gui';
  end;
  Result := True;
end;

function IsNormalInstall(): Boolean;
begin
  Result := UpdateMode = '';
end;

function ShouldRestartGui(): Boolean;
begin
  Result := (UpdateMode = 'gui') or (UpdateMode = 'both');
end;

function ShouldRestartDaemon(): Boolean;
begin
  Result := UpdateMode = 'both';
end;

procedure KillWEnginePlusProcesses();
var
  ResultCode: Integer;
begin
  // The executables are replaced in place, so every instance must be gone first: the launcher UI,
  // the daemon (same WEngine-Plus.exe with --daemon) and any update it started. A normal close
  // (`taskkill` without /F) comes first so a daemon can shut down gracefully; the force pass only
  // catches whatever ignored the request. The legacy 0.9.x helper (`wengine-helper.exe`) ran from
  // the Wallpaper Engine scripts directory and is also stopped when present so it cannot lock or
  // rewrite files while the new version is installed.
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM WEngine-Plus.exe /T', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM wengine-helper.exe /T', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  Sleep(1500);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM WEngine-Plus.exe /T', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM wengine-helper.exe /T', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  // Give Windows a moment to release the image handles before [Files] replaces the executable.
  Sleep(1200);
end;

procedure RemoveAutostartValue();
begin
  // Autostart is HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WEngine-Plus, created only by
  // the launcher when the user enables the daemon. Deleting a missing value is a no-op; the
  // in-app `--uninstall` maintenance command removes it too.
  RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WEngine-Plus');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  NeedsRestart := False;
  KillWEnginePlusProcesses();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    // Stop the app before [UninstallRun] launches `--uninstall` and before files are deleted; the
    // uninstaller is not a WEngine-Plus process, so it keeps running. Then drop the per-user
    // autostart value even when `--uninstall` could not run or the data directory was already
    // removed.
    KillWEnginePlusProcesses();
    RemoveAutostartValue();
  end;
end;
