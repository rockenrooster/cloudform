; Cloudform-Setup.exe, made with Inno Setup 6 like the other projects' installers. The release
; workflow builds it from the release's server zip:
;   iscc /DAppVersion=0.1.20 /DSourceDir=<unzipped server zip> /DOutputDir=dist installer\Cloudform.iss
; Setup copies the payload to a temporary folder and runs its `cloudform.exe install`, which lays out
; the install folder the updater swaps versions in, registers and starts the service, opens the
; firewall and starts the tray icon at every sign-in; over an older version it updates it.
; Uninstall stops and removes the service and its files. Your folders and CloudForm's data
; (C:\ProgramData\Cloudform) stay.
#define AppName "CloudForm"
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\payload"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
; The service keeps this entry's version and date current after updating itself: crates/cf-server/src/programs.rs
; names the same AppId.
AppId={{599233AD-78CF-4DE3-81C9-99A305A32CE2}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
AppPublisherURL=https://github.com/rockenrooster/cloudform
AppSupportURL=https://github.com/rockenrooster/cloudform
DefaultDirName={autopf}\Cloudform
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=Cloudform-Setup
SetupIconFile=cloudform.ico
UninstallDisplayIcon={app}\cloudform.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
VersionInfoVersion={#AppVersion}
VersionInfoCompany={#AppName}
VersionInfoDescription={#AppName} Setup
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Options:"; Flags: unchecked

[Files]
; The server, tray icon, phone app and ffmpeg: `cloudform.exe install` copies them into place.
Source: "{#SourceDir}\*"; DestDir: "{tmp}\payload"; Flags: recursesubdirs ignoreversion
Source: "cloudform.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\cloudform-tray.exe"; Parameters: "--open"; IconFilename: "{app}\cloudform.ico"; Comment: "Open CloudForm in your browser"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\cloudform-tray.exe"; Parameters: "--open"; IconFilename: "{app}\cloudform.ico"; Comment: "Open CloudForm in your browser"; Tasks: desktopicon

[Run]
Filename: "http://localhost:8420/"; Description: "Open CloudForm to finish setting it up"; Flags: shellexec postinstall skipifsilent nowait runasoriginaluser

[UninstallRun]
Filename: "{app}\cloudform-tray.exe"; Parameters: "--exit"; Flags: runhidden waituntilterminated; RunOnceId: "CloseTray"
Filename: "{app}\cloudform.exe"; Parameters: "uninstall"; Flags: runhidden waituntilterminated; RunOnceId: "RemoveService"

[UninstallDelete]
; Only what CloudForm itself puts in its folder, never the whole folder.
Type: filesandordirs; Name: "{app}\versions"
Type: files; Name: "{app}\cloudform.exe*"
Type: files; Name: "{app}\cloudform-tray.exe*"
Type: files; Name: "{app}\ffmpeg.exe"
Type: files; Name: "{app}\ffprobe.exe"
Type: files; Name: "{app}\current"
Type: files; Name: "{app}\previous"
Type: files; Name: "{app}\update-*.json"
Type: files; Name: "{app}\install.log"
Type: dirifempty; Name: "{app}"

[Code]
// The running tray icon holds its program open: close it before setup replaces the program.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\cloudform-tray.exe')) then
    Exec(ExpandConstant('{app}\cloudform-tray.exe'), '--exit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;

// After the files: install (or update) the service from the payload, then start the tray icon
// for whoever ran setup. The install's output goes to install.log, named if it fails.
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
  LogFile: String;
begin
  if CurStep <> ssPostInstall then
    Exit;
  LogFile := ExpandConstant('{app}\install.log');
  WizardForm.StatusLabel.Caption := 'Setting up the CloudForm service...';
  if not Exec(ExpandConstant('{cmd}'), '/C ""' + ExpandConstant('{tmp}\payload\cloudform.exe') +
      '" install --install-dir "' + ExpandConstant('{app}') + '" > "' + LogFile + '" 2>&1"',
      '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
  begin
    // (No line may start with "#": the preprocessor would take it for a directive.)
    SuppressibleMsgBox('CloudForm''s service could not be set up (code ' + IntToStr(Code) + ').' + #13#10#13#10 +
      'The details are in ' + LogFile, mbCriticalError, MB_OK, IDOK);
    Exit;
  end;
  ExecAsOriginalUser(ExpandConstant('{app}\cloudform-tray.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;
