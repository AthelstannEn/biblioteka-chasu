# Зібрати інсталятор: dist\BibliotekaChasu-Setup-<версія>.exe і dist\SHA256SUMS.txt.
# Запуск:  powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1
param([string]$Iscc = "")
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
Set-Location $root
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
# Інтерфейс кімнати вбудовується в room.exe під час компіляції, тож збирається першим.
Push-Location room
pnpm install --frozen-lockfile
if ($LASTEXITCODE) { Pop-Location; throw "pnpm install" }
pnpm run build
if ($LASTEXITCODE) { Pop-Location; throw "pnpm build" }
Pop-Location
cargo build --release --locked
if ($LASTEXITCODE) { throw "cargo build" }
if (-not $Iscc) {
    $Iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Iscc) { throw "Не знайдено Inno Setup 6 (winget install JRSoftware.InnoSetup)" }
& $Iscc /Qp "/DAppVersion=$version" installer\biblioteka-chasu.iss
if ($LASTEXITCODE) { throw "ISCC" }
$files = @("target\release\collector.exe", "target\release\chas.exe", "target\release\room.exe", "dist\BibliotekaChasu-Setup-$version.exe")
$files | ForEach-Object { "{0}  {1}" -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), (Split-Path $_ -Leaf) } |
    Set-Content dist\SHA256SUMS.txt -Encoding ascii
Get-Content dist\SHA256SUMS.txt
