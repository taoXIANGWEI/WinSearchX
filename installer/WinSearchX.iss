#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#ifndef AppTag
  #define AppTag "v0.2.0"
#endif
#ifndef PublishDir
  #define PublishDir "..\dist\portable"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{9F2E4A16-7C3B-4E12-A84E-12F6D9B4A102}
AppName=WinSearchX
AppVersion={#AppVersion}
AppVerName=WinSearchX {#AppTag}
AppPublisher=taoXIANGWEI
AppPublisherURL=https://github.com/taoXIANGWEI/WinSearchX
AppSupportURL=https://github.com/taoXIANGWEI/WinSearchX/issues
AppUpdatesURL=https://github.com/taoXIANGWEI/WinSearchX/releases
DefaultDirName={autopf}\WinSearchX
DefaultGroupName=WinSearchX
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
AppMutex=WinSearchX_SingleInstance_Mutex
CloseApplications=force
SetupIconFile=..\src\WinSearchX\Assets\app.ico
UninstallDisplayIcon={app}\WinSearchX.exe
LicenseFile=..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename=WinSearchX-{#AppTag}-win-x64-Setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes

[Languages]
Name: "default"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式 (Create desktop shortcut)"; GroupDescription: "附加任务 (Additional tasks):"
Name: "autostart"; Description: "随 Windows 登录自动启动 WinSearchX (Launch at Windows startup)"; GroupDescription: "附加任务 (Additional tasks):"

[Files]
Source: "{#PublishDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\WinSearchX"; Filename: "{app}\WinSearchX.exe"; IconFilename: "{app}\WinSearchX.exe"
Name: "{autodesktop}\WinSearchX"; Filename: "{app}\WinSearchX.exe"; IconFilename: "{app}\WinSearchX.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinSearchX"; ValueData: """{app}\WinSearchX.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\WinSearchX.exe"; Description: "立即启动 WinSearchX (Launch WinSearchX now)"; Flags: nowait postinstall skipifsilent
