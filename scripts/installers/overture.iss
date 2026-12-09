#ifndef Version
#define Version "0.0.0"
#endif
#ifndef Target
#define Target "x86_64-pc-windows-msvc"
#endif
#ifndef Source
#define Source "dist"
#endif
#ifndef OutDir
#define OutDir "installers"
#endif

[Setup]
AppId={{6E7F2B0A-7C1E-4C6B-9B7C-0F5B1B2E9A11}
AppName=Overture
AppVersion={#Version}
AppPublisher=Overture
DefaultDirName={autopf}\Overture
DefaultGroupName=Overture
DisableProgramGroupPage=yes
OutputDir={#OutDir}
OutputBaseFilename=overture-{#Target}-setup
Compression=lzma2/max
SolidCompression=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ChangesEnvironment=yes
WizardStyle=modern
#if Target == "aarch64-pc-windows-msvc"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Tasks]
Name: addtopath; Description: "Add Overture to PATH"; GroupDescription: "Environment:"

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsPath(ExpandConstant('{app}'))

[Code]
function NeedsPath(Param: string): Boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Param) + ';', ';' + Uppercase(OrigPath) + ';') = 0;
end;
