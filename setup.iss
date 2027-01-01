[Setup]
AppName=mchose
AppVersion=1.4.0
DefaultDirName={autopf}\mchose
OutputDir=.
OutputBaseFilename=mchose-windows-x64-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
UninstallDisplayIcon={app}\mchose.exe

[Files]
Source: "dist\mchose.exe"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\mchose"; Filename: "{app}\mchose.exe"
Name: "{autodesktop}\mchose"; Filename: "{app}\mchose.exe"
