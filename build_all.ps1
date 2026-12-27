param(
    [string]$CertPath = $env:TURBOTORRENT_CERT_PATH,
    [string]$CertPassword = $env:TURBOTORRENT_CERT_PASSWORD,
    [string]$CertThumbprint = $env:TURBOTORRENT_CERT_THUMBPRINT
)

$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$EngineDir = Join-Path $RootDir "engine"
$AppDir = Join-Path $RootDir "app"
$ReleaseDir = Join-Path $AppDir "build\windows\x64\runner\Release"
$DistDir = Join-Path $RootDir "dist"
$SignScript = Join-Path $RootDir "sign_release.ps1"
$Version = "1.0.0"

Write-Host "=== [1/6] Weryfikacja Clippy, testów i kompilacja silnika (Rust Release) ===" -ForegroundColor Cyan
Push-Location $EngineDir
try {
    cargo clippy --workspace --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "cargo clippy zakończony błędem ($LASTEXITCODE)" }

    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo test zakończony błędem ($LASTEXITCODE)" }

    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release zakończony błędem ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

Write-Host "=== [2/6] Pobieranie zależności, analiza i testy widgetów (Flutter) ===" -ForegroundColor Cyan
Push-Location $AppDir
try {
    flutter pub get
    if ($LASTEXITCODE -ne 0) { throw "flutter pub get zakończony błędem ($LASTEXITCODE)" }

    flutter analyze
    if ($LASTEXITCODE -ne 0) { throw "flutter analyze zakończony błędem ($LASTEXITCODE)" }

    flutter test
    if ($LASTEXITCODE -ne 0) { throw "flutter test zakończony błędem ($LASTEXITCODE)" }

    Write-Host "=== [3/6] Kompilacja natywnej aplikacji Windows (Flutter Release) ===" -ForegroundColor Cyan
    Get-Process -Name turbotorrent,tt-daemon -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($ReleaseDir, [System.StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object {
            if ($_.CloseMainWindow()) { Start-Sleep -Milliseconds 600 }
            if (-not $_.HasExited) { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
        }
    flutter build windows --release
    if ($LASTEXITCODE -ne 0) { throw "flutter build windows --release zakończony błędem ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

Write-Host "=== [4/6] Kopiowanie tt-daemon.exe obok turbotorrent.exe ===" -ForegroundColor Cyan
$DaemonSrc = Join-Path $EngineDir "target\release\tt-daemon.exe"
$DaemonDst = Join-Path $ReleaseDir "tt-daemon.exe"
$AppExe = Join-Path $ReleaseDir "turbotorrent.exe"

if (-not (Test-Path $DaemonSrc)) {
    throw "Nie znaleziono skompilowanego silnika: $DaemonSrc"
}
if (-not (Test-Path $AppExe)) {
    throw "Nie znaleziono skompilowanej aplikacji Flutter: $AppExe"
}

Copy-Item -Path $DaemonSrc -Destination $DaemonDst -Force

Write-Host "=== [5/6] Opcjonalne podpisywanie cyfrowe binarek aplikacji ===" -ForegroundColor Cyan
if (Test-Path $SignScript) {
    & $SignScript -Files @($AppExe, $DaemonDst) -CertPath $CertPath -CertPassword $CertPassword -CertThumbprint $CertThumbprint
    if ($LASTEXITCODE -ne 0) { throw "sign_release.ps1 zakończony błędem ($LASTEXITCODE)" }
}

Write-Host "=== [6/6] Pakowanie własnego instalatora i wersji Portable (.exe) ===" -ForegroundColor Cyan
$PackagerExe = Join-Path $EngineDir "target\release\tt-packager.exe"
$SetupStubExe = Join-Path $EngineDir "target\release\tt-setup.exe"
$PortableStubExe = Join-Path $EngineDir "target\release\tt-portable.exe"

if (-not (Test-Path $DistDir)) {
    New-Item -ItemType Directory -Path $DistDir | Out-Null
}

$InstallerOut = Join-Path $DistDir "TurboTorrent-Setup-$Version.exe"
$PortableOut = Join-Path $DistDir "TurboTorrent-Portable-$Version.exe"

& $PackagerExe --source $ReleaseDir --stub $SetupStubExe --output $InstallerOut --version $Version
if ($LASTEXITCODE -ne 0) { throw "Pakowanie instalatora nie powiodło się ($LASTEXITCODE)" }

& $PackagerExe --source $ReleaseDir --stub $PortableStubExe --output $PortableOut --version $Version
if ($LASTEXITCODE -ne 0) { throw "Pakowanie wersji przenośnej nie powiodło się ($LASTEXITCODE)" }

if (Test-Path $SignScript) {
    & $SignScript -Files @($InstallerOut, $PortableOut) -CertPath $CertPath -CertPassword $CertPassword -CertThumbprint $CertThumbprint
    if ($LASTEXITCODE -ne 0) { throw "Podpisywanie plików wydania nie powiodło się ($LASTEXITCODE)" }
}

Write-Host ""
Write-Host "GOTOWE! Kompletna aplikacja TurboTorrent zbudowana pomyślnie:" -ForegroundColor Green
Write-Host "  Folder wydania   : $ReleaseDir"
Write-Host "  Aplikacja GUI    : $AppExe" -ForegroundColor Yellow
Write-Host "  Silnik w tle     : $DaemonDst"
Write-Host "  Instalator (1x)  : $InstallerOut" -ForegroundColor Green
Write-Host "  Wersja przenośna : $PortableOut" -ForegroundColor Green
