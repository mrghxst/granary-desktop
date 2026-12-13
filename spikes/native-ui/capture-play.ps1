<#
.SYNOPSIS
  Start a test app in play mode and save a picture of its window area (video + player controls) while the film plays.
  Only the app's own rectangle is captured.
#>
param([ValidateSet('slint', 'egui')][string]$Kind, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Cap {
  [DllImport("user32")] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32")] public static extern bool SetProcessDPIAware();
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
"@
[void][Cap]::SetProcessDPIAware()
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = "$here\target\release\$Kind-test.exe"
$log = "$here\target\release\spike.log"
Remove-Item $log -ErrorAction SilentlyContinue
$env:SPIKE_MODE = 'play'
$p = Start-Process $exe -PassThru
$deadline = (Get-Date).AddSeconds(20)
while ((Get-Date) -lt $deadline -and -not ((Test-Path $log) -and (Select-String -Path $log -Pattern 'controls shown=true' -Quiet))) { Start-Sleep -Milliseconds 100 }
Start-Sleep -Milliseconds 1200
$p.Refresh(); $h = $p.MainWindowHandle; "window $h"
$r = New-Object Cap+RECT
[void][Cap]::GetWindowRect($h, [ref]$r)
$bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
$g = [Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
$bmp.Save($Out, [Drawing.Imaging.ImageFormat]::Png)
"saved $Out ($($bmp.Width)x$($bmp.Height))"
$p.WaitForExit(20000) | Out-Null
Remove-Item Env:SPIKE_MODE

