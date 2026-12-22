#ifndef AppVersion
  #define AppVersion "1.0.13"
#endif
#ifndef StageDir
  #define StageDir "..\dist\Lore-" + AppVersion + "-windows-x64"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{8E9A5D1B-4C72-4D90-9A1F-6B2F7E3D8C10}
AppName=Lore
AppVersion={#AppVersion}
AppVerName=Lore {#AppVersion}
AppPublisher=Panagiotis Smponias
AppPublisherURL=https://github.com/Panolix/Lore
AppSupportURL=https://github.com/Panolix/Lore/issues
AppUpdatesURL=https://github.com/Panolix/Lore/releases
AppCopyright=Copyright © 2025-2026 Panagiotis Smponias. Source: CC-BY-NC-SA-4.0; release binaries: AGPL-3.0.
AppComments=Local-first, privacy-focused teaching-material knowledge base for lesson-planning agents
DefaultDirName={localappdata}\Programs\Lore
DefaultGroupName=Lore
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
LicenseFile={#StageDir}\RELEASE-LICENSING.txt
OutputDir={#OutputDir}
OutputBaseFilename=Lore-{#AppVersion}-windows-x64-setup
SetupIconFile=..\crates\lore-app\assets\lore.ico
UninstallDisplayIcon={app}\lore.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
CloseApplications=yes
RestartApplications=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
VersionInfoCompany=Panagiotis Smponias
VersionInfoCopyright=Copyright © 2026 Panagiotis Smponias. Source: CC-BY-NC-SA-4.0; release binaries: AGPL-3.0.
VersionInfoDescription=Lore Setup
VersionInfoProductName=Lore
VersionInfoProductVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "Add Lore CLI (lore.exe) to your user PATH"; GroupDescription: "Command Line:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
Type: files; Name: "{group}\Quick Start Guide.lnk"

[Icons]
Name: "{group}\Lore"; Filename: "{app}\lore-app.exe"
Name: "{group}\{cm:UninstallProgram,Lore}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Lore"; Filename: "{app}\lore-app.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:NewUserPath}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\lore-app.exe"; Description: "{cm:LaunchProgram,Lore}"; Flags: nowait postinstall skipifsilent

[Code]
const
  LegacyUninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9A5D1B-4C72-4D90-9A1F-6B2F7E3D8C10}_is1';

procedure StopLoreProcesses;
var
  ResultCode: Integer;
  PowerShellCommand: string;
begin
  // Close the desktop app and its child tree first.
  Exec('taskkill.exe', '/IM lore-app.exe /T /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);

  // Close only Lore-owned sidecar Python/LibreOffice processes and
  // llama-server instances launched from this install or the per-user runtime
  // folder. Unrelated developer Python processes are never touched.
  PowerShellCommand :=
    '$app = ''' + ExpandConstant('{app}') + '''; ' +
    '$root = Join-Path $env:LOCALAPPDATA ''Lore\runtimes\llama''; ' +
    'Get-CimInstance Win32_Process | Where-Object { ' +
    '($_.Name -in @(''python.exe'',''pythonw.exe'') -and $_.ExecutablePath -and $_.ExecutablePath -like ($app + ''\*'')) -or ' +
    '($_.Name -eq ''llama-server.exe'' -and $_.ExecutablePath -and ($_.ExecutablePath -like ($app + ''\*'') -or $_.ExecutablePath -like ($root + ''\*''))) -or ' +
    '($_.Name -in @(''soffice.exe'',''soffice.bin'') -and $_.CommandLine -and $_.CommandLine -like (''*lore-soffice-*'')) ' +
    '} | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }';
  Exec('powershell.exe', '-NoProfile -ExecutionPolicy Bypass -Command "' + PowerShellCommand + '"', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(500);
end;

function UninstallerPath(const Command: string): string;
var
  Trimmed: string;
  QuotePos: Integer;
begin
  Trimmed := Trim(Command);
  if (Length(Trimmed) > 0) and (Trimmed[1] = '"') then
  begin
    QuotePos := Pos('"', Copy(Trimmed, 2, Length(Trimmed)));
    if QuotePos > 0 then
      Result := Copy(Trimmed, 2, QuotePos - 1)
    else
      Result := '';
  end
  else
  begin
    QuotePos := Pos(' ', Trimmed);
    if QuotePos > 0 then
      Result := Copy(Trimmed, 1, QuotePos - 1)
    else
      Result := Trimmed;
  end;
end;

function LegacyMachineInstallKeyExists: Boolean;
begin
  Result :=
    RegKeyExists(HKLM64, LegacyUninstallKey) or
    RegKeyExists(HKLM32, LegacyUninstallKey);
end;

function RemoveLegacyMachineInstall: string;
var
  UninstallString: string;
  Uninstaller: string;
  ResultCode: Integer;
  Tries: Integer;
begin
  Result := '';
  UninstallString := '';
  if not RegQueryStringValue(HKLM64, LegacyUninstallKey, 'UninstallString', UninstallString) then
    RegQueryStringValue(HKLM32, LegacyUninstallKey, 'UninstallString', UninstallString);
  if UninstallString = '' then
  begin
    Result := 'An old all-users installation of Lore was detected. Uninstall it from Settings > Apps, then run this installer again.';
    exit;
  end;
  Uninstaller := UninstallerPath(UninstallString);
  if (Uninstaller = '') or (not FileExists(Uninstaller)) then
  begin
    Result := 'An old all-users installation of Lore was detected but its uninstaller could not be found. Remove it from Settings > Apps, then run this installer again.';
    exit;
  end;
  // Legacy all-users installs require elevation to uninstall.
  if not ShellExec('runas', Uninstaller, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
  begin
    Result := 'An old all-users installation of Lore must be uninstalled before installing this per-user version. Uninstall Lore from Settings > Apps, then run this installer again.';
    exit;
  end;
  if ResultCode <> 0 then
  begin
    Result := 'The old all-users Lore uninstaller did not complete successfully. Uninstall Lore from Settings > Apps, then run this installer again.';
    exit;
  end;
  for Tries := 1 to 30 do
  begin
    if not LegacyMachineInstallKeyExists then
      exit;
    Sleep(500);
  end;
  if LegacyMachineInstallKeyExists then
    Result := 'The old all-users Lore installation is still registered. Uninstall Lore from Settings > Apps, then run this installer again.';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  NeedsRestart := False;
  StopLoreProcesses;
  if LegacyMachineInstallKeyExists then
    Result := RemoveLegacyMachineInstall
  else
    Result := '';
end;

function NewUserPath(Param: string): string;
var
  OrigPath, Target: string;
begin
  Target := ExpandConstant('{app}');
  if (not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath)) or (Trim(OrigPath) = '') then
    Result := Target
  else if OrigPath[Length(OrigPath)] = ';' then
    Result := OrigPath + Target
  else
    Result := OrigPath + ';' + Target;
end;

function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + UpperCase(Param) + ';', ';' + UpperCase(OrigPath) + ';') = 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  OrigPath, Target, UpperPath, UpperTarget: string;
  P: Integer;
begin
  if CurUninstallStep = usUninstall then
    StopLoreProcesses;
  if CurUninstallStep = usPostUninstall then
  begin
    if RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
    begin
      Target := ExpandConstant('{app}');
      UpperPath := ';' + UpperCase(OrigPath) + ';';
      UpperTarget := ';' + UpperCase(Target) + ';';
      P := Pos(UpperTarget, UpperPath);
      if P > 0 then
      begin
        if P = 1 then
          Delete(OrigPath, 1, Length(Target) + 1)
        else
          Delete(OrigPath, P - 1, Length(Target) + 1);
        while (Length(OrigPath) > 0) and (OrigPath[1] = ';') do
          Delete(OrigPath, 1, 1);
        while (Length(OrigPath) > 0) and (OrigPath[Length(OrigPath)] = ';') do
          Delete(OrigPath, Length(OrigPath), 1);
        if Trim(OrigPath) = '' then
          RegDeleteValue(HKEY_CURRENT_USER, 'Environment', 'Path')
        else
          RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath);
      end;
    end;
  end;
end;
