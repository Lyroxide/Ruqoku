; Per-user installer for Windows: installs into
; %LOCALAPPDATA%\Programs\Ruqoku without administrator rights, adds a Start
; menu entry and offers Ruqoku in Open with for project files.
;
;   iscc /DVersion=0.1.0 /DSource=<staged folder> /DOutputDir=<folder> ruqoku.iss
;
; scripts/package-windows.sh stages the folder and runs this.

#ifndef Version
  #error Pass /DVersion=x.y.z
#endif
#ifndef Source
  #error Pass /DSource=<staged folder>
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
; Never change AppId: it is how an update finds the installed copy.
AppId={{E76CEBC5-97B9-4419-9E38-7334086BF0FD}
AppName=Ruqoku
AppVersion={#Version}
AppVerName=Ruqoku {#Version}
AppPublisher=Ruqoku
AppPublisherURL=https://github.com/Lyroxide/Ruqoku
AppSupportURL=https://github.com/Lyroxide/Ruqoku/issues
AppUpdatesURL=https://github.com/Lyroxide/Ruqoku/releases
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Ruqoku
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
ChangesAssociations=yes
SetupIconFile=..\icons\ruqoku.ico
UninstallDisplayIcon={app}\ruqoku.ico
UninstallDisplayName=Ruqoku
OutputDir={#OutputDir}
OutputBaseFilename=ruqoku-{#Version}-windows-x86_64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\icons\ruqoku.ico"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Fonts and other assets of an older version that this one no longer ships.
Type: filesandordirs; Name: "{app}\assets"

[Icons]
Name: "{autoprograms}\Ruqoku"; Filename: "{app}\ruqoku.exe"
Name: "{autodesktop}\Ruqoku"; Filename: "{app}\ruqoku.exe"; Tasks: desktopicon

[Registry]
; HKA is the current user's HKCU\Software\Classes for a per-user install.
Root: HKA; Subkey: "Software\Classes\.ruqoku\OpenWithProgids"; ValueType: string; ValueName: "Ruqoku.Project"; ValueData: ""; Flags: uninsdeletevalue
; Offer the editor for project.toml without changing the default TOML editor.
Root: HKA; Subkey: "Software\Classes\.toml\OpenWithProgids"; ValueType: string; ValueName: "Ruqoku.Project"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Ruqoku.Project"; ValueType: string; ValueName: ""; ValueData: "Ruqoku project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Ruqoku.Project\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\ruqoku.ico"
Root: HKA; Subkey: "Software\Classes\Ruqoku.Project\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\ruqoku.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\ruqoku.exe\SupportedTypes"; ValueType: string; ValueName: ".ruqoku"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\ruqoku.exe\SupportedTypes"; ValueType: string; ValueName: ".toml"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\ruqoku.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\ruqoku.exe"" ""%1"""; Flags: uninsdeletekey

[Run]
Filename: "{app}\ruqoku.exe"; Description: "{cm:LaunchProgram,Ruqoku}"; Flags: nowait postinstall skipifsilent
