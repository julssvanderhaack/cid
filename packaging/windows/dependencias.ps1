# Instala los programas que usa Cid y los agentes de IA que se elijan, cada uno
# por su vía oficial. Lo lanza el instalador, y se puede volver a usar a mano:
#
#   powershell -ExecutionPolicy Bypass -File dependencias.ps1 -Que git,claude
#
# Si uno falla, sigue con los demás y al final dice cuáles.
param(
    [Parameter(Mandatory)] [string] $Que,
    [string] $Idioma = 'es',
    [switch] $Callado
)
$ErrorActionPreference = 'Stop'
$es = $Idioma -ne 'en'
function Texto($a, $b) { if ($es) { $a } else { $b } }

# Lo que se acaba de instalar no está en el PATH de este proceso.
function Refrescar {
    $env:Path = (@([Environment]::GetEnvironmentVariable('Path', 'Machine'), [Environment]::GetEnvironmentVariable('Path', 'User'), $env:Path) | Where-Object { $_ }) -join ';'
}
function Hay($programa) { [bool](Get-Command $programa -ErrorAction SilentlyContinue) }

function Winget($id, $extra = @()) {
    if (-not (Hay 'winget')) { throw (Texto 'falta winget: instala «Instalador de aplicación» desde Microsoft Store' 'winget is missing: install "App Installer" from the Microsoft Store') }
    & winget install --id $id --exact --source winget --silent --accept-package-agreements --accept-source-agreements @extra
    # Ya estaba, y no hay nada más nuevo.
    if ($LASTEXITCODE -notin 0, -1978335189, -1978335135) { throw "winget: $LASTEXITCODE" }
}
# En otro PowerShell: algunos acaban con `exit`, y cerrarían este.
function Oficial($url) {
    & powershell -NoProfile -ExecutionPolicy Bypass -Command "`$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol='Tls12'; Invoke-RestMethod '$url' | Invoke-Expression"
    if ($LASTEXITCODE -ne 0) { throw "$url ($LASTEXITCODE)" }
}
function Npm($paquete) {
    if (-not (Hay 'npm')) { Winget 'OpenJS.NodeJS.LTS'; Refrescar }
    & cmd /c "npm install -g $paquete"
    if ($LASTEXITCODE -ne 0) { throw "npm: $LASTEXITCODE" }
}

$como = [ordered]@{
    git         = { Winget 'Git.Git' @('--scope', 'user') }
    tesseract   = { Winget 'tesseract-ocr.tesseract' }
    opensc      = { Winget 'OpenSC.OpenSC' }
    claude      = { Oficial 'https://claude.ai/install.ps1' }
    codex       = { Oficial 'https://chatgpt.com/codex/install.ps1' }
    copilot     = { Winget 'GitHub.Copilot' }
    antigravity = { Oficial 'https://antigravity.google/cli/install.ps1' }
    gemini      = { Npm '@google/gemini-cli' }
    opencode    = { Npm '@opencode/cli' }
}

$pedidos = $Que -split ',' | ForEach-Object { $_.Trim().ToLower() } | Where-Object { $_ }
$mal = @()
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
