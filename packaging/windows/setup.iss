[Setup]
AppId=Chlebqowy.AcruxAI.Meissa
AppName=Acrux AI
AppVersion={#AppVersion}
AppPublisher=Chlebqowy
AppPublisherURL=https://github.com/Chlebqowy/acrux
DefaultDirName={localappdata}\Programs\Acrux AI
PrivilegesRequired=lowest
ChangesEnvironment=yes
ArchitecturesAllowed={#AllowedArchitecture}
ArchitecturesInstallIn64BitMode={#AllowedArchitecture}
MinVersion=10.0
DisableProgramGroupPage=yes
SetupIconFile=..\..\assets\icon\acrux-ai.ico
UninstallDisplayIcon={app}\acrux-ai.exe
OutputBaseFilename=acrux-ai-{#AppVersion}-windows-{#ArtifactArchitecture}-setup
Compression=lzma2
SolidCompression=yes
; The running program is renamed out of the way (below) instead of being closed.
CloseApplications=no

[Files]
Source: "{#BinaryDir}\acrux-ai.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"
Source: "..\..\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"

[Run]
; A running Acrux restarts into the new copy once it is idle (silent installs too).
Filename: "{app}\acrux-ai.exe"; Parameters: "--restart"; Flags: runhidden

[UninstallDelete]
Type: files; Name: "{app}\*.old"

[Icons]
Name: "{userprograms}\Acrux AI"; Filename: "{app}\acrux-ai.exe"; WorkingDir: "{%USERPROFILE}"

[Code]
#include "user-path.iss"
