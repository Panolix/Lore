#ifndef AppVersion
  #define AppVersion "1.8.2"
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
AppPublisher=Panolix (Private Build)
DefaultDirName={localappdata}\Programs\Lore
DefaultGroupName=Lore
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile={#StageDir}\PRIVATE-BUILD.txt
OutputDir={#OutputDir}
OutputBaseFilename=Lore-{#AppVersion}-windows-x64-setup
SetupIconFile=..\crates\lore-app\assets\lore.ico
UninstallDisplayIcon={app}\lore-app.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "Add Lore CLI (lore.exe) to your user PATH"; GroupDescription: "Command Line:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Lore"; Filename: "{app}\lore-app.exe"
Name: "{group}\Quick Start Guide"; Filename: "{app}\RUN.txt"
Name: "{group}\{cm:UninstallProgram,Lore}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Lore"; Filename: "{app}\lore-app.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:NewUserPath}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\lore-app.exe"; Description: "{cm:LaunchProgram,Lore}"; Flags: nowait postinstall skipifsilent

[Code]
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
