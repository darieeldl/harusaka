# Compila Harusaka y Studio (release) y crea el instalador en dist\.
# Necesita Inno Setup 6 (winget install JRSoftware.InnoSetup).
#   powershell -ExecutionPolicy Bypass -File installer\build.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'No se encontró Inno Setup 6 (ISCC.exe).' }

Push-Location $root
try {
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw 'La compilación falló.' }
    # La versión, de Cargo.toml (la de [package]).
    $version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
    & $iscc /Qp "/DAppVersion=$version" installer\harusaka.iss
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup falló.' }
    Get-Item "dist\Harusaka-$version-instalador.exe"
} finally {
    Pop-Location
}
