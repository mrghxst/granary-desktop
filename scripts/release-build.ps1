<#
.SYNOPSIS
  Build the Granary NSIS installer (per-user install) of the native app with the pinned libmpv bundled next to granary.exe.
  Writes target/release/bundle/nsis/<installer>.exe plus a .sha256 file and prints both. Idempotent.
  Runs on Windows PowerShell 5.1 and PowerShell 7; CI release.yml calls the same script.
.PARAMETER Install
  Run `pnpm install --frozen-lockfile` first.
#>
[CmdletBinding()]
param([switch]$Install)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
foreach ($dir in @((Join-Path $env:USERPROFILE '.cargo\bin'), (Join-Path $env:APPDATA 'npm'))) {
  if ($dir -and (Test-Path $dir) -and -not (($env:PATH -split ';') -contains $dir)) { $env:PATH = "$dir;$env:PATH" }
}

function Run([string]$Exe, [string[]]$CmdArgs) {
  Write-Host "==> $Exe $($CmdArgs -join ' ')" -ForegroundColor Cyan
  $ErrorActionPreference = 'Continue'
  & $Exe @CmdArgs
  $code = $LASTEXITCODE
  $ErrorActionPreference = 'Stop'
  Write-Host "<== exit $code"
  if ($code -ne 0) { throw "$Exe failed (exit $code)" }
}

$ps = (Get-Process -Id $PID).Path
Run $ps @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'scripts/fetch-libmpv.ps1')
if ($Install) { Run 'pnpm' @('install', '--frozen-lockfile') }
# Use the Tauri CLI solely to package the signed-update compatible NSIS installer.
Run 'cargo' @('build', '--release', '--locked', '-p', 'granary-native')
$release = Join-Path $root 'target\release'
Copy-Item (Join-Path $release 'granary-native.exe') (Join-Path $release 'granary.exe') -Force

# Skia is C++ and has no prebuilt static-runtime build, so granary.exe needs the Visual C++ runtime. A clean Windows 11
# has none: ship Microsoft's redistributable DLLs next to the exe, and stop when the exe needs one that is not shipped.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$crt = Get-ChildItem (Join-Path $vs 'VC\Redist\MSVC\14.*\x64\Microsoft.VC*.CRT') -Directory |
  Sort-Object { [version]$_.Parent.Parent.Name } | Select-Object -Last 1
$dumpbin = Get-ChildItem (Join-Path $vs 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe') | Select-Object -Last 1
if (-not $crt -or -not $dumpbin) { throw 'Visual C++ redistributable files or dumpbin.exe not found' }
$runtime = @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')
$runtimeDir = Join-Path $root 'vendor-bin\vcruntime'
New-Item -ItemType Directory -Force $runtimeDir | Out-Null
foreach ($dll in $runtime) { Copy-Item (Join-Path $crt.FullName $dll) $runtimeDir -Force }
$deps = & $dumpbin.FullName /nologo /dependents (Join-Path $release 'granary.exe')
if ($LASTEXITCODE -ne 0) { throw "dumpbin failed (exit $LASTEXITCODE)" }
$missing = $deps |
  Where-Object { $_ -match '^\s+((?:msvcp|vcruntime|concrt|vcomp)\S*\.dll)\s*$' } |
  ForEach-Object { $Matches[1].ToLowerInvariant() } | Where-Object { $runtime -notcontains $_ }
if ($missing) { throw "granary.exe needs runtime files the installer does not ship: $($missing -join ', ')" }
Get-ChildItem (Join-Path $root 'target\release\bundle\nsis') -Filter '*-setup.exe*' -ErrorAction SilentlyContinue | Remove-Item -Force
Run 'pnpm' @('--filter', 'granary-installer', 'tauri', 'bundle', '--bundles', 'nsis')

$out = Join-Path $root 'target\release\bundle\nsis'
$installer = Get-ChildItem $out -Filter '*-setup.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $installer) { throw "no installer found in $out" }
$hash = (Get-FileHash -Algorithm SHA256 $installer.FullName).Hash.ToLowerInvariant()
$shaFile = "$($installer.FullName).sha256"
# .NET write: Set-Content was observed to silently skip this *.exe.sha256 path in the agent shell.
[IO.File]::WriteAllText($shaFile, "$hash  $($installer.Name)")
if (-not (Test-Path $shaFile)) { throw "could not write $shaFile" }
Write-Host ""
Write-Host "installer : $($installer.FullName) ($([math]::Round($installer.Length / 1MB, 1)) MB)" -ForegroundColor Green
Write-Host "sha256    : $hash"
exit 0
