param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Files,
    [string]$CertPath = $env:TURBOTORRENT_CERT_PATH,
    [string]$CertPassword = $env:TURBOTORRENT_CERT_PASSWORD,
    [string]$CertThumbprint = $env:TURBOTORRENT_CERT_THUMBPRINT,
    [string]$TimestampUrl = "http://timestamp.digicert.com"
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($CertPath) -and [string]::IsNullOrWhiteSpace($CertThumbprint)) {
    Write-Host "[sign_release] Brak certyfikatu (-CertPath lub -CertThumbprint) — pomijam podpisywanie cyfrowe." -ForegroundColor DarkGray
    exit 0
}

$Signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1
if (-not $Signtool) {
    $Signtool = Get-ChildItem -Path "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending |
        Select-Object -ExpandProperty FullName -First 1
}

if (-not $Signtool -or -not (Test-Path $Signtool)) {
    throw "Nie znaleziono narzędzia signtool.exe w systemie."
}

foreach ($File in $Files) {
    if (-not (Test-Path $File)) {
        Write-Host "[sign_release] Pominięto brakujący plik: $File" -ForegroundColor Yellow
        continue
    }

    $Args = @("sign", "/fd", "SHA256", "/tr", $TimestampUrl, "/td", "SHA256")
    if (-not [string]::IsNullOrWhiteSpace($CertPath)) {
        $Args += @("/f", $CertPath)
        if (-not [string]::IsNullOrWhiteSpace($CertPassword)) {
            $Args += @("/p", $CertPassword)
        }
    } else {
        $Args += @("/sha1", $CertThumbprint)
    }
    $Args += $File

    Write-Host "[sign_release] Podpisywanie: $File" -ForegroundColor Cyan
    & $Signtool @Args
    if ($LASTEXITCODE -ne 0) {
        throw "Podpis cyfrowy signtool.exe nie powiódł się dla: $File (kod $LASTEXITCODE)"
    }
}

Write-Host "[sign_release] Zakończono podpisywanie pomyślnie." -ForegroundColor Green
