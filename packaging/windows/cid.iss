; El instalador de Cid para Windows (Inno Setup 6.3 o posterior). Lo hace el CI:
;
;   ISCC.exe /DVersion=0.9.12 packaging\windows\cid.iss
;
; Se instala para el usuario, sin ser administrador. Los programas que usa Cid y
; los agentes de IA se eligen en una página y los instala `dependencias.ps1`,
; cada uno por su vía oficial: así entran en su última versión.
;
; Sin preguntar nada: cid-…-setup.exe /VERYSILENT /TASKS="git,claude"

#ifndef Version
  #error Falta la versión: ISCC /DVersion=X.Y.Z
#endif

[Setup]
AppId={{7E0C3B52-5B0B-4C0E-9B57-C1D7E0D1A001}
AppName=Cid Text Editor
AppVersion={#Version}
AppPublisher=Julio Albisua
AppPublisherURL=https://github.com/julssvanderhaack/cid
DefaultDirName={autopf}\Cid
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\..\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=cid-{#Version}-windows-x86_64-setup
UninstallDisplayIcon={app}\cid.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
; Desde la 6.7, Inno se prohíbe pasar por enlaces de carpeta que no haya creado
; un administrador, y lo que lanza lo hereda. El instalador de Codex se hace los
; suyos y se quedaba a medias («no se encuentra …\current\bin»). Aquí no protege
; de nada: se instala con los permisos del usuario.
#if Ver >= EncodeVer(6, 7, 0)
RedirectionGuard=no
#endif

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.Programas=Programas que usa Cid (se descargan ahora):
en.Programas=Programs Cid uses (downloaded now):
es.Git=Git: historial, ramas y puntos de control
en.Git=Git: history, branches and checkpoints
es.Tesseract=Tesseract: leer el texto de PDF escaneados (pide permiso de administrador)
en.Tesseract=Tesseract: read the text in scanned PDFs (asks for administrator rights)
es.OpenSC=OpenSC: firmar con el DNIe y otras tarjetas (pide permiso de administrador)
en.OpenSC=OpenSC: sign with smart cards (asks for administrator rights)
es.Agentes=Agentes de IA (elige los que uses; cada uno necesita su cuenta):
en.Agentes=AI agents (pick the ones you use; each needs its own account):
es.Antigravity=Antigravity CLI: Gemini con una cuenta personal de Google
en.Antigravity=Antigravity CLI: Gemini with a personal Google account
es.Gemini=Gemini CLI: Gemini de empresa o con clave de API (instala también Node.js)
en.Gemini=Gemini CLI: Gemini for business or with an API key (also installs Node.js)
es.Instalando=Instalando lo que has elegido…
en.Instalando=Installing what you picked…

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "git"; Description: "{cm:Git}"; GroupDescription: "{cm:Programas}"; Check: Falta('git.exe')
Name: "tesseract"; Description: "{cm:Tesseract}"; GroupDescription: "{cm:Programas}"; Check: Falta('tesseract.exe')
Name: "opensc"; Description: "{cm:OpenSC}"; GroupDescription: "{cm:Programas}"; Flags: unchecked
Name: "claude"; Description: "Claude Code (Anthropic)"; GroupDescription: "{cm:Agentes}"; Flags: unchecked
Name: "codex"; Description: "Codex (OpenAI)"; GroupDescription: "{cm:Agentes}"; Flags: unchecked
Name: "copilot"; Description: "GitHub Copilot"; GroupDescription: "{cm:Agentes}"; Flags: unchecked
Name: "antigravity"; Description: "{cm:Antigravity}"; GroupDescription: "{cm:Agentes}"; Flags: unchecked
Name: "gemini"; Description: "{cm:Gemini}"; GroupDescription: "{cm:Agentes}"; Flags: unchecked
Name: "opencode"; Description: "OpenCode (Node.js)"; GroupDescription: "{cm:Agentes}"; Flags: unchecked

[Files]
Source: "..\..\target\release\cid.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "dependencias.ps1"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Cid Text Editor"; Filename: "{app}\cid.exe"
Name: "{autodesktop}\Cid Text Editor"; Filename: "{app}\cid.exe"; Tasks: desktopicon

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\dependencias.ps1"" -Que ""{code:Elegidos}"" -Idioma {language}{code:Callado}"; StatusMsg: "{cm:Instalando}"; Check: HayElegidos
; Por el Explorador: así ve el PATH con lo que se acaba de instalar.
Filename: "{win}\explorer.exe"; Parameters: """{app}\cid.exe"""; Description: "{cm:LaunchProgram,Cid Text Editor}"; Flags: nowait postinstall skipifsilent

[Code]
function Falta(Programa: String): Boolean;
begin
  Result := FileSearch(Programa, GetEnv('PATH')) = '';
end;

function Elegidos(Param: String): String;
var
  Todos: TArrayOfString;
  I: Integer;
begin
  Todos := ['git', 'tesseract', 'opensc', 'claude', 'codex', 'copilot', 'antigravity', 'gemini', 'opencode'];
  Result := '';
  for I := 0 to GetArrayLength(Todos) - 1 do
    if WizardIsTaskSelected(Todos[I]) then begin
      if Result <> '' then Result := Result + ',';
      Result := Result + Todos[I];
    end;
end;

function HayElegidos: Boolean;
begin
  Result := Elegidos('') <> '';
end;

function Callado(Param: String): String;
begin
  if WizardSilent then Result := ' -Callado' else Result := '';
end;
