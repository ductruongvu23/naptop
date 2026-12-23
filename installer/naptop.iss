; Builds target\installer\Naptop-Setup-<version>.exe from the release build and target\THIRD-PARTY.txt.
#define Exe "..\target\release\naptop.exe"
#define Version GetStringFileInfo(Exe, "ProductVersion")
#if Version == ""
  #error Run "cargo build --release" first
#endif

[Setup]
AppId=Naptop
AppName=Naptop
AppVersion={#Version}
AppVerName=Naptop
VersionInfoVersion={#Version}
; Installs for the current user only, so Windows never asks for an administrator.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Naptop
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.19045
; The code below closes Naptop itself.
CloseApplications=no
SetupIconFile=..\assets\naptop.ico
UninstallDisplayIcon={app}\naptop.exe
WizardStyle=modern dynamic
OutputDir=..\target\installer
OutputBaseFilename=Naptop-Setup-{#Version}

[Languages]
Name: en; MessagesFile: "compiler:Default.isl"
Name: vi; MessagesFile: "Vietnamese.isl"

[CustomMessages]
en.Autostart=Start with Windows
vi.Autostart=Khởi động cùng Windows
en.StillRunning=Naptop is still running. Close it from its icon next to the clock, then try again.
vi.StillRunning=Naptop vẫn đang chạy. Hãy thoát nó từ biểu tượng cạnh đồng hồ rồi thử lại.
en.Wallpapers=Do you also want to delete the wallpapers that you made or unpacked with Naptop? They are in%n%1%n%nThey cannot be restored.
vi.Wallpapers=Bạn có muốn xóa luôn các hình nền đã tạo hoặc giải nén bằng Naptop không? Chúng nằm ở%n%1%n%nXóa rồi thì không lấy lại được.

[Tasks]
; An upgrade leaves the choice made in the app alone.
Name: autostart; Description: "{cm:Autostart}"; Check: IsFirstInstall

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\target\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Naptop"; Filename: "{app}\naptop.exe"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Naptop"; ValueData: """{app}\naptop.exe"" --background"; Tasks: autostart

[Run]
; Brings the wallpaper back after an upgrade, also when the box below is not ticked.
Filename: "{app}\naptop.exe"; Parameters: "--background"; Flags: nowait; Check: WasRunning
Filename: "{app}\naptop.exe"; Description: "{cm:LaunchProgram,Naptop}"; Flags: nowait postinstall skipifsilent
; The new version was asked for in the window, so that comes back too.
Filename: "{app}\naptop.exe"; Flags: nowait; Check: IsUpdate

[Code]
const
  WM_CLOSE = $0010;
  Mutexes = 'Local\Naptop.Settings,Local\Naptop.Background';

var
  FirstInstall, Running: Boolean;

function IsFirstInstall: Boolean;
begin
  Result := FirstInstall;
end;

function WasRunning: Boolean;
begin
  Result := Running;
end;

function IsUpdate: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/UPDATE') = 0 then
      Result := True;
end;

procedure AskToClose(const ClassName: String);
var
  Window: HWND;
begin
  Window := FindWindowByClassName(ClassName);
  if Window <> 0 then
    PostMessage(Window, WM_CLOSE, 0, 0);
end;

function CloseNaptop: Boolean;
var
  Tries: Integer;
begin
  AskToClose('NaptopSettings');
  AskToClose('NaptopBackground');
  for Tries := 1 to 50 do begin
    if not CheckForMutexes(Mutexes) then
      break;
    Sleep(100);
  end;
  Result := not CheckForMutexes(Mutexes);
end;

function InitializeSetup: Boolean;
begin
  FirstInstall := not RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Naptop_is1');
  Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Running := FindWindowByClassName('NaptopBackground') <> 0;
  if not CloseNaptop then
    Result := CustomMessage('StillRunning');
end;

procedure RemoveData(const Data: String);
var
  Tries: Integer;
begin
  // The browser that shows web wallpapers lets go of its files a moment after Naptop ends.
  for Tries := 1 to 50 do begin
    if not DirExists(Data + '\Web') or DelTree(Data + '\Web', True, True, True) then
      break;
    Sleep(100);
  end;
  DelTree(Data + '\Update', True, True, True);
  if DirExists(Data + '\Wallpapers') and not UninstallSilent then
    if MsgBox(FmtMessage(CustomMessage('Wallpapers'), [Data + '\Wallpapers']), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(Data + '\Wallpapers', True, True, True);
  // Does nothing while something is left in it.
  RemoveDir(Data);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
  if CurUninstallStep = usUninstall then begin
    CloseNaptop;
    // Windows forgets the box that effect wallpapers were drawn in.
    Exec(ExpandConstant('{app}\naptop.exe'), '--forget', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
  if CurUninstallStep = usPostUninstall then begin
    RemoveData(ExpandConstant('{localappdata}\Naptop'));
    // The app writes these itself, so the installer has no record of them.
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Naptop');
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'Naptop');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Naptop');
  end;
end;
