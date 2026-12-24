; Instalador de Harusaka (Inno Setup 6). No se compila a mano: lo hace
; `installer/build.ps1`, que antes compila Harusaka y le pasa la versión.
;
; Para el usuario, sin administrador: Harusaka y Studio van a
; %LOCALAPPDATA%\Programs\Harusaka. Accesos en el menú Inicio, `.hwidget`
; asociado a Harusaka (abrirlo lo instala), iniciar con Windows (opcional) y
; desinstalación desde Configuración > Aplicaciones. Los widgets del usuario
; (%APPDATA%\Harusaka) se conservan salvo que pida borrarlos al desinstalar.

#ifndef AppVersion
  #error "Falta la versión: compila con installer/build.ps1"
#endif
#ifndef SourceDir
  #define SourceDir "..\target\release"
#endif

[Setup]
; El mismo AppId en todas las versiones: así una nueva actualiza la anterior.
AppId={{86B49512-9B44-4737-AC52-76D3F5F2D08B}
AppName=Harusaka
AppVersion={#AppVersion}
AppVerName=Harusaka {#AppVersion}
AppPublisher=Harusaka
AppPublisherURL=https://github.com/darieeldl/harusaka
AppSupportURL=https://github.com/darieeldl/harusaka/issues
VersionInfoVersion={#AppVersion}
; Solo para el usuario: no pide administrador. {autopf} es entonces
; %LOCALAPPDATA%\Programs.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Harusaka
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
; Siempre se pregunta, con el inglés elegido (el primero de [Languages]). Al
; actualizar sale el que se use: el residente lo apunta donde lo recuerda Inno
; Setup (ver src/lang.rs).
ShowLanguageDialog=yes
LanguageDetectionMethod=none
; Solo Windows 11 (ver CLAUDE.md), 64 bits.
MinVersion=10.0.22000
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern dynamic
SetupIconFile=..\assets\harusaka.ico
; El icono, arriba a la derecha (ver `tray::tests::write_icon`).
WizardSmallImageFile=wizard-small-55.bmp,wizard-small-110.bmp
WizardSmallImageFileDynamicDark=wizard-small-55.bmp,wizard-small-110.bmp
WizardImageAlphaFormat=defined
UninstallDisplayIcon={app}\harusaka.exe
UninstallDisplayName=Harusaka
OutputDir=..\dist
OutputBaseFilename=Harusaka-{#AppVersion}-instalador
Compression=lzma2/ultra64
SolidCompression=yes
; Harusaka y Studio se cierran antes de copiar (ver [Code]); el gestor de
; reinicio de Windows queda de respaldo.
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes

[Languages]
; Los nombres son los códigos que lee Harusaka (ver [Registry]).
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
es.Autostart=Iniciar Harusaka con Windows
en.Autostart=Start Harusaka with Windows
es.Open=Abrir Harusaka
en.Open=Open Harusaka
es.WidgetFile=Widget de Harusaka
es.DesktopFile=Escritorio de Harusaka
en.WidgetFile=Harusaka widget
en.DesktopFile=Harusaka desktop
es.KeepWidgets=¿Borrar también tus widgets y sus ajustes?%n%nSi vuelves a instalar Harusaka más adelante, con «No» los encontrarás como los dejaste.
en.KeepWidgets=Also delete your widgets and their settings?%n%nIf you install Harusaka again later, choose «No» to find them as you left them.

[Tasks]
Name: "autostart"; Description: "{cm:Autostart}"

[Files]
Source: "{#SourceDir}\harusaka.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\harusaka-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Harusaka"; Filename: "{app}\harusaka.exe"
Name: "{autoprograms}\Harusaka Studio"; Filename: "{app}\harusaka-studio.exe"

[Registry]
; El idioma elegido, que es también el de Harusaka y Studio (ver src/lang.rs).
Root: HKCU; Subkey: "Software\Harusaka"; ValueType: string; ValueName: "Language"; ValueData: "{language}"; Flags: uninsdeletekey
; Abrir un .hwidget con Harusaka lo instala (con su confirmación).
Root: HKCU; Subkey: "Software\Classes\.hwidget"; ValueType: string; ValueName: ""; ValueData: "Harusaka.Widget"
; También en «Abrir con». Al desinstalar, la asociación solo se quita si sigue
; siendo la de Harusaka (ver CurUninstallStepChanged).
Root: HKCU; Subkey: "Software\Classes\.hwidget\OpenWithProgids"; ValueType: string; ValueName: "Harusaka.Widget"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\Harusaka.Widget"; ValueType: string; ValueName: ""; ValueData: "{cm:WidgetFile}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Harusaka.Widget\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\harusaka.exe,0"
Root: HKCU; Subkey: "Software\Classes\Harusaka.Widget\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\harusaka.exe"" ""%1"""
; Un escritorio compartido (.hdesk) se abre en Studio, que lo enseña antes.
Root: HKCU; Subkey: "Software\Classes\.hdesk"; ValueType: string; ValueName: ""; ValueData: "Harusaka.Desktop"
Root: HKCU; Subkey: "Software\Classes\.hdesk\OpenWithProgids"; ValueType: string; ValueName: "Harusaka.Desktop"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\Harusaka.Desktop"; ValueType: string; ValueName: ""; ValueData: "{cm:DesktopFile}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Harusaka.Desktop\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\harusaka.exe,0"
Root: HKCU; Subkey: "Software\Classes\Harusaka.Desktop\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\harusaka.exe"" ""%1"""
; Iniciar con Windows: la misma entrada que escribe Studio > Ajustes (ver
; src/autostart.rs), para que Studio la vea encendida.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Harusaka"; ValueData: """{app}\harusaka.exe"""; Tasks: autostart

[Run]
Filename: "{app}\harusaka.exe"; Description: "{cm:Open}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Solo cachés que Harusaka rehace: iconos de apps, datos de red, el perfil de
; WebView2 de Studio y la última captura del fondo.
Type: filesandordirs; Name: "{localappdata}\Harusaka"

[Code]
const
  WM_CLOSE = $0010;

{ Cierra Harusaka y Studio, si están abiertos, como «Salir» (sus ventanas
  aceptan WM_CLOSE), y espera hasta 5 s a que terminen. }
procedure CloseHarusaka();
var
  Host, Studio: HWND;
  Waited: Integer;
begin
  Host := FindWindowByClassName('HarusakaHost');
  Studio := FindWindowByClassName('HarusakaStudio');
  if Host <> 0 then
    PostMessage(Host, WM_CLOSE, 0, 0);
  if Studio <> 0 then
    PostMessage(Studio, WM_CLOSE, 0, 0);
  Waited := 0;
  while ((FindWindowByClassName('HarusakaHost') <> 0) or
         (FindWindowByClassName('HarusakaStudio') <> 0)) and (Waited < 5000) do
  begin
    Sleep(100);
    Waited := Waited + 100;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseHarusaka();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  CloseHarusaka();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Assoc: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    { La asociación de .hwidget, solo si sigue siendo la de Harusaka: otra
      que eligió el usuario después se respeta. }
    if RegQueryStringValue(HKCU, 'Software\Classes\.hwidget', '', Assoc) and
       (Assoc = 'Harusaka.Widget') then
      RegDeleteValue(HKCU, 'Software\Classes\.hwidget', '');
    if RegQueryStringValue(HKCU, 'Software\Classes\.hdesk', '', Assoc) and
       (Assoc = 'Harusaka.Desktop') then
      RegDeleteValue(HKCU, 'Software\Classes\.hdesk', '');
    { La entrada de inicio, también si se activó después desde Studio. }
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Harusaka');
    if not UninstallSilent and
       (MsgBox(CustomMessage('KeepWidgets'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
      DelTree(ExpandConstant('{userappdata}\Harusaka'), True, True, True);
  end;
end;
