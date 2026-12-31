#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{8F3A67F2-680E-4373-BE47-4E3932A4680A}
AppName=myhomo
AppVersion={#MyAppVersion}
AppVerName=myhomo {#MyAppVersion}
AppPublisher=myhomo
DefaultDirName={autopf}\myhomo
DefaultGroupName=myhomo
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
SourceDir=..
OutputDir=..\dist
OutputBaseFilename=myhomo-setup-{#MyAppVersion}-windows-x64
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no
UninstallDisplayIcon={app}\myhomo.exe
UninstallDisplayName=myhomo
SetupIconFile=resources\icons\myhomo.ico
SetupLogging=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "dist\package\myhomo.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "dist\package\myhomo-helper-*.exe"; DestDir: "{app}"; Flags: onlyifdoesntexist
Source: "dist\package\bin\concord-*.exe"; DestDir: "{app}\bin"; Flags: onlyifdoesntexist

[Icons]
Name: "{autoprograms}\myhomo"; Filename: "{app}\myhomo.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\myhomo"; Filename: "{app}\myhomo.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\myhomo.exe"; Parameters: "--sync-helper-service"; Flags: runhidden waituntilterminated; StatusMsg: "正在同步 Helper 服务..."
Filename: "{app}\myhomo.exe"; Description: "{cm:LaunchProgram,myhomo}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\myhomo.exe"; Parameters: "--uninstall-helper"; Flags: runhidden waituntilterminated; RunOnceId: "MyHomoUninstallHelper"

[UninstallDelete]
Type: files; Name: "{app}\myhomo-helper*.exe"
Type: filesandordirs; Name: "{app}\bin"
