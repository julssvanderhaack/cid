# Instala los programas que usa Cid y los agentes de IA que se elijan, cada uno
# por su vía oficial, o los actualiza si ya están. Lo lanzan el instalador y Cid
# (Ajustes → Modelos de IA, ver src/agent/clis.rs), y se puede usar a mano:
#
#   powershell -ExecutionPolicy Bypass -File dependencias.ps1 -Que git,claude
#
# Con -Simular solo dice por dónde iría cada agente, sin tocar nada.
# Si uno falla, sigue con los demás y al final dice cuáles.
param(
    [Parameter(Mandatory)] [string] $Que,
    [string] $Idioma = 'es',
    [switch] $Callado,
    [switch] $Simular
)
$ErrorActionPreference = 'Stop'
$es = $Idioma -ne 'en'
function Texto($a, $b) { if ($es) { $a } else { $b } }

# Lo que se acaba de instalar no está en el PATH de este proceso.
# Sin repetir carpetas: `cmd` no entiende uno de más de 8191 letras.
function Refrescar {
    $env:Path = (@([Environment]::GetEnvironmentVariable('Path', 'Machine'), [Environment]::GetEnvironmentVariable('Path', 'User'), $env:Path) -split ';' | Where-Object { $_ } | Select-Object -Unique) -join ';'
}
function Hay($programa) { [bool](Get-Command $programa -CommandType Application -ErrorAction SilentlyContinue) }

# Los que no se apuntan solos en el PATH del usuario: hace falta para iniciar
# sesión desde la terminal.
function Apuntar($carpeta) {
    if ($Simular) { return }
    $de = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ((Test-Path $carpeta) -and ($de -split ';') -notcontains $carpeta) {
        [Environment]::SetEnvironmentVariable('Path', ((@($de, $carpeta) | Where-Object { $_ }) -join ';'), 'User')
    }
}

# (Con otro nombre que el programa: PowerShell no distingue mayúsculas, y una
# función `Winget` se llamaría a sí misma.)
function Con-Winget($id, $extra = @()) {
    if ($Simular) { Write-Host "   winget $id"; return }
    if (-not (Hay 'winget')) { throw (Texto 'falta winget: instala «Instalador de aplicación» desde Microsoft Store' 'winget is missing: install "App Installer" from the Microsoft Store') }
    & winget.exe install --id $id --exact --source winget --silent --accept-package-agreements --accept-source-agreements @extra
    # Ya estaba, y no hay nada más nuevo.
    if ($LASTEXITCODE -in 0, -1978335189, -1978335135) { return }
    # Con esas condiciones no lo hay: como venga.
    if ($extra) { Con-Winget $id; return }
    throw "winget: $LASTEXITCODE"
}
# En otro PowerShell: algunos acaban con `exit`, y cerrarían este.
function Oficial($url) {
    if ($Simular) { Write-Host "   $url"; return }
    & powershell -NoProfile -ExecutionPolicy Bypass -Command "`$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol='Tls12'; Invoke-RestMethod '$url' | Invoke-Expression"
    if ($LASTEXITCODE -ne 0) { throw "$url ($LASTEXITCODE)" }
}
function Con-Npm($paquete) {
    if ($Simular) { Write-Host "   npm $paquete"; return }
    if (-not (Hay 'npm')) { Con-Winget 'OpenJS.NodeJS.LTS'; Refrescar }
    & cmd /c "npm install -g $paquete@latest"
    if ($LASTEXITCODE -ne 0) { throw "npm: $LASTEXITCODE" }
}

# Un agente que ya está se actualiza por donde se puso: por otro lado quedarían
# dos, y mandaría el viejo si va antes en el PATH. Al acabar tiene que estar.
function Agente($programa, $winget, $npm, $nuevo) {
    $esta = Get-Command $programa -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($winget -and $esta.Source -like '*\WinGet\*') { Con-Winget $winget }
    elseif ($npm -and $esta.Source -match '\\(npm|node_modules)\\') { Con-Npm $npm }
    else { & $nuevo }
    if ($Simular) { return }
    Refrescar
    if (-not (Hay $programa)) { throw (Texto "se ha instalado, pero no se encuentra «$programa»" "installed, but `"$programa`" cannot be found") }
}

$como = [ordered]@{
    git         = { Con-Winget 'Git.Git' @('--scope', 'user') }
    tesseract   = { Con-Winget 'tesseract-ocr.tesseract' }
    opensc      = { Con-Winget 'OpenSC.OpenSC' }
    claude      = { Agente 'claude' 'Anthropic.ClaudeCode' '@anthropic-ai/claude-code' { Oficial 'https://claude.ai/install.ps1'; Apuntar "$env:USERPROFILE\.local\bin" } }
    codex       = { Agente 'codex' 'OpenAI.Codex' '@openai/codex' { $env:CODEX_NON_INTERACTIVE = '1'; Oficial 'https://chatgpt.com/codex/install.ps1' } }
    copilot     = { Agente 'copilot' 'GitHub.Copilot' '@github/copilot' { Con-Winget 'GitHub.Copilot' } }
    antigravity = { Agente 'agy' '' '' { Oficial 'https://antigravity.google/cli/install.ps1'; Apuntar "$env:LOCALAPPDATA\agy\bin" } }
    gemini      = { Agente 'gemini' '' '@google/gemini-cli' { Con-Npm '@google/gemini-cli' } }
    opencode    = { Agente 'opencode' 'Anomaly.OpenCode' '@opencode/cli' { Con-Npm '@opencode/cli' } }
}

$pedidos = $Que -split ',' | ForEach-Object { $_.Trim().ToLower() } | Where-Object { $_ }
$mal = @()
Refrescar
foreach ($p in $pedidos) {
    Write-Host "`n== $p" -ForegroundColor Cyan
    try {
        if (-not $como.Contains($p)) { throw (Texto 'no sé qué es' 'unknown') }
        & $como[$p]
        Refrescar
    } catch {
        Write-Host "   $_" -ForegroundColor Red
        $mal += $p
    }
}

Write-Host ''
if ($mal) {
    Write-Host ((Texto 'No se ha podido instalar: ' 'Could not install: ') + ($mal -join ', ')) -ForegroundColor Yellow
    Write-Host (Texto 'Cid funciona igual, sin esa parte.' 'Cid still works, without that part.')
    if (-not $Callado) { Read-Host (Texto 'Pulsa Intro para seguir' 'Press Enter to continue') | Out-Null }
    exit 1
}
Write-Host (Texto 'Todo instalado.' 'Everything installed.') -ForegroundColor Green
