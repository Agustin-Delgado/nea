<#
.SYNOPSIS
  Measures the scenario "20 heavy sites" with three counters: the private
  working set and the commit of the browser's process tree, and the memory
  counters of the whole system.

.DESCRIPTION
  tools\measure.ps1 and tools\memory.ps1 report the private working set. The
  trims of Nea lower that counter directly, and the trimmed pages are not
  freed (Windows keeps them in its compressed store or in the page file, and
  the commit stays). This script samples two more things, so that the
  figures of the working set can be read against them:

    1. pws_mb      private working set of the process tree
    2. commit_mb   commit (private bytes) of the same tree
    3. the system  available memory, committed bytes, the modified and
                   standby lists, and the working set of the process
                   "Memory Compression" (the RAM that the compressed store
                   uses)

  The pages are the 20 of the README: 10 real sites, each two times. Each
  browser gets a new temporary profile. The window of the browser is not put
  in front, and the script sends no key or click. A row also has the time
  since the last input of the session (session_idle_s) and whether the
  window of the browser is in front (in_front), so that a run in which
  somebody used the computer can be seen and dropped.

  Order of the samples:

    baseline, baseline-2   the system with no browser (before the run)
    Nea  open              10 s after the last of the 20 tabs loaded
    Nea  idle-60s ...      each 60 s, up to -IdleSec; no request goes to
                           Nea in this time (a request counts as use and
                           stops the trims at rest)
    Nea  after-state-request, then Nea closes
    after-nea-closed       15 s after Nea closed
    With -Edge, -Chrome and -Brave, the same for each of them: open (55 s after the start), idle-60s
    ..., after-<browser>-closed. -NoNea leaves Nea out.

  The "memory taken from the system" of a browser is the fall of
  available_mb between the baseline and its "open" sample, or the rise of
  available_mb between its last idle sample and the "after ... closed"
  sample. Run it on a quiet computer: any other program moves these
  counters too. The script needs the filter lists of Nea: a preparation run
  downloads them one time (as tools\measure.ps1 does), and the script copies
  them into the run that is measured.

  The script writes the rows as JSON to -Out after each sample, and prints
  each row.

.PARAMETER Exe
  nea.exe to measure. Default: target\release\nea.exe in this repository.

.PARAMETER BenchExe
  The `bench` example of this repository (`memtree` lists the process tree
  and its private working set). Default: target\release\examples\bench.exe.

.PARAMETER Tools
  The folder with bench.ps1 (the functions that talk to the pipe of Nea).
  Default: the folder of this script.

.PARAMETER Out
  The JSON file with the rows.

.PARAMETER IdleSec
  How long to measure the rest, in seconds, one sample each 60 s. Default
  300.

.PARAMETER ShieldCache
  A folder with the filter lists of an earlier run (the files of the
  folder `shield` of a profile). The script copies them and does not
  download them. Without it, a preparation run downloads them. A run
  without the lists would measure other pages (more ads load), so the
  script stops when it cannot get them.
.PARAMETER Edge
  Also measure Edge, after Nea, with the same pages.

.EXAMPLE
  tools\system-memory.ps1 -Out C:\Temp\sysmem.json -Edge
#>
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$BenchExe = '',
    [string]$Tools = '',
    [Parameter(Mandatory)][string]$Out,
    [int]$IdleSec = 300,
    # Nea trims its memory each 60 s at rest: one sample a minute can fall on
    # any point of that cycle (5 to 165 MB for the same build).
    [int]$EverySec = 5,
    [string]$ShieldCache = '',
    [switch]$Edge,
    [switch]$Chrome,
    [switch]$Brave,
    # Only the other browsers.
    [switch]$NoNea
)
$ErrorActionPreference = 'Stop'
# Windows PowerShell 5.1 leaves $PSScriptRoot empty in the defaults of param.
if (-not $Tools) { $Tools = $PSScriptRoot }
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $Exe) { $Exe = Join-Path $root 'target\release\nea.exe' }
if (-not $BenchExe) { $BenchExe = Join-Path $root 'target\release\examples\bench.exe' }
$Exe = (Resolve-Path $Exe).Path
$BenchExe = (Resolve-Path $BenchExe).Path
. (Join-Path $Tools 'bench.ps1')

$urls = @(
    'https://en.wikipedia.org/wiki/Web_browser', 'https://github.com/rust-lang/rust',
    'https://developer.mozilla.org/en-US/docs/Web/JavaScript', 'https://www.youtube.com/',
    'https://www.reddit.com/', 'https://www.infobae.com/', 'https://www.lanacion.com.ar/',
    'https://www.amazon.com/', 'https://stackoverflow.com/questions', 'https://www.nytimes.com/'
)
$twenty = for ($i = 0; $i -lt 20; $i++) { $urls[$i % $urls.Count] }

# The foreground window and the time since the last input of the session.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Fg {
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] struct LII { public uint cb; public uint t; }
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII l);
    public static uint Pid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
    public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return unchecked((uint)Environment.TickCount - l.t) / 1000.0; }
}
'@

function New-TempDir([string]$prefix) {
    $dir = Join-Path ([IO.Path]::GetTempPath()) ("$prefix-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $dir | Out-Null
    $dir
}

# The counters of the whole system, in MB.
function Get-System {
    $m = Get-CimInstance Win32_PerfRawData_PerfOS_Memory
    $store = Get-Process -Name 'Memory Compression' -ErrorAction SilentlyContinue | Select-Object -First 1
    [ordered]@{
        available_mb   = [Math]::Round($m.AvailableBytes / 1MB)
        committed_mb   = [Math]::Round($m.CommittedBytes / 1MB)
        modified_mb    = [Math]::Round($m.ModifiedPageListBytes / 1MB)
        standby_mb     = [Math]::Round(($m.StandbyCacheNormalPriorityBytes + $m.StandbyCacheReserveBytes + $m.StandbyCacheCoreBytes) / 1MB)
        compression_mb = if ($store) { [Math]::Round($store.WorkingSet64 / 1MB) } else { -1 }
    }
}

# The private working set (from `bench memtree`), the commit and the working
# set of each process of the tree that starts at $roots.
function Get-Tree([uint32[]]$roots) {
    if ($roots.Count -eq 0) { return [ordered]@{ pws_mb = 0; commit_mb = 0; ws_mb = 0; processes = 0; cpu_s = 0 } }
    $m = (& $BenchExe memtree @roots) | ConvertFrom-Json
    $commit = 0.0; $ws = 0.0; $cpu = 0.0
    foreach ($p in $m.processes) {
        $proc = Get-Process -Id $p.pid -ErrorAction SilentlyContinue
        if ($proc) { $commit += $proc.PrivateMemorySize64; $ws += $proc.WorkingSet64; $cpu += $proc.TotalProcessorTime.TotalSeconds }
    }
    [ordered]@{
        pws_mb    = [Math]::Round($m.total / 1MB, 1)
        commit_mb = [Math]::Round($commit / 1MB, 1)
        ws_mb     = [Math]::Round($ws / 1MB, 1)
        processes = @($m.processes).Count
        cpu_s     = [Math]::Round($cpu, 2)
    }
}

$script:Rows = New-Object System.Collections.Generic.List[object]
function Add-Sample([string]$browser, [string]$phase, [scriptblock]$roots, [uint32]$ownPid = 0) {
    $row = [ordered]@{ time = (Get-Date).ToString('HH:mm:ss'); browser = $browser; phase = $phase }
    $tree = Get-Tree (& $roots)
    foreach ($k in $tree.Keys) { $row[$k] = $tree[$k] }
    $sys = Get-System
    foreach ($k in $sys.Keys) { $row[$k] = $sys[$k] }
    $row.session_idle_s = [Math]::Round([Fg]::IdleSec())
    $row.in_front = ($ownPid -ne 0 -and [Fg]::Pid() -eq $ownPid)
    $script:Rows.Add([pscustomobject]$row)
    Write-Host ($row | ConvertTo-Json -Compress)
    $script:Rows | ConvertTo-Json -Depth 4 | Set-Content -Path $Out -Encoding UTF8
}

# The rest: a sample each $EverySec seconds, and the middle of the ones after
# the first minute (before it, the browser still puts the tabs to sleep).
function Add-Rest([string]$browser, [scriptblock]$roots, [uint32]$ownPid = 0) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    for ($at = $EverySec; $at -le $IdleSec; $at += $EverySec) {
        $wait = $at * 1000 - $clock.ElapsedMilliseconds
        if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        Add-Sample $browser "idle-${at}s" $roots $ownPid
    }
    $rest = @($script:Rows | Where-Object { $_.browser -eq $browser -and $_.phase -match '^idle-(\d+)s$' -and [int]$Matches[1] -gt 60 })
    if (-not $rest) { return }
    $own = @($rest | ForEach-Object pws_mb | Sort-Object)
    $cpu = ($rest[-1].cpu_s - $rest[0].cpu_s) / [Math]::Max(1, ($rest.Count - 1) * $EverySec) * 100
    Write-Host ("{0} at rest: private memory median {1} MB, lowest {2}, highest {3}; processor {4:N1} % of a core" -f $browser, $own[[int][Math]::Floor($own.Count / 2)], $own[0], $own[-1], $cpu)
}

# A new Nea with a temporary data folder and script control on its own pipe.
function Start-Nea([string]$shield) {
    $dir = New-TempDir 'nea-sysmem'
    [IO.File]::WriteAllText((Join-Path $dir 'settings.json'), '{"bench_enabled":true}')
    if ($shield) { Copy-Item -Recurse -LiteralPath $shield -Destination (Join-Path $dir 'shield') }
    $env:NEA_DATA_DIR = $dir
    $env:NEA_BENCH = '1'
    $env:NEA_BENCH_PIPE = 'sysmem-' + [Guid]::NewGuid().ToString('N').Substring(0, 6)
    $process = Start-Process -FilePath $Exe -PassThru
    Connect-Nea -TimeoutSec 20
    [pscustomobject]@{ Process = $process; Dir = $dir }
}

# Closes Nea, stops the engine processes of its data folder only, and removes the folder.
function Stop-Nea($run) {
    try { Invoke-Nea quit | Out-Null } catch { }
    Disconnect-Nea
    if (-not $run.Process.WaitForExit(15000)) { Stop-Process -Id $run.Process.Id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
    Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
        Where-Object { $_.CommandLine -and $_.CommandLine.Contains($run.Dir) } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Remove-Item Env:NEA_DATA_DIR, Env:NEA_BENCH, Env:NEA_BENCH_PIPE -ErrorAction SilentlyContinue
    for ($i = 0; $i -lt 10; $i++) { try { Remove-Item -Recurse -Force -LiteralPath $run.Dir -ErrorAction Stop; break } catch { Start-Sleep -Milliseconds 500 } }
}

# ---------- Nea ----------
Add-Sample 'none' 'baseline' { @() }

if (-not $NoNea) {
# The filter lists, one time, as tools\measure.ps1 does.
$listsDir = ''
$ownLists = $false
if ($ShieldCache) {
    if (-not (Test-Path (Join-Path $ShieldCache 'updated'))) { throw "no filter lists in $ShieldCache" }
    $listsDir = $ShieldCache
} else {
$prep = Start-Nea ''
try {
    $tab = (Invoke-Nea open @{ url = 'about:blank' }).tab
    Invoke-Nea wait @{ tab = $tab; timeout_ms = 20000 } -NoThrow | Out-Null
    $stamp = Join-Path $prep.Dir 'shield\updated'
    $deadline = (Get-Date).AddSeconds(240)
    while (-not (Test-Path $stamp) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    if (Test-Path $stamp) {
        $listsDir = New-TempDir 'nea-sysmem-shield'
        $ownLists = $true
        Get-ChildItem -LiteralPath (Join-Path $prep.Dir 'shield') -File | Where-Object { $_.Extension -ne '.tmp' } | Copy-Item -Destination $listsDir
    }
} finally { Stop-Nea $prep }
if (-not $listsDir) { throw 'filter lists not downloaded in 240 s: a run with the built-in list only measures other pages' }
}

Start-Sleep -Seconds 5
Add-Sample 'none' 'baseline-2' { @() }

$run = Start-Nea $listsDir
try {
    $neaPid = [uint32]$run.Process.Id
    $late = 0
    foreach ($url in $twenty) {
        $tab = (Invoke-Nea open @{ url = $url }).tab
        $reply = Invoke-Nea wait @{ tab = $tab; timeout_ms = 45000 } -NoThrow
        if (-not $reply.ok) { $late++ }
    }
    Write-Host "Nea: 20 tabs open, $late late"
    Start-Sleep -Seconds 10
    Add-Sample 'Nea' 'open' { @($neaPid) } $neaPid
    Add-Rest 'Nea' { @($neaPid) } $neaPid
    # The first request after the rest: it counts as use, so it comes last.
    $state = Invoke-Nea state
    $live = @($state.tabs | Group-Object { $_.live } | ForEach-Object { "$($_.Name)=$($_.Count)" }) -join ' '
    Write-Host "Nea tabs: $live"
    Add-Sample 'Nea' 'after-state-request' { @($neaPid) } $neaPid
} finally { Stop-Nea $run }
if ($ownLists) { Remove-Item -Recurse -Force -LiteralPath $listsDir -ErrorAction SilentlyContinue }
Start-Sleep -Seconds 15
Add-Sample 'none' 'after-nea-closed' { @() }
}

# ---------- Edge, Chrome and Brave ----------
foreach ($other in @(
        @{ Name = 'Edge'; Wanted = $Edge; Path = 'Microsoft\Edge\Application\msedge.exe' },
        @{ Name = 'Chrome'; Wanted = $Chrome; Path = 'Google\Chrome\Application\chrome.exe' },
        @{ Name = 'Brave'; Wanted = $Brave; Path = 'BraveSoftware\Brave-Browser\Application\brave.exe' })) {
    if (-not $other.Wanted) { continue }
    $name = $other.Name
    $otherExe = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, $env:LOCALAPPDATA) | Where-Object { $_ } | ForEach-Object { Join-Path $_ $other.Path } | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $otherExe) { Write-Host "$name is not installed"; continue }
    $image = Split-Path -Leaf $otherExe
    $profileDir = New-TempDir "nea-sysmem-$($name.ToLower())"
    $roots = { @(Get-CimInstance Win32_Process -Filter "Name='$image'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($profileDir) } | ForEach-Object { [uint32]$_.ProcessId }) }
    $browserArgs = @("--user-data-dir=`"$profileDir`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--new-window') + $twenty
    Start-Process -FilePath $otherExe -ArgumentList $browserArgs | Out-Null
    try {
        Start-Sleep -Seconds 55
        Add-Sample $name 'open' $roots
        Add-Rest $name $roots
    } finally {
        for ($i = 0; $i -lt 3; $i++) {
            & $roots | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
            Start-Sleep -Milliseconds 700
        }
        for ($i = 0; $i -lt 10; $i++) { try { Remove-Item -Recurse -Force -LiteralPath $profileDir -ErrorAction Stop; break } catch { Start-Sleep -Milliseconds 500 } }
    }
    Start-Sleep -Seconds 15
    Add-Sample 'none' "after-$($name.ToLower())-closed" { @() }
}
Write-Host 'done'
