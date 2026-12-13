<#
.SYNOPSIS
  Start an app several times and report: time from launch to its first screen, and memory of the app with all its
  child processes (WebView2 runs in several msedgewebview2.exe children) a few seconds after that.
.EXAMPLE
  ./measure.ps1 -Kind granary -Runs 5
  ./measure.ps1 -Kind slint -Renderer software -Runs 5
#>
param(
    [ValidateSet('granary', 'slint', 'egui', 'zapfast')][string]$Kind,
    [string]$Renderer = '',
    [int]$Runs = 5,
    [int]$SettleSeconds = 4
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

function Get-Tree([int]$rootId) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, WorkingSetSize, PrivatePageCount
    $ids = @($rootId); $added = $true
    while ($added) {
        $added = $false
        foreach ($p in $all) {
            if ($ids -contains $p.ParentProcessId -and -not ($ids -contains $p.ProcessId)) { $ids += $p.ProcessId; $added = $true }
        }
    }
    $all | Where-Object { $ids -contains $_.ProcessId }
}

switch ($Kind) {
    'granary' { $exe = "$env:LOCALAPPDATA\Granary\granary.exe"; $log = "$env:LOCALAPPDATA\Granary\logs" }
    'slint' { $exe = "$here\target\release\slint-test.exe"; $log = "$here\target\release\spike.log" }
    'egui' { $exe = "$here\target\release\egui-test.exe"; $log = "$here\target\release\spike.log" }
    'zapfast' { $exe = "$env:LOCALAPPDATA\Programs\ZapFast\zapfast.exe"; $log = $null }
}
if ($Renderer) { $env:SPIKE_RENDERER = $Renderer } else { Remove-Item Env:SPIKE_RENDERER -ErrorAction SilentlyContinue }
$name = [IO.Path]::GetFileNameWithoutExtension($exe)
if (Get-Process $name -ErrorAction SilentlyContinue) { throw "$name is already running; close it first." }

$results = @()
for ($i = 1; $i -le $Runs; $i++) {
    if ($Kind -in 'slint', 'egui') { Remove-Item $log -ErrorAction SilentlyContinue }
    $before = if ($Kind -eq 'granary') { (Get-ChildItem $log -Filter *.log | Sort-Object LastWriteTime | Select-Object -Last 1 | Get-Content | Select-String 'cold_start_ms').Count } else { 0 }
    $t0 = [DateTime]::UtcNow
    $p = Start-Process $exe -PassThru
    $ready = $null
    $deadline = (Get-Date).AddSeconds(20)
    while (-not $ready -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 20
        switch ($Kind) {
            'granary' {
                $f = Get-ChildItem $log -Filter *.log | Sort-Object LastWriteTime | Select-Object -Last 1
                $hits = @(Get-Content $f.FullName | Select-String 'cold_start_ms')
                if ($hits.Count -gt $before) {
                    $ts = [DateTime]::Parse(($hits[-1].Line -split ' ')[0]).ToUniversalTime()
                    $ready = ($ts - $t0).TotalMilliseconds
                }
            }
            'zapfast' {
                # No log hook: first visible main window (an upper bound for its first frame).
                $p.Refresh()
                if ($p.MainWindowHandle -ne 0) { $ready = ([DateTime]::UtcNow - $t0).TotalMilliseconds }
            }
            default {
                if (Test-Path $log) {
                    $line = Get-Content $log | Select-String '^\d+ ready' | Select-Object -First 1
                    if ($line) {
                        $ms = [int64](($line.Line -split ' ')[0])
                        $ready = ([DateTimeOffset]::FromUnixTimeMilliseconds($ms).UtcDateTime - $t0).TotalMilliseconds
                    }
                }
            }
        }
    }
    Start-Sleep -Seconds $SettleSeconds
    $tree = @(Get-Tree $p.Id)
    $ws = ($tree | Measure-Object WorkingSetSize -Sum).Sum / 1MB
    $priv = ($tree | Measure-Object PrivatePageCount -Sum).Sum / 1MB
    $results += [pscustomobject]@{ Run = $i; ReadyMs = [int]$ready; Processes = $tree.Count; WorkingSetMB = [int]$ws; PrivateMB = [int]$priv }
    foreach ($t in $tree) { Stop-Process -Id $t.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
}
$results | Format-Table -AutoSize | Out-String | Write-Host
$sorted = $results.ReadyMs | Sort-Object
$median = $sorted[[int][math]::Floor($sorted.Count / 2)]
"{0}{1}: median ready {2} ms, median private {3} MB, working set {4} MB, processes {5}" -f $Kind, $(if ($Renderer) { "/$Renderer" } else { '' }), $median, `
    (($results.PrivateMB | Sort-Object)[[int][math]::Floor($Runs / 2)]), (($results.WorkingSetMB | Sort-Object)[[int][math]::Floor($Runs / 2)]), $results[0].Processes
