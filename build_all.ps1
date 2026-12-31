param(
    [string]$CertPath = $env:TURBOTORRENT_CERT_PATH,
    [string]$CertPassword = $env:TURBOTORRENT_CERT_PASSWORD,
    [string]$CertThumbprint = $env:TURBOTORRENT_CERT_THUMBPRINT
)

$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$StageDir = Join-Path $RootDir "target\release_bundle"
$DistDir = Join-Path $RootDir "dist"
$SignScript = Join-Path $RootDir "sign_release.ps1"
$Version = "2.0.0"

Write-Host "=== [1/4] Testy i kompilacja TurboTorrent (100% Rust Release) ===" -ForegroundColor Cyan
Push-Location $RootDir
try {
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo test zakonczony bledem ($LASTEXITCODE)" }

    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release zakonczony bledem ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

Write-Host "=== [2/4] Przygotowanie paczki wydania (jedna binarka turbotorrent.exe) ===" -ForegroundColor Cyan
$AppExeSrc = Join-Path $RootDir "target\release\turbotorrent.exe"
if (-not (Test-Path $AppExeSrc)) {
    throw "Nie znaleziono skompilowanej aplikacji: $AppExeSrc"
}
if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null
$AppExe = Join-Path $StageDir "turbotorrent.exe"
Copy-Item (Join-Path $RootDir "target\release\tt-daemon.exe") $StageDir -Force
Copy-Item -Path $AppExeSrc -Destination $AppExe -Force
foreach ($doc in @("README-2.0.md", "TurboTorrent-WebUI.cmd", "README.md", "LICENSE")) {
    $src = Join-Path $RootDir $doc
    if (Test-Path $src) { Copy-Item $src (Join-Path $StageDir $doc) -Force }
}

Write-Host "=== [3/4] Opcjonalne podpisywanie cyfrowe turbotorrent.exe ===" -ForegroundColor Cyan
if (Test-Path $SignScript) {
    & $SignScript -Files @($AppExe) -CertPath $CertPath -CertPassword $CertPassword -CertThumbprint $CertThumbprint
    if ($LASTEXITCODE -ne 0) { throw "sign_release.ps1 zakonczony bledem ($LASTEXITCODE)" }
}

Write-Host "=== [4/4] Pakowanie instalatora i wersji Portable (.exe) ===" -ForegroundColor Cyan
$PackagerExe = Join-Path $RootDir "target\release\tt-packager.exe"
$SetupStubExe = Join-Path $RootDir "target\release\tt-setup.exe"
$PortableStubExe = Join-Path $RootDir "target\release\tt-portable.exe"

if (-not (Test-Path $DistDir)) { New-Item -ItemType Directory -Path $DistDir | Out-Null }

$InstallerOut = Join-Path $DistDir "TurboTorrent-Setup-$Version.exe"
$PortableOut = Join-Path $DistDir "TurboTorrent-Portable-$Version.exe"

& $PackagerExe --source $StageDir --stub $SetupStubExe --output $InstallerOut --version $Version
if ($LASTEXITCODE -ne 0) { throw "Pakowanie instalatora nie powiodlo sie ($LASTEXITCODE)" }

& $PackagerExe --source $StageDir --stub $PortableStubExe --output $PortableOut --version $Version
if ($LASTEXITCODE -ne 0) { throw "Pakowanie wersji przenosnej nie powiodlo sie ($LASTEXITCODE)" }

if (Test-Path $SignScript) {
    & $SignScript -Files @($InstallerOut, $PortableOut) -CertPath $CertPath -CertPassword $CertPassword -CertThumbprint $CertThumbprint
    if ($LASTEXITCODE -ne 0) { throw "Podpisywanie plikow wydania nie powiodlo sie ($LASTEXITCODE)" }
}

Write-Host ""
Write-Host "GOTOWE! TurboTorrent $Version (100% Rust):" -ForegroundColor Green
Write-Host "  Aplikacja GUI    : $AppExeSrc"
Write-Host "  Instalator (1x)  : $InstallerOut"
Write-Host "  Wersja przenosna : $PortableOut"
