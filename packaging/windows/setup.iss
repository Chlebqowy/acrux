[Setup]
AppId=Chlebqowy.AcruxAI.Meissa
AppName=Acrux AI and Meissa
AppVersion={#AppVersion}
AppPublisher=Chlebqowy
AppPublisherURL=https://github.com/Chlebqowy/acrux
DefaultDirName={localappdata}\Programs\Acrux AI and Meissa
PrivilegesRequired=lowest
ChangesEnvironment=yes
ArchitecturesAllowed={#AllowedArchitecture}
ArchitecturesInstallIn64BitMode={#AllowedArchitecture}
MinVersion=10.0
DisableProgramGroupPage=yes
SetupIconFile=..\..\assets\icon\acrux-ai.ico
UninstallDisplayIcon={app}\acrux-ai.exe
OutputBaseFilename=acrux-ai-meissa-{#AppVersion}-windows-{#ArtifactArchitecture}-setup
Compression=lzma2
SolidCompression=yes

[Files]
Source: "{#BinaryDir}\acrux-ai.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\meissa.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "meissa.ico"; DestDir: "{app}"
Source: "..\..\meissa\LICENSE"; DestDir: "{app}"; DestName: "Meissa-LICENSE.txt"

[Icons]
Name: "{userprograms}\Acrux AI"; Filename: "{app}\acrux-ai.exe"; WorkingDir: "{%USERPROFILE}"
Name: "{userprograms}\Meissa"; Filename: "{app}\meissa.exe"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\meissa.ico"

[Code]
#include "user-path.iss"
