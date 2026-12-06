#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef FileVersion
  #error FileVersion is required
#endif
#ifndef PackageDir
  #error PackageDir is required
#endif
#ifndef OutputDir
  #error OutputDir is required
#endif

[Setup]
AppId={{3945E8D2-1AC0-48D3-B672-BAF1DBA36B25}
AppName=Piton
AppVersion={#AppVersion}
AppVerName=Piton {#AppVersion}
AppPublisher=Piton contributors
AppPublisherURL=https://github.com/dcdyouget/Piton
AppSupportURL=https://github.com/dcdyouget/Piton/issues
VersionInfoVersion={#FileVersion}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Piton
DisableProgramGroupPage=yes
DisableDirPage=auto
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=piton-{#AppVersion}-windows-x64-setup
SetupIconFile=piton.ico
UninstallDisplayIcon={app}\piton.exe
UninstallDisplayName=Piton
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
CloseApplicationsFilter=piton.exe,piton-engine.exe
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#PackageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Piton"; Filename: "{app}\piton.exe"; AppUserModelID: "com.dcdyouget.piton"
Name: "{autodesktop}\Piton"; Filename: "{app}\piton.exe"; AppUserModelID: "com.dcdyouget.piton"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\piton"; ValueType: string; ValueName: ""; ValueData: "URL:Piton"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\piton"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\piton\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\piton.exe"",0"
Root: HKCU; Subkey: "Software\Classes\piton\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\piton.exe"" ""%1"""

[Run]
Filename: "{app}\piton.exe"; Description: "{cm:LaunchProgram,Piton}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\piton.exe.old"
Type: files; Name: "{app}\.piton-update-incoming.exe"
Type: files; Name: "{app}\.piton-completing.lock"
Type: files; Name: "{app}\piton-version"
Type: filesandordirs; Name: "{app}\beta"
Type: filesandordirs; Name: "{app}\.piton-stage-*"
Type: files; Name: "{app}\.piton-retired-*"
