; Build with: iscc installer\voltray.iss (after cargo build --release)

#define Exe "..\target\release\voltray.exe"
#define Version GetVersionNumbersString(Exe)

[Setup]
; Identifies the program across versions. Never change it.
AppId={{6B0C1B52-7C0B-4B7F-9E63-5B8C0B7D2A41}
AppName=Voltray
AppVersion={#Copy(Version, 1, RPos(".", Version) - 1)}
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Voltray
; Installs for the current user, without administrator rights.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
ShowLanguageDialog=auto
WizardStyle=modern dynamic
SetupIconFile=..\assets\voltray.ico
WizardSmallImageFile=..\assets\installer.png
UninstallDisplayIcon={app}\voltray.exe
OutputDir=..\target\installer
OutputBaseFilename=VoltraySetup
Compression=lzma2/max
SolidCompression=yes
; The code below closes Voltray.
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
en.StartWithWindows=Start with Windows
es.StartWithWindows=Iniciar con Windows
en.SensorNeedsPermission=Windows will ask for permission to remove the CPU temperature service.
es.SensorNeedsPermission=Windows pedirá permiso para quitar el servicio de temperatura del CPU.
en.SensorRemains=The CPU temperature service could not be removed. Uninstall Voltray anyway?
es.SensorRemains=No se pudo quitar el servicio de temperatura del CPU. ¿Desinstalar Voltray de todos modos?

[Tasks]
Name: "autostart"; Description: "{cm:StartWithWindows}"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\pawnio\COPYING"; DestDir: "{app}"; DestName: "PawnIO modules license.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Voltray"; Filename: "{app}\voltray.exe"

[Registry]
; The same value that the app's own setting writes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Voltray"; ValueData: """{app}\voltray.exe"""; Tasks: autostart

[Run]
Filename: "{app}\voltray.exe"; Description: "{cm:LaunchProgram,Voltray}"; Flags: nowait postinstall

[Code]
const
  WM_CLOSE = $0010;

procedure CloseVoltray;
var
  Window: HWND;
  Tries: Integer;
begin
  Window := FindWindowByClassName('VoltrayPanel');
  if Window = 0 then
    exit;
  PostMessage(Window, WM_CLOSE, 0, 0);
  for Tries := 1 to 50 do begin
    Sleep(100);
    if FindWindowByClassName('VoltrayPanel') = 0 then
      break;
  end;
  // The process ends a moment after its window.
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseVoltray;
  Result := '';
end;

function SensorInstalled: Boolean;
begin
  Result := RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\VoltraySensor');
end;

function InitializeUninstall: Boolean;
var
  Code: Integer;
begin
  Result := True;
  CloseVoltray;
  if not SensorInstalled then
    exit;
  SuppressibleMsgBox(CustomMessage('SensorNeedsPermission'), mbInformation, MB_OK, IDOK);
  if not ShellExec('runas', ExpandConstant('{app}\voltray.exe'), '--sensor-remove', '', SW_HIDE, ewWaitUntilTerminated, Code)
     or (Code <> 0) then
    Result := SuppressibleMsgBox(CustomMessage('SensorRemains'), mbConfirmation, MB_YESNO, IDYES) = IDYES;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  // The app may have turned this on after installing.
  if Step = usPostUninstall then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Voltray');
end;
