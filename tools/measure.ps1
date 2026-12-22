<#
.SYNOPSIS
  Вимір RAM і CPU процесу collector протягом заданого часу.

.DESCRIPTION
  Раз на IntervalSec знімає Working Set, Private Bytes і час CPU процесу.
  CPU % рахується як частка від УСІХ ядер (як у Диспетчері завдань).
  Результат: CSV у measurements\ і підсумок у консолі.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\measure.ps1 -Minutes 60
#>
param(
    [int]$Minutes = 60,
    [int]$IntervalSec = 10,
    [string]$ProcessName = "collector"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$outDir = Join-Path $root "measurements"
New-Item -ItemType Directory -Force $outDir | Out-Null
$stamp = Get-Date -Format "yyyy-MM-dd_HH-mm"
$csv = Join-Path $outDir "collector_$stamp.csv"
$cores = [Environment]::ProcessorCount

$p = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $p) { Write-Error "Процес $ProcessName не запущено"; exit 1 }

"time,working_set_mb,private_mb,cpu_pct" | Out-File -Encoding utf8 $csv
$samples = @()
$end = (Get-Date).AddMinutes($Minutes)
$prevCpu = $p.TotalProcessorTime.TotalMilliseconds
$prevT = Get-Date
$startCpu = $prevCpu
$startT = $prevT

while ((Get-Date) -lt $end) {
    Start-Sleep -Seconds $IntervalSec
    $p.Refresh()
    if ($p.HasExited) { Write-Warning "Процес завершився"; break }
    $now = Get-Date
    $cpu = $p.TotalProcessorTime.TotalMilliseconds
    $pct = (($cpu - $prevCpu) / (($now - $prevT).TotalMilliseconds * $cores)) * 100
    $ws = [math]::Round($p.WorkingSet64 / 1MB, 2)
    $pv = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
    $row = [pscustomobject]@{ T = $now; WS = $ws; PV = $pv; CPU = [math]::Round($pct, 3) }
    $samples += $row
    "{0:HH:mm:ss},{1},{2},{3}" -f $now, $ws, $pv, $row.CPU | Out-File -Append -Encoding utf8 $csv
    $prevCpu = $cpu
    $prevT = $now
}

$total = (($p.TotalProcessorTime.TotalMilliseconds - $startCpu) / (((Get-Date) - $startT).TotalMilliseconds * $cores)) * 100
$ws = $samples | Measure-Object WS -Average -Maximum
$pv = $samples | Measure-Object PV -Average -Maximum
$cpuMax = ($samples | Measure-Object CPU -Maximum).Maximum

$summary = @"
Вимір collector.exe: $Minutes хв, крок $IntervalSec с, ядер: $cores
Working Set:   середнє $([math]::Round($ws.Average,1)) МБ, максимум $([math]::Round($ws.Maximum,1)) МБ   (межа 20 МБ)
Private Bytes: середнє $([math]::Round($pv.Average,1)) МБ, максимум $([math]::Round($pv.Maximum,1)) МБ
CPU:           середнє $([math]::Round($total,3)) %, пік за $IntervalSec с: $([math]::Round($cpuMax,2)) %   (межа 0,5 % у середньому)
CSV: $csv
"@
$summary | Out-File -Encoding utf8 ($csv -replace '\.csv$', '_summary.txt')
Write-Output $summary
