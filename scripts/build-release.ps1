$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

Push-Location $root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Push-Location (Join-Path $root 'installer')
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally {
        Pop-Location
    }

    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    Copy-Item (Join-Path $root 'target\release\carrio.exe') (Join-Path $dist 'carrio.exe') -Force
    Copy-Item (Join-Path $root 'installer\target\release\CarrioSetup.exe') (Join-Path $dist 'CarrioSetup.exe') -Force

    $c = Get-Item (Join-Path $dist 'carrio.exe')
    $s = Get-Item (Join-Path $dist 'CarrioSetup.exe')
    Write-Output ("carrio.exe={0} bytes ({1:N3} MB)" -f $c.Length, ($c.Length / 1MB))
    Write-Output ("CarrioSetup.exe={0} bytes ({1:N3} MB)" -f $s.Length, ($s.Length / 1MB))
} finally {
    Pop-Location
}
