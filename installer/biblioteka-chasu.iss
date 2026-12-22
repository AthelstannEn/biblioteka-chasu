; Інсталятор «Бібліотеки часу» (Inno Setup 6).
; Збірка: tools\build-installer.ps1 (спершу cargo build --release).
;
; За замовчуванням — для поточного користувача, без прав адміністратора,
; у %LOCALAPPDATA%\Programs\BibliotekaChasu. Якщо в діалозі вибрати «для всіх
; користувачів» (потрібні права адміністратора), можна ще й заборонити програмі
; мережу правилом брандмауера Windows.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#define AppName "Бібліотека часу"
#define FwRule "BibliotekaChasu - no network"

[Setup]
AppId={{DBBBB1F9-23CF-47EC-B023-5F1273756394}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
AppComments=Локальний облік часу за комп'ютером. Без мережі: дані не залишають цей пристрій.
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName}: інсталятор
DefaultDirName={autopf}\BibliotekaChasu
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1809+: потрібні API шрифтів DirectWrite зі змінними осями.
MinVersion=10.0.17763
InfoBeforeFile=privacy.txt
OutputDir=..\dist
OutputBaseFilename=BibliotekaChasu-Setup-{#AppVersion}
SetupIconFile=..\assets\icons\app.ico
UninstallDisplayIcon={app}\collector.exe
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
; Підпис коду (коли буде сертифікат): у build-installer.ps1 задати SignTool, тоді
; підписуються і exe всередині, і сам інсталятор, і деінсталятор.
#ifdef UseSignTool
SignTool=signtool
SignedUninstaller=yes
#endif

[Languages]
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"

[Tasks]
Name: "desktopicon"; Description: "Ярлик на робочому столі"
Name: "firewall"; Description: "Заборонити програмі мережу в брандмауері Windows"; Check: IsAdminInstallMode

[Files]
Source: "..\target\release\collector.exe"; DestDir: "{app}"; Flags: ignoreversion signonce
Source: "..\target\release\chas.exe"; DestDir: "{app}"; Flags: ignoreversion signonce
Source: "..\target\release\room.exe"; DestDir: "{app}"; Flags: ignoreversion signonce
Source: "..\tools\audit.ps1"; DestDir: "{app}\tools"; Flags: ignoreversion
Source: "..\SECURITY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\fonts\OFL.txt"; DestDir: "{app}\licenses"; DestName: "fonts-OFL.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\collector.exe"; Comment: "Відкрити меню «Бібліотеки часу»"
Name: "{autoprograms}\{#AppName} — кімната"; Filename: "{app}\room.exe"; Comment: "Кімната з полицями: огляд дня, тиждень, графіки, налаштування"
Name: "{autoprograms}\{#AppName} — перевірка безпеки"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoExit -ExecutionPolicy Bypass -File ""{app}\tools\audit.ps1"""; Comment: "Мережа, CPU, GPU, пам'ять, підпис"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\collector.exe"; Tasks: desktopicon; Comment: "Відкрити меню «Бібліотеки часу»"

[Registry]
; Автозапуск вмикається за замовчуванням; вимикається в налаштуваннях (settings.json → "autostart": false),
; і збирач сам прибирає це значення (autostart.rs). Деінсталятор видаляє його в будь-якому разі.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "BibliotekaChasu"; ValueData: """{app}\collector.exe"""; Flags: uninsdeletevalue

[Run]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#FwRule}"" dir=out action=block program=""{app}\collector.exe"" enable=yes"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#FwRule}"" dir=in action=block program=""{app}\collector.exe"" enable=yes"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#FwRule}"" dir=out action=block program=""{app}\chas.exe"" enable=yes"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#FwRule}"" dir=out action=block program=""{app}\room.exe"" enable=yes"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#FwRule}"" dir=in action=block program=""{app}\room.exe"" enable=yes"; Flags: runhidden; Tasks: firewall
; Після встановлення — запустити від імені звичайного користувача, навіть якщо інсталятор мав права адміністратора.
Filename: "{app}\collector.exe"; Description: "Запустити «{#AppName}»"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#FwRule}"""; Flags: runhidden; RunOnceId: "DelFwRule"; Check: IsAdminInstallMode

[Code]
function Running(Exe: String): Boolean;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\cmd.exe'), '/c tasklist /FI "IMAGENAME eq ' + Exe + '" | find /I "' + Exe + '" >nul', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := Code = 0;
end;

// Зупинити збирач коректно (він запише останній пакет), щоб файли не були зайняті.
// Кімнату закриваємо, а якщо за 2 с не закрилася — примусово: вона лише читає базу,
// тож нічого не втрачається. Інакше відкрита кімната зриває оновлення (файл зайнятий).
procedure StopCollector();
var
  Code, I: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM room.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for I := 1 to 8 do
  begin
    if not Running('room.exe') then Break;
    Sleep(250);
  end;
  if Running('room.exe') then
    Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM room.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM collector.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for I := 1 to 20 do
  begin
    Exec(ExpandConstant('{sys}\cmd.exe'), '/c tasklist /FI "IMAGENAME eq collector.exe" | find /I "collector.exe" >nul', '', SW_HIDE, ewWaitUntilTerminated, Code);
    if Code <> 0 then Exit;
    Sleep(250);
  end;
end;

// Кімнаті потрібен Microsoft Edge WebView2 Runtime (у Windows 11 він є завжди).
// Збирач, трей і віджет працюють і без нього.
function HasWebView2(): Boolean;
var
  V: String;
begin
  Result :=
    (RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not HasWebView2() and not WizardSilent() then
    MsgBox('Для кімнати потрібен Microsoft Edge WebView2 Runtime, а його на цьому комп''ютері не знайдено.' + #13#10#13#10 +
           'Збирач, меню в треї й віджет працюватимуть і без нього. Щоб відкривалася кімната, встановіть WebView2 Runtime з сайту Microsoft або через «winget install Microsoft.EdgeWebView2Runtime».',
           mbInformation, MB_OK);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopCollector();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopCollector();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    Data := ExpandConstant('{localappdata}\BibliotekaChasu');
    if DirExists(Data) and not UninstallSilent() then
      if MsgBox('Видалити й записані дані (історію часу, налаштування й правила)?' + #13#10 + Data + #13#10#13#10 +
                'Якщо залишити, після повторного встановлення історія збережеться.',
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(Data, True, True, True);
  end;
end;
