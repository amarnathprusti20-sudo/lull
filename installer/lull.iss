; Lull's installer (Inno Setup 6). Installs for the current user only, with
; no admin prompt, into %LOCALAPPDATA%\Programs\Lull, so Lull can update
; itself there. Registers Lull with Windows as a browser it may offer as the
; default; choosing it stays with the person (Settings › Default apps).
;   iscc /DVersion=0.2.0 /DSource=..\target\release installer\lull.iss

#ifndef Version
  #define Version "0.1.0"
#endif
#ifndef Source
  #define Source "..\target\release"
#endif

[Setup]
AppId={{6E2B7A4C-4C1E-4B8E-9A55-1A7C3D0F4E21}
AppName=Lull
AppVersion={#Version}
AppVerName=Lull {#Version}
AppPublisher=Lull
VersionInfoCompany=Lull
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\Lull
DisableDirPage=yes
DisableProgramGroupPage=yes
DefaultGroupName=Lull
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=lull-setup-x64
SetupIconFile=..\assets\lull.ico
UninstallDisplayIcon={app}\lull.exe
LicenseFile=..\LICENSE
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: desktopicon; Description: "Put Lull on the desktop"; Flags: unchecked

[Files]
Source: "{#Source}\lull.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-Search"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Lull"; Filename: "{app}\lull.exe"
Name: "{autodesktop}\Lull"; Filename: "{app}\lull.exe"; Tasks: desktopicon

[Registry]
; The kind of document Lull opens.
Root: HKCU; Subkey: "Software\Classes\LullHTML"; ValueType: string; ValueData: "Lull Document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LullHTML\DefaultIcon"; ValueType: string; ValueData: """{app}\lull.exe"",0"
Root: HKCU; Subkey: "Software\Classes\LullHTML\shell\open\command"; ValueType: string; ValueData: """{app}\lull.exe"" ""%1"""
; Lull as a browser Windows knows of.
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull"; ValueType: string; ValueData: "Lull"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\DefaultIcon"; ValueType: string; ValueData: """{app}\lull.exe"",0"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\shell\open\command"; ValueType: string; ValueData: """{app}\lull.exe"""
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Lull"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A small, quiet browser"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\lull.exe"",0"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "LullHTML"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "LullHTML"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "LullHTML"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "LullHTML"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "LullHTML"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Lull\Capabilities\StartMenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "Lull"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Lull"; ValueData: "Software\Clients\StartMenuInternet\Lull\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\lull.exe"; Description: "Open Lull"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\lull.exe.old"
Type: files; Name: "{app}\lull.exe.new"
