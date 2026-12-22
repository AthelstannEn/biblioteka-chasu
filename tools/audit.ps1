<#
.SYNOPSIS
  Перевірка безпеки «Бібліотеки часу»: мережа, ресурси, межі Windows, цілісність.

.DESCRIPTION
  Скрипт лише читає: нічого не змінює, нікуди не надсилає. Права адміністратора не потрібні.
  1. Імпорти exe: чи викликає програма мережеві бібліотеки Windows (розбір PE-заголовка).
  2. Живий процес: мережеві з'єднання й порти (TCP/UDP) — має бути нуль.
  3. Ресурси за N секунд: CPU, відеокарта (GPU), пам'ять — ознаки майнінгу.
  4. Межі від Windows: процес у Job Object, найнижчий пріоритет (режим ефективності).
  5. Цілісність: SHA-256 і цифровий підпис exe — для звірки з опублікованими.
  6. Кімната (якщо відкрита): з'єднання room.exe і його процесів WebView2 (msedgewebview2.exe).

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\audit.ps1
  powershell -ExecutionPolicy Bypass -File tools\audit.ps1 -Seconds 300
#>
param(
    [int]$Seconds = 60,
    [string]$Dir = ""
)

$ErrorActionPreference = "Stop"
$results = New-Object System.Collections.Generic.List[object]
function Add-Result($name, $ok, $detail) {
    $script:results.Add([pscustomobject]@{ Перевірка = $name; Результат = $(if ($ok -eq $true) { "OK" } elseif ($ok -eq $false) { "ПРОВАЛ" } else { "увага" }); Деталі = $detail })
}

# Мережеві бібліотеки Windows: сокети, HTTP, DNS, WebSocket, SMB.
$netDlls = @("ws2_32.dll","wsock32.dll","mswsock.dll","wininet.dll","winhttp.dll","urlmon.dll","dnsapi.dll",
             "iphlpapi.dll","httpapi.dll","websocket.dll","webio.dll","netapi32.dll","mpr.dll","winnsi.dll","fwpuclnt.dll")

# ---------------------------------------------------------------- 1. імпорти exe
function Get-PeImports([string]$path) {
    $b = [System.IO.File]::ReadAllBytes($path)
    $pe = [BitConverter]::ToInt32($b, 0x3C)
    $opt = $pe + 24
    $magic = [BitConverter]::ToUInt16($b, $opt)
    $ddBase = if ($magic -eq 0x20B) { $opt + 112 } else { $opt + 96 }
    $nSec = [BitConverter]::ToUInt16($b, $pe + 6)
    $secBase = $opt + [BitConverter]::ToUInt16($b, $pe + 20)
    $secs = for ($i = 0; $i -lt $nSec; $i++) {
        $s = $secBase + 40 * $i
        [pscustomobject]@{ Va = [BitConverter]::ToUInt32($b, $s + 12); Size = [BitConverter]::ToUInt32($b, $s + 8); Raw = [BitConverter]::ToUInt32($b, $s + 20) }
    }
    function ToOff($rva) { foreach ($s in $secs) { if ($rva -ge $s.Va -and $rva -lt $s.Va + [Math]::Max($s.Size, 1)) { return $rva - $s.Va + $s.Raw } }; return -1 }
    function CStr($off) { $e = $off; while ($b[$e] -ne 0) { $e++ }; [Text.Encoding]::ASCII.GetString($b, $off, $e - $off) }
    $names = @()
    # Каталог імпорту (1) і відкладеного імпорту (13).
    foreach ($idx in 1, 13) {
        $rva = [BitConverter]::ToUInt32($b, $ddBase + 8 * $idx)
        if ($rva -eq 0) { continue }
        $off = ToOff $rva
        $step = if ($idx -eq 1) { 20 } else { 32 }
        $nameAt = if ($idx -eq 1) { 12 } else { 4 }
        while ($off -ge 0) {
            $n = [BitConverter]::ToUInt32($b, $off + $nameAt)
            if ($n -eq 0) { break }
            $names += (CStr (ToOff $n)).ToLower()
            $off += $step
        }
    }
    $names | Sort-Object -Unique
}

if (-not $Dir) {
    $proc = Get-Process collector -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($proc) { $Dir = Split-Path $proc.Path } else { $Dir = Join-Path (Split-Path $PSScriptRoot) "target\release" }
}
foreach ($exe in "collector.exe", "chas.exe") {
    $p = Join-Path $Dir $exe
    if (-not (Test-Path $p)) { Add-Result "Імпорти $exe" $null "файл не знайдено: $p"; continue }
    $imp = Get-PeImports $p
    $bad = $imp | Where-Object { $netDlls -contains $_ }
    Add-Result "Імпорти $exe" ($bad.Count -eq 0) $(if ($bad) { "мережеві: " + ($bad -join ", ") } else { "немає мережевих бібліотек; усього $($imp.Count): " + ($imp -join ", ") })
}

# ---------------------------------------------------------------- 2–4. живий процес
$proc = Get-Process collector -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $proc) {
    Add-Result "Процес collector.exe" $null "не запущено — перевірки 2–4 пропущено"
} else {
    $id = $proc.Id
    # Завантажені модулі: сюди потрапляє й те, що підтягують системні бібліотеки.
    $mods = $proc.Modules | ForEach-Object { $_.ModuleName.ToLower() }
    $loadedNet = $mods | Where-Object { $netDlls -contains $_ }
    Add-Result "Завантажені бібліотеки" $(if ($loadedNet) { $null } else { $true }) $(if ($loadedNet) { "підтягнуто системою (не означає з'єднань): " + ($loadedNet -join ", ") } else { "мережевих немає (усього модулів: $($mods.Count))" })

    $deadline = (Get-Date).AddSeconds($Seconds)
    $tcpSeen = @{}; $udpSeen = @{}
    $cpu0 = $proc.TotalProcessorTime; $t0 = Get-Date
    $maxWs = 0; $maxPriv = 0; $gpuMax = 0.0
    $cores = [Environment]::ProcessorCount
    Write-Host "Спостерігаю за collector.exe (PID $id) $Seconds с..."
    while ((Get-Date) -lt $deadline) {
        Get-NetTCPConnection -OwningProcess $id -ErrorAction SilentlyContinue | ForEach-Object { $tcpSeen["$($_.LocalAddress):$($_.LocalPort)->$($_.RemoteAddress):$($_.RemotePort) $($_.State)"] = 1 }
        Get-NetUDPEndpoint -OwningProcess $id -ErrorAction SilentlyContinue | ForEach-Object { $udpSeen["$($_.LocalAddress):$($_.LocalPort)"] = 1 }
        $proc.Refresh()
        $maxWs = [Math]::Max($maxWs, $proc.WorkingSet64); $maxPriv = [Math]::Max($maxPriv, $proc.PrivateMemorySize64)
        try {
            $g = (Get-Counter "\GPU Engine(pid_$($id)_*)\Utilization Percentage" -ErrorAction Stop).CounterSamples | Measure-Object CookedValue -Sum
            $gpuMax = [Math]::Max($gpuMax, [double]$g.Sum)
        } catch { }
        Start-Sleep -Seconds 2
    }
    $proc.Refresh()
    $cpu = ($proc.TotalProcessorTime - $cpu0).TotalSeconds / ((Get-Date) - $t0).TotalSeconds / $cores * 100

    Add-Result "Мережеві з'єднання TCP" ($tcpSeen.Count -eq 0) $(if ($tcpSeen.Count) { $tcpSeen.Keys -join "; " } else { "жодного за $Seconds с" })
    Add-Result "Відкриті порти UDP" ($udpSeen.Count -eq 0) $(if ($udpSeen.Count) { $udpSeen.Keys -join "; " } else { "жодного за $Seconds с" })
    Add-Result "CPU (від усіх ядер)" ($cpu -le 0.5) ("середнє {0:N3} % за {1} с; межа вимог 0,5 %" -f $cpu, $Seconds)
    Add-Result "Відеокарта (GPU)" ($gpuMax -lt 0.5) ("найбільше {0:N2} %" -f $gpuMax)
    Add-Result "Пам'ять" ($maxWs -le 20MB) ("робочий набір до {0:N1} МБ (межа 20), приватна до {1:N1} МБ" -f ($maxWs / 1MB), ($maxPriv / 1MB))

    Add-Type -Namespace Audit -Name Native -MemberDefinition @"
[DllImport("kernel32.dll")] public static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool result);
"@
    $inJob = $false
    [void][Audit.Native]::IsProcessInJob($proc.Handle, [IntPtr]::Zero, [ref]$inJob)
    # Процес може бути в чужому Job Object (наприклад, запущений з термінала), тому
    # звіряємо ще й запис збирача про власні межі в журналі поточного запуску.
    $log = Join-Path $env:LOCALAPPDATA "BibliotekaChasu\collector.log"
    $limLine = ""
    if (Test-Path $log) {
        $lines = Get-Content $log -Encoding UTF8
        $start = ($lines | Select-String "запуск, версія" | Select-Object -Last 1).LineNumber
        if ($start) { $limLine = ($lines[($start - 2)..($lines.Count - 1)] | Select-String "межі Windows" | Select-Object -Last 1).Line }
    }
    $own = $limLine -match "МБ — увімкнено"
    Add-Result "Межі від Windows (Job Object)" ($inJob -and $own) $(if ($own) { $limLine.Substring(17) } elseif ($inJob) { "процес у чужому Job Object, власних меж у журналі немає" } else { "процес не в Job Object" })
    Add-Result "Режим ефективності" ($proc.PriorityClass -eq "Idle") "пріоритет: $($proc.PriorityClass)"
    $children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$id" | ForEach-Object Name
    Add-Result "Дочірні процеси" ($children.Count -eq 0) $(if ($children) { $children -join ", " } else { "немає" })
}

# ---------------------------------------------------------------- 6. кімната
# room.exe показує інтерфейс через WebView2: його сторінки працюють в окремих процесах
# msedgewebview2.exe. Перевіряємо з'єднання всього дерева процесів кімнати.
function Get-RoomTree {
    $all = Get-CimInstance Win32_Process
    $ids = @($all | Where-Object Name -eq "room.exe" | ForEach-Object ProcessId)
    $i = 0
    while ($i -lt $ids.Count) {
        $ids += @($all | Where-Object { $_.ParentProcessId -eq $ids[$i] } | ForEach-Object ProcessId)
        $i++
    }
    $ids | Sort-Object -Unique
}
$roomExe = Join-Path $Dir "room.exe"
if (Test-Path $roomExe) {
    $imp = Get-PeImports $roomExe
    $net = $imp | Where-Object { $netDlls -contains $_ }
    Add-Result "Імпорти room.exe" $(if ($net) { $null } else { $true }) $(if ($net) { "довідково: системні " + ($net -join ", ") + " (Tauri/WebView2); важать живі з'єднання нижче" } else { "немає мережевих бібліотек" })
}
$tree = @(Get-RoomTree)
if (-not $tree.Count) {
    Add-Result "Кімната (room.exe)" $null "не відкрита — відкрийте кімнату й запустіть перевірку ще раз, щоб перевірити й її"
} else {
    $sec = [Math]::Min($Seconds, 30)
    Write-Host "Спостерігаю за кімнатою (процесів: $($tree.Count)) $sec с..."
    $rt = @{}; $ru = @{}; $maxMem = 0
    $end = (Get-Date).AddSeconds($sec)
    while ((Get-Date) -lt $end) {
        $tree = @(Get-RoomTree)
        foreach ($p in $tree) {
            Get-NetTCPConnection -OwningProcess $p -ErrorAction SilentlyContinue | ForEach-Object { $rt["PID $p $($_.RemoteAddress):$($_.RemotePort) $($_.State)"] = 1 }
            Get-NetUDPEndpoint -OwningProcess $p -ErrorAction SilentlyContinue | ForEach-Object { $ru["PID $p $($_.LocalAddress):$($_.LocalPort)"] = 1 }
        }
        $mem = ($tree | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).PrivateMemorySize64 } | Measure-Object -Sum).Sum
        $maxMem = [Math]::Max($maxMem, [double]$mem)
        Start-Sleep -Seconds 2
    }
    Add-Result "Кімната: з'єднання TCP" ($rt.Count -eq 0) $(if ($rt.Count) { $rt.Keys -join "; " } else { "жодного за $sec с (процесів: $($tree.Count))" })
    Add-Result "Кімната: порти UDP" ($ru.Count -eq 0) $(if ($ru.Count) { $ru.Keys -join "; " } else { "жодного за $sec с" })
    Add-Result "Кімната: пам'ять" $null ("приватна пам'ять усіх процесів до {0:N0} МБ (WebView2); закриття вікна звільняє її" -f ($maxMem / 1MB))
}

# ---------------------------------------------------------------- 5. цілісність
foreach ($exe in "collector.exe", "chas.exe", "room.exe") {
    $p = Join-Path $Dir $exe
    if (-not (Test-Path $p)) { continue }
    $h = (Get-FileHash $p -Algorithm SHA256).Hash
    $sig = Get-AuthenticodeSignature $p
    $signed = $sig.Status -eq "Valid"
    Add-Result "Підпис $exe" $(if ($signed) { $true } else { $null }) $(if ($signed) { "підписано: $($sig.SignerCertificate.Subject)" } else { "не підписано ($($sig.Status))" })
    Add-Result "SHA-256 $exe" $null "$h — звірте з SHA256SUMS у релізі"
}

$results | Format-Table -AutoSize -Wrap
$fails = @($results | Where-Object { $_.Результат -eq "ПРОВАЛ" }).Count
if ($fails) { Write-Host "Провалено перевірок: $fails" -ForegroundColor Red; exit 1 } else { Write-Host "Провалів немає." -ForegroundColor Green }
