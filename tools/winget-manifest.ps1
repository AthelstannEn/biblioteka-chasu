<#
.SYNOPSIS
  Маніфести winget для релізу: version, installer, locale (uk-UA за замовчуванням, en-US).

.DESCRIPTION
  Рахує SHA-256 інсталятора й пише чотири YAML-файли в -Out. Нічого не надсилає:
  подати маніфести до microsoft/winget-pkgs — окремий ручний крок (див. packaging/winget/README.md).

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\winget-manifest.ps1 -Version 0.5.0 -Installer dist\BibliotekaChasu-Setup-0.5.0.exe -Out dist\winget
#>
param(
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [string]$Installer,
    [Parameter(Mandatory)] [string]$Out,
    [string]$Repo = "AthelstannEn/biblioteka-chasu",
    [string]$License = "Proprietary",
    [string]$LicenseUrl = ""
)
$ErrorActionPreference = "Stop"
$id = "AthelstannEn.BibliotekaChasu"
$mv = "1.9.0"
$sha = (Get-FileHash $Installer -Algorithm SHA256).Hash.ToUpper()
$file = Split-Path $Installer -Leaf
$url = "https://github.com/$Repo/releases/download/v$Version/$file"
$root = Split-Path $PSScriptRoot
# ProductCode Inno Setup = AppId + "_is1" (запис у «Програмах»).
$appId = ((Select-String -Path (Join-Path $root "installer\biblioteka-chasu.iss") -Pattern '^AppId=\{\{(.+)\}').Matches[0].Groups[1].Value)
$date = Get-Date -Format "yyyy-MM-dd"
$licenseUrlLine = if ($LicenseUrl) { "LicenseUrl: $LicenseUrl`n" } else { "" }

$files = [ordered]@{
"$id.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.$mv.schema.json
PackageIdentifier: $id
PackageVersion: $Version
DefaultLocale: uk-UA
ManifestType: version
ManifestVersion: $mv
"@
"$id.installer.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.$mv.schema.json
PackageIdentifier: $id
PackageVersion: $Version
InstallerLocale: uk-UA
MinimumOSVersion: 10.0.17763.0
InstallerType: inno
UpgradeBehavior: install
ProductCode: '{$appId}_is1'
ReleaseDate: $date
Dependencies:
  PackageDependencies:
  - PackageIdentifier: Microsoft.EdgeWebView2Runtime
Installers:
- Architecture: x64
  Scope: user
  InstallerUrl: $url
  InstallerSha256: $sha
  InstallerSwitches:
    Custom: /CURRENTUSER
- Architecture: x64
  Scope: machine
  InstallerUrl: $url
  InstallerSha256: $sha
  ElevationRequirement: elevatesSelf
  InstallerSwitches:
    Custom: /ALLUSERS
ManifestType: installer
ManifestVersion: $mv
"@
"$id.locale.uk-UA.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.$mv.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: uk-UA
Publisher: Бібліотека часу
PublisherUrl: https://github.com/$($Repo.Split('/')[0])
PackageName: Бібліотека часу
PackageUrl: https://github.com/$Repo
License: $License
$licenseUrlLine
ShortDescription: Локальний облік часу за комп'ютером, показаний як кімната-бібліотека.
Description: |-
  Записує, у якій програмі й вікні минає час, помічає неактивність і паузи, показує віджет на робочому столі
  та кімнату з полицями-категоріями. Усе зберігається лише на цьому комп'ютері: у програмі немає мережевого коду,
  телеметрії й автооновлення. Клавіатура не записується (лише кількість натискань, якщо ввімкнути).
Moniker: biblioteka-chasu
Tags:
- time-tracking
- productivity
- privacy
- offline
- облік-часу
ReleaseNotesUrl: https://github.com/$Repo/releases/tag/v$Version
ManifestType: defaultLocale
ManifestVersion: $mv
"@
"$id.locale.en-US.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.locale.$mv.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: en-US
Publisher: Бібліотека часу
PackageName: Biblioteka Chasu (Time Library)
PackageUrl: https://github.com/$Repo
License: $License
$licenseUrlLine
ShortDescription: Local-only time tracker for Windows that shows your day as a library room. Ukrainian interface.
Description: |-
  Records which app and window you spend time in, detects idle time and pauses, and shows a desktop widget
  and a room with category shelves. Everything stays on this computer: no network code, no telemetry,
  no auto-update. Keystrokes are never recorded (only an optional press count).
Tags:
- time-tracking
- productivity
- privacy
- offline
ManifestType: locale
ManifestVersion: $mv
"@
}

New-Item -ItemType Directory -Force $Out | Out-Null
$utf8 = New-Object System.Text.UTF8Encoding($false)
foreach ($k in $files.Keys) {
    $text = ($files[$k] -replace "`r`n", "`n") -replace "`n`n(ShortDescription)", "`n`$1"
    [System.IO.File]::WriteAllText((Join-Path $Out $k), $text + "`n", $utf8)
}
"winget: $id $Version → $Out (SHA256 $sha)"
