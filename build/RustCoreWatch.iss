; RustCoreWatch Modular Installer Script for Inno Setup 6.7+
; Modern Windows 11 dynamic Light/Dark UI, grouped 34-module selection,
; optional Hardware Sensor Helper & PawnIO, and Finish-page Start with Windows toggle.

#ifndef MyAppName
  #define MyAppName "RustCoreWatch"
#endif
#ifndef MyAppVersion
  #define MyAppVersion "2.0.0"
#endif
#ifndef MyVersionInfo
  #define MyVersionInfo "2.0.0.0"
#endif
#ifndef MyAppExeName
  #define MyAppExeName "RustCoreWatch.exe"
#endif
#ifndef StageDir
  #define StageDir "..\dist\RustCoreWatch-2.0.0"
#endif
#define KoFiURL "https://ko-fi.com/rustcorewatch"

[Setup]
AppId={{4C8D9E2B-7F31-4B94-A128-9E5F02C7A613}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher=CoreWatch
AppPublisherURL=https://github.com/jonathan820612/CoreWatch-Host-Engine
AppSupportURL=https://github.com/jonathan820612/CoreWatch-Host-Engine/issues
AppUpdatesURL=https://github.com/jonathan820612/CoreWatch-Host-Engine/releases
VersionInfoVersion={#MyVersionInfo}
VersionInfoProductName={#MyAppName}
VersionInfoProductTextVersion={#MyAppVersion}
VersionInfoDescription=RustCoreWatch Modular Installer
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
CloseApplications=yes
CloseApplicationsFilter=RustCoreWatch.exe,CoreWatchSensorHelper.exe
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=RustCoreWatch-{#MyAppVersion}-Setup
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
ChangesEnvironment=yes
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic windows11
WizardSizePercent=115,115
WizardBackColor=#f4f7fb
WizardBackColorDynamicDark=#141923
WizardImageFile=wizard-side-light.png
WizardImageFileDynamicDark=wizard-side-dark.png
WizardSmallImageFile=wizard-header-light.png
WizardSmallImageFileDynamicDark=wizard-header-dark.png
WizardImageStretch=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel1=Welcome to RustCoreWatch Setup
WelcomeLabel2=This wizard installs [name/ver] — a native Rust system telemetry dashboard, standalone RGB lighting studio, diagnostics lab, and operations suite.%n%nAnti-Cheat Safe by Design: zero DLL injection, zero game memory hooks, and automatic Anti-Cheat Safe Mode for Riot Vanguard, Easy Anti-Cheat, and BattlEye.%n%nOn the next steps you can choose a preset or pick the exact tabs and optional hardware components you want installed.
SelectComponentsDesc=Choose a preset or pick the exact tabs and modules you want enabled in RustCoreWatch.
SelectComponentsLabel2=Manage modules in the Modules window or by re-running Setup.

[Types]
Name: "full"; Description: "Full Suite — All 34 Tabs & Modules (Recommended)"
Name: "essentials"; Description: "Home & Essentials — Telemetry, Diagnostics, Protection, Storage & RGB"
Name: "gamer"; Description: "Gamer & RGB Enthusiast — Telemetry, RGB Studio, Profiles, Network & Alerts"
Name: "creator"; Description: "Creator & Streamer — Creator Studio, Telemetry, Thermal Lab, RGB, Storage & Homelab"
Name: "developer"; Description: "Developer Workstation — Full Dev & Work, Network, Diagnostics & RGB"
Name: "itpro"; Description: "IT & SysAdmin Suite — Network, Diagnostics, Security, SSH, Homelab & Devices"
Name: "custom"; Description: "Custom — Pick & Choose Individual Tabs"; Flags: iscustom

[Components]
Name: "core"; Description: "RustCoreWatch Core Engine & Live Telemetry Dashboard (Required)"; Types: full essentials gamer creator developer itpro custom; Flags: fixed

; Modular Tabs (Grouped to match RustCoreWatch navigation)
Name: "tabs"; Description: "Feature Tabs & Modules"; Types: full essentials gamer creator developer itpro
Name: "tabs\top"; Description: "Top-Level Suites"; Types: full essentials gamer creator developer itpro
Name: "tabs\top\netmanager"; Description: "Network Manager, Diagnostics & Hosts File Editor"; Types: full gamer creator developer itpro
Name: "tabs\top\tasksports"; Description: "Tasks, Services, Ports, File Locksmith & PATH Editor"; Types: full essentials gamer creator developer itpro
Name: "tabs\top\diagx"; Description: "UltimaDiagX (Crash & Event Analyzer)"; Types: full essentials gamer creator developer itpro

Name: "tabs\dev"; Description: "Dev & Work"; Types: full creator developer itpro
Name: "tabs\dev\github"; Description: "GitHub Manager"; Types: full developer
Name: "tabs\dev\jira"; Description: "Jira Manager"; Types: full developer
Name: "tabs\dev\wsl"; Description: "WSL Manager"; Types: full developer
Name: "tabs\dev\docker"; Description: "Docker & Local Dev Services"; Types: full developer
Name: "tabs\dev\sshcerts"; Description: "SSH Hosts & Certificate Inspector"; Types: full developer itpro
Name: "tabs\dev\homelab"; Description: "CoreWatch LAN Mesh & Homelab Fleet (Proxmox VE, TrueNAS, Home Assistant & OPNsense)"; Types: full creator developer itpro

Name: "tabs\ops"; Description: "Ops & Guard"; Types: full essentials gamer creator developer itpro
Name: "tabs\ops\alerts"; Description: "Smart Alerts & Watchdog Rules"; Types: full essentials gamer creator developer itpro
Name: "tabs\ops\snapshots"; Description: "System Snapshots & Diff"; Types: full essentials itpro
Name: "tabs\ops\backupsync"; Description: "Backup & Folder Sync Manager"; Types: full essentials creator developer itpro
Name: "tabs\ops\battery"; Description: "Battery & Wireless Peripherals"; Types: full essentials
Name: "tabs\ops\phonelink"; Description: "Phone Link (Android Hub — Live SMS/RCS, Notifications, Clipboard, ADB & scrcpy)"; Types: full essentials developer
Name: "tabs\ops\security"; Description: "Security & Repair Toolkit"; Types: full essentials itpro

Name: "tabs\gaming"; Description: "Gaming & RGB"; Types: full essentials gamer creator developer
Name: "tabs\gaming\creatorstudio"; Description: "Creator Studio (OBS WebSocket v5, Audio Guard, USB Map, Key Lights, Control Deck & Media)"; Types: full creator
Name: "tabs\gaming\gameblackbox"; Description: "Gaming Capture & Compare (90s Rolling Buffer & A/B Compare)"; Types: full essentials gamer developer
Name: "tabs\gaming\gameprofiles"; Description: "Per-Game Performance & Telemetry Profiles (Hybrid/X3D Routing & Proof Mode)"; Types: full essentials gamer developer
Name: "tabs\gaming\steamprofile"; Description: "Gaming Library (Steam, Epic, GOG, EA, Ubisoft, Open Launchers & Cross-Store Game Roulette)"; Types: full essentials gamer
Name: "tabs\gaming\gamepad"; Description: "Input & HID Diagnostics Lab (Gamepad, ANSI Keyboard, Mouse & Generic HID)"; Types: full essentials gamer developer
Name: "tabs\gaming\gamingdevices"; Description: "Gaming & Wireless Device Manager (Controllers, Earbuds, Phones)"; Types: full essentials gamer developer
Name: "tabs\gaming\rgbstudio"; Description: "RGB Lighting Studio (Direct USB HID / NVAPI / SMBus)"; Types: full essentials gamer creator developer

Name: "tabs\system"; Description: "System & Hardware"; Types: full essentials gamer creator developer itpro
Name: "tabs\system\profiles"; Description: "System Profiles & Modes"; Types: full essentials gamer creator developer itpro
Name: "tabs\system\startup"; Description: "Startup Apps Manager"; Types: full essentials gamer developer itpro
Name: "tabs\system\sharing"; Description: "SMB Sharing Center"; Types: full itpro
Name: "tabs\system\apps"; Description: "App Center (Apps, Bulk Uninstall, Leftover Scanner, Bundles & Updates)"; Types: full essentials gamer creator developer itpro
Name: "tabs\system\diskmap"; Description: "Disk Map & Safe Disk/Cache Cleaner"; Types: full essentials gamer creator developer itpro
Name: "tabs\system\writewatch"; Description: "SSD Write Monitor (Live SSD Write & Wear Monitor)"; Types: full essentials gamer creator developer itpro
Name: "tabs\system\devices"; Description: "Devices & Drivers Tree"; Types: full itpro
Name: "tabs\system\organizer"; Description: "File Organizer"; Types: full essentials creator
Name: "tabs\system\thermal"; Description: "Thermal & Cooling Lab (Temps, AIO/Pump, Fan Control & Health Diagnostics)"; Types: full essentials gamer creator developer itpro
Name: "tabs\system\boardmap"; Description: "Interactive Motherboard Blueprint (Editable PCB & Live Sensor Map)"; Types: full gamer itpro
Name: "tabs\system\plugins"; Description: "Plugins & Extension SDK (Native Rust & PowerShell Extensions)"; Types: full essentials gamer developer itpro
Name: "tabs\system\winsystem"; Description: "Windows System (Reversible OS Preferences, Privacy, Lockout Safety & Explorer UX)"; Types: full essentials gamer creator developer itpro

; Optional Companion Tools & Hardware Sensor Helper
Name: "extras"; Description: "Optional Hardware Sensors & Companion Tools"; Types: full essentials gamer creator developer itpro
#ifdef HasSensors
Name: "extras\sensors"; Description: "Full Hardware Sensor & Fan Control Helper (Legacy LibreHardwareMonitor — skip for Riot Vanguard/EAC games; prefer PawnIO)"; Types: custom
#endif
#ifdef HasFleetAgent
Name: "extras\agent"; Description: "CoreWatch Remote Fleet Companion Agent (corewatch-agent.exe for Homelab/LAN hosts)"; Types: full developer itpro
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "Shortcuts:"
Name: "priv_user"; Description: "Standard User mode (Recommended — no UAC prompt; GPU sensors & HID/NVAPI RGB)"; GroupDescription: "Launch Privilege Mode:"; Flags: exclusive
Name: "priv_admin"; Description: "Administrator mode (Auto-elevate — CPU die temps via PawnIO, SMBus RAM RGB & System controls)"; GroupDescription: "Launch Privilege Mode:"; Flags: exclusive unchecked
Name: "installpawnio"; Description: "Install PawnIO signed kernel driver via WinGet (Anti-Cheat & Defender safe — recommended for CPU die temps & SMBus RAM RGB)"; GroupDescription: "Hardware Drivers:"; Check: not IsPawnIoInstalled; Flags: unchecked
Name: "installvigem"; Description: "Install ViGEmBus signed virtual controller driver via WinGet (optional — disable virtual controller bridge during competitive anti-cheat matches)"; GroupDescription: "Hardware Drivers:"; Check: not IsVigemInstalled; Flags: unchecked
Name: "dev_path"; Description: "Add RustCoreWatch folder to User PATH (run --smoke-test, --sensor-status, --rgb-probe from terminal)"; GroupDescription: "Developer Options:"; Flags: unchecked
Name: "dev_plugins_shortcut"; Description: "Create Start Menu shortcut to the Plugins SDK folder"; GroupDescription: "Developer Options:"; Flags: unchecked
Name: "dev_diag_shortcut"; Description: "Create Start Menu shortcut for Developer Diagnostics CLI (sensor status & SHA-256 self-check)"; GroupDescription: "Developer Options:"; Flags: unchecked

[Files]
Source: "{#StageDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion; Components: core
Source: "{#StageDir}\build-info.json"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist; Components: core
Source: "{#StageDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist; Components: core
#ifdef HasFleetAgent
Source: "{#StageDir}\corewatch-agent.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist; Components: extras\agent
#endif
#ifdef HasSensors
Source: "{#StageDir}\sensors\*"; DestDir: "{app}\sensors"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist; Components: extras\sensors
#endif
Source: "{#StageDir}\pawnio\*"; DestDir: "{app}\pawnio"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist; Components: core

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "com.corewatch.rust.dashboard"
Name: "{group}\Plugins SDK Folder"; Filename: "{localappdata}\com.corewatch.rust.dashboard\plugins"; Tasks: dev_plugins_shortcut
Name: "{group}\Developer Diagnostics CLI"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoExit -NoProfile -Command ""Write-Host '=== RustCoreWatch Developer Diagnostics ===' -ForegroundColor Cyan; Get-FileHash -LiteralPath '{app}\{#MyAppExeName}' -Algorithm SHA256 | Format-List; if (Test-Path '{app}\build-info.json') {{ Get-Content '{app}\build-info.json' }; & '{app}\{#MyAppExeName}' --sensor-status | Out-Host"""; WorkingDir: "{app}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: dev_diag_shortcut
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; AppUserModelID: "com.corewatch.rust.dashboard"

[Registry]
; Register AppUserModelId so Windows 10/11 Action Center displays native RustCoreWatch toast notifications
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\com.corewatch.rust.dashboard"; ValueType: string; ValueName: "DisplayName"; ValueData: "RustCoreWatch"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\com.corewatch.rust.dashboard"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\{#MyAppExeName}"; Flags: uninsdeletekey

[UninstallDelete]
Type: files; Name: "{app}\installed-modules.json"
Type: filesandordirs; Name: "{app}\sensors"

[Run]
Filename: "winget.exe"; Parameters: "install --id namazso.PawnIO --source winget --accept-package-agreements --accept-source-agreements"; StatusMsg: "Installing PawnIO signed kernel driver via WinGet..."; Flags: waituntilterminated runhidden; Tasks: installpawnio; Check: not IsPawnIoInstalled
Filename: "winget.exe"; Parameters: "install --id ViGEm.ViGEmBus --source winget --accept-package-agreements --accept-source-agreements"; StatusMsg: "Installing ViGEmBus signed virtual controller driver via WinGet..."; Flags: waituntilterminated runhidden; Tasks: installvigem; Check: not IsVigemInstalled
Filename: "{app}\{#MyAppExeName}"; Description: "Launch RustCoreWatch"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#MyAppExeName}"; Description: "Relaunch RustCoreWatch after update"; Flags: nowait postinstall skipifnotsilent; Check: HasRelaunchSwitch

[Code]
var
  StartWithWindowsCheck: TNewCheckBox;
  FinishHintLabel: TNewStaticText;
  FinishSupportLink: TNewLinkLabel;

procedure OpenKoFi(Sender: TObject; const Link: String; LinkType: TSysLinkType);
var
  ErrorCode: Integer;
begin
  if not ShellExecAsOriginalUser('open', '{#KoFiURL}', '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode) then
    MsgBox('Open this address in your browser to support the developer:' + #13#10 +
      '{#KoFiURL}', mbInformation, MB_OK);
end;

function CreateSupportLink(Page: TNewNotebookPage; Left, Width: Integer): TNewLinkLabel;
begin
  Result := TNewLinkLabel.Create(Page);
  Result.Parent := Page;
  Result.Left := Left;
  Result.Width := Width;
  Result.Caption := 'Please help support the developer on <a href="{#KoFiURL}">Ko-fi</a>.';
  Result.OnLinkClick := @OpenKoFi;
  Result.AdjustHeight;
end;

function IsPawnIoInstalled(): Boolean;
begin
  Result := DirExists(ExpandConstant('{commonpf}\PawnIO')) or
            RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\PawnIO');
end;

function IsVigemInstalled(): Boolean;
begin
  Result := RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\ViGEmBus');
end;

procedure AddDirToUserPath(const Dir: String);
var
  CurPath, CleanDir, NewPath: String;
begin
  CleanDir := RemoveBackslashUnlessRoot(Trim(Dir));
  if CleanDir = '' then Exit;
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', CurPath) then
    CurPath := '';
  if Pos(';' + Uppercase(CleanDir) + ';', ';' + Uppercase(CurPath) + ';') > 0 then
    Exit;
  if (CurPath <> '') and (CurPath[Length(CurPath)] <> ';') then
    NewPath := CurPath + ';' + CleanDir
  else
    NewPath := CurPath + CleanDir;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', NewPath);
end;

procedure RemoveDirFromUserPath(const Dir: String);
var
  CurPath, CleanDir, Remaining, Entry, OutPath: String;
  SepPos: Integer;
begin
  CleanDir := Uppercase(RemoveBackslashUnlessRoot(Trim(Dir)));
  if CleanDir = '' then Exit;
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', CurPath) then Exit;
  if Pos(';' + CleanDir + ';', ';' + Uppercase(CurPath) + ';') = 0 then Exit;
  Remaining := CurPath;
  OutPath := '';
  while Remaining <> '' do begin
    SepPos := Pos(';', Remaining);
    if SepPos > 0 then begin
      Entry := Trim(Copy(Remaining, 1, SepPos - 1));
      Delete(Remaining, 1, SepPos);
    end else begin
      Entry := Trim(Remaining);
      Remaining := '';
    end;
    if (Entry <> '') and (Uppercase(RemoveBackslashUnlessRoot(Entry)) <> CleanDir) then begin
      if OutPath <> '' then OutPath := OutPath + ';';
      OutPath := OutPath + Entry;
    end;
  end;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', OutPath);
end;

function IsStartWithWindowsConfigured(): Boolean;
var
  Existing: String;
begin
  Result := RegKeyExists(
    HKLM,
    'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\RustCoreWatch_AutoStart'
  ) or (RegQueryStringValue(
    HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Run',
    'RustCoreWatch',
    Existing
  ) and (Trim(Existing) <> ''));
end;

function IsUpgradeInstall(): Boolean;
begin
  Result := FileExists(ExpandConstant('{localappdata}\com.corewatch.rust.dashboard\dashboard-preferences.json')) or
            IsStartWithWindowsConfigured();
end;

procedure InitializeWizard();
var
  WelcomeSupportLink: TNewLinkLabel;
begin
  if not WizardSilent() then begin
    WelcomeSupportLink := CreateSupportLink(WizardForm.WelcomePage,
      WizardForm.WelcomeLabel2.Left, WizardForm.WelcomeLabel2.Width);
    WelcomeSupportLink.Top := WizardForm.WelcomeLabel2.Top +
      WizardForm.WelcomeLabel2.Height + ScaleY(12);
    FinishSupportLink := CreateSupportLink(WizardForm.FinishedPage,
      WizardForm.FinishedLabel.Left, WizardForm.FinishedLabel.Width);
  end;

  StartWithWindowsCheck := TNewCheckBox.Create(WizardForm.FinishedPage);
  StartWithWindowsCheck.Parent := WizardForm.FinishedPage;
  StartWithWindowsCheck.Caption := 'Start RustCoreWatch automatically with Windows (optional)';
  if IsUpgradeInstall() then
    StartWithWindowsCheck.Checked := IsStartWithWindowsConfigured()
  else
    StartWithWindowsCheck.Checked := False;

  FinishHintLabel := TNewStaticText.Create(WizardForm.FinishedPage);
  FinishHintLabel.Parent := WizardForm.FinishedPage;
  FinishHintLabel.Caption := 'Tip: On first launch, the in-app Setup Wizard lets you customize theme, layout, telemetry, Admin/User mode, and visible tabs.';
  FinishHintLabel.WordWrap := True;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpFinished then begin
    // Keep Launch RustCoreWatch cleanly sized and position Start with Windows right below it
    if WizardForm.RunList.Visible then begin
      WizardForm.RunList.Height := ScaleY(28);
      StartWithWindowsCheck.Left := WizardForm.RunList.Left + ScaleX(3);
      StartWithWindowsCheck.Top := WizardForm.RunList.Top + WizardForm.RunList.Height + ScaleY(4);
      StartWithWindowsCheck.Width := WizardForm.RunList.Width - ScaleX(6);
    end else begin
      StartWithWindowsCheck.Left := WizardForm.FinishedLabel.Left;
      StartWithWindowsCheck.Top := WizardForm.FinishedLabel.Top + WizardForm.FinishedLabel.Height + ScaleY(16);
      StartWithWindowsCheck.Width := WizardForm.FinishedLabel.Width;
    end;
    StartWithWindowsCheck.Height := ScaleY(22);

    FinishHintLabel.Left := StartWithWindowsCheck.Left;
    FinishHintLabel.Top := StartWithWindowsCheck.Top + StartWithWindowsCheck.Height + ScaleY(12);
    FinishHintLabel.Width := StartWithWindowsCheck.Width;
    WizardForm.AdjustLabelHeight(FinishHintLabel);

    if FinishSupportLink <> nil then begin
      FinishSupportLink.Top := FinishHintLabel.Top + FinishHintLabel.Height + ScaleY(12);
    end;
  end;
end;

procedure AppendModuleIfSelected(const CompName, ModId: String; var List: String; var NotFirst: Boolean);
begin
  if WizardIsComponentSelected(CompName) then begin
    if NotFirst then
      List := List + ',';
    List := List + '"' + ModId + '"';
    NotFirst := True;
  end;
end;

function GetSwitchValue(const Name: String): String;
var
  I: Integer;
  Prefix, Arg: String;
begin
  Result := '';
  Prefix := '/' + Uppercase(Name) + '=';
  for I := 1 to ParamCount do begin
    Arg := ParamStr(I);
    if Copy(Uppercase(Arg), 1, Length(Prefix)) = Prefix then begin
      Result := Copy(Arg, Length(Prefix) + 1, MaxInt);
      Exit;
    end;
  end;
end;

function HasRelaunchSwitch(): Boolean;
begin
  Result := GetSwitchValue('RELAUNCH') = '1';
end;

function BoolToJson(const Value: Boolean): String;
begin
  if Value then Result := 'true' else Result := 'false';
end;

procedure ApplyInstallConfiguration(const IncludeStartup: Boolean; const StartupEnabled: Boolean; const RunAsAdmin: Boolean);
var
  ExePath, DataDir, JsonText: String;
begin
  ExePath := ExpandConstant('{app}\{#MyAppExeName}');
  if not FileExists(ExePath) then Exit;

  DataDir := ExpandConstant('{localappdata}\com.corewatch.rust.dashboard');
  ForceDirectories(DataDir);
  if WizardIsTaskSelected('dev_plugins_shortcut') then
    ForceDirectories(DataDir + '\plugins');

  // Hand off installer choices via install-defaults.json (consumed cleanly on next launch;
  // avoids spawning a hidden child binary or schtasks.exe during Setup).
  JsonText := '{' + #13#10 +
    '  "applyManifest": true,' + #13#10 +
    '  "runAsAdmin": ' + BoolToJson(RunAsAdmin);
  if IncludeStartup then
    JsonText := JsonText + ',' + #13#10 + '  "startWithWindows": ' + BoolToJson(StartupEnabled);
  JsonText := JsonText + #13#10 + '}' + #13#10;
  SaveStringToFile(DataDir + '\install-defaults.json', JsonText, False);

  if IncludeStartup then begin
    if StartupEnabled then begin
      RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'RustCoreWatch');
      RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'RustCoreWatch', '"' + ExePath + '" --autostart');
    end else begin
      RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'RustCoreWatch');
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ModList, JsonText, SetupType, StartupParam, AdminParam: String;
  NotFirst, WantAdmin: Boolean;
begin
  if CurStep = ssPostInstall then begin
    ModList := '';
    NotFirst := False;

    AppendModuleIfSelected('tabs\top\netmanager', 'netmanager', ModList, NotFirst);
    AppendModuleIfSelected('tabs\top\tasksports', 'tasksports', ModList, NotFirst);
    AppendModuleIfSelected('tabs\top\diagx', 'diagx', ModList, NotFirst);

    AppendModuleIfSelected('tabs\dev\github', 'github', ModList, NotFirst);
    AppendModuleIfSelected('tabs\dev\jira', 'jira', ModList, NotFirst);
    AppendModuleIfSelected('tabs\dev\wsl', 'wsl', ModList, NotFirst);
    AppendModuleIfSelected('tabs\dev\docker', 'docker', ModList, NotFirst);
    AppendModuleIfSelected('tabs\dev\sshcerts', 'sshcerts', ModList, NotFirst);
    AppendModuleIfSelected('tabs\dev\homelab', 'homelab', ModList, NotFirst);

    AppendModuleIfSelected('tabs\ops\alerts', 'alerts', ModList, NotFirst);
    AppendModuleIfSelected('tabs\ops\snapshots', 'snapshots', ModList, NotFirst);
    AppendModuleIfSelected('tabs\ops\backupsync', 'backupsync', ModList, NotFirst);
    AppendModuleIfSelected('tabs\ops\battery', 'battery', ModList, NotFirst);
    AppendModuleIfSelected('tabs\ops\phonelink', 'phonelink', ModList, NotFirst);
    AppendModuleIfSelected('tabs\ops\security', 'security', ModList, NotFirst);

    AppendModuleIfSelected('tabs\system\profiles', 'profiles', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\startup', 'startup', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\sharing', 'sharing', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\apps', 'apps', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\apps', 'updates', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\apps', 'appstore', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\diskmap', 'diskmap', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\writewatch', 'writewatch', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\creatorstudio', 'creatorstudio', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\gameblackbox', 'gameblackbox', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\gameprofiles', 'gameprofiles', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\steamprofile', 'steamprofile', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\gamepad', 'gamepad', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\gamingdevices', 'gamingdevices', ModList, NotFirst);
    AppendModuleIfSelected('tabs\gaming\rgbstudio', 'rgbstudio', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\devices', 'devices', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\organizer', 'organizer', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\thermal', 'thermal', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\boardmap', 'boardmap', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\plugins', 'plugins', ModList, NotFirst);
    AppendModuleIfSelected('tabs\system\winsystem', 'winsystem', ModList, NotFirst);

    if not WizardIsComponentSelected('extras\sensors') then
      DelTree(ExpandConstant('{app}\sensors'), True, True, True);

    SetupType := WizardSetupType(False);
    if SetupType = '' then
      SetupType := 'full';

    JsonText := '{' + #13#10 +
      '  "schemaVersion": 2,' + #13#10 +
      '  "version": "{#MyAppVersion}",' + #13#10 +
      '  "installType": "' + SetupType + '",' + #13#10 +
      '  "installedModules": [' + ModList + ']' + #13#10 +
      '}' + #13#10;
    SaveStringToFile(ExpandConstant('{app}\installed-modules.json'), JsonText, False);

    if WizardIsTaskSelected('dev_path') then
      AddDirToUserPath(ExpandConstant('{app}'));

    // Apply manifest & Launch Privilege Mode (also handles /VERYSILENT with /STARTUP=0|1 and /ADMIN=0|1)
    if WizardSilent() then begin
      StartupParam := GetSwitchValue('STARTUP');
      AdminParam := GetSwitchValue('ADMIN');
      if AdminParam <> '' then
        WantAdmin := (AdminParam = '1') or (Lowercase(AdminParam) = 'true')
      else
        WantAdmin := WizardIsTaskSelected('priv_admin');
      ApplyInstallConfiguration(
        StartupParam <> '',
        (StartupParam = '1') or (Lowercase(StartupParam) = 'true'),
        WantAdmin
      );
    end else begin
      ApplyInstallConfiguration(False, False, WizardIsTaskSelected('priv_admin'));
    end;
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpFinished) and (not WizardSilent()) then begin
    // Apply final Finish-page Start with Windows & Launch Privilege Mode BEFORE Launch RustCoreWatch runs
    ApplyInstallConfiguration(True, StartWithWindowsCheck.Checked, WizardIsTaskSelected('priv_admin'));
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
  ResultCode: Integer;
begin
  if CurUninstallStep = usPostUninstall then begin
    RemoveDirFromUserPath(ExpandConstant('{app}'));
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'RustCoreWatch');
    if RegKeyExists(HKLM, 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\RustCoreWatch_AutoStart') then
      Exec('schtasks.exe', '/Delete /TN "RustCoreWatch_AutoStart" /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    DataDir := ExpandConstant('{localappdata}\com.corewatch.rust.dashboard');
    if DirExists(DataDir) and (not UninstallSilent()) then begin
      if MsgBox(
        'Do you also want to remove your saved RustCoreWatch preferences, profiles, and snapshots?' + #13#10 + #13#10 +
        'Folder: ' + DataDir,
        mbConfirmation,
        MB_YESNO or MB_DEFBUTTON2
      ) = IDYES then begin
        DelTree(DataDir, True, True, True);
      end;
    end;
  end;
end;
