# Waits until the computer is quiet enough to measure, then exits with 0.
# It exits with 1 when -TimeoutMin passes first. It only reads counters: it
# never stops the program of someone else.
#
# Quiet, for -HoldSec in a row: the processor under -MaxCpu, no input for
# -IdleSec, at least -MinFreeGB of RAM available, and no compiler at work
# (a build has pauses in which the processor looks free). A compiler that uses
# no processor time does not count: a dev server keeps an idle esbuild for days.
#
#   powershell -File tools\wait-quiet.ps1; if ($?) { <measure> }
#   powershell -File tools\wait-quiet.ps1 -Once    the state now, as JSON
param(
    [double]$MaxCpu = 15,
    [int]$IdleSec = 300,
    [double]$MinFreeGB = 10,
    [int]$HoldSec = 120,
    [int]$TimeoutMin = 480,
    [switch]$Once
)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class QuietInput {
    [StructLayout(LayoutKind.Sequential)] struct Info { public uint Size; public uint Time; }
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref Info i);
    public static uint IdleSeconds() {
        var i = new Info(); i.Size = 8; GetLastInputInfo(ref i);
        return unchecked((uint)Environment.TickCount - i.Time) / 1000;
    }
}
'@
$ErrorActionPreference = 'Stop'
$compilers = 'cargo', 'rustc', 'link', 'cl', 'tsc', 'esbuild'

function Get-CompilerTime {
    $time = @{}
    foreach ($p in @(Get-Process -Name $compilers -ErrorAction SilentlyContinue)) {
        try { $time[$p.Id] = @($p.ProcessName, $p.TotalProcessorTime.TotalMilliseconds) } catch { }
    }
    $time
}

function Get-State {
    $before = Get-CompilerTime
    # The performance classes have the same names in every Windows language.
    $cpu = 1..5 | ForEach-Object {
        (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
        Start-Sleep -Milliseconds 800
    } | Measure-Object -Average
    $free = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
    $after = Get-CompilerTime
    # A compiler that started during the sample is at work too.
    $build = @($after.Keys | Where-Object {
        -not $before.ContainsKey($_) -or $after[$_][1] - $before[$_][1] -gt 50
    } | ForEach-Object { $after[$_][0] } | Sort-Object -Unique)
    $idle = [QuietInput]::IdleSeconds()
    $why = @()
    if ($cpu.Average -gt $MaxCpu) { $why += 'cpu' }
    if ($idle -lt $IdleSec) { $why += 'input' }
    if ($free -lt $MinFreeGB) { $why += 'ram' }
    if ($build.Count) { $why += 'build' }
    [pscustomobject]@{
        time = Get-Date -Format HH:mm:ss; cpu = [math]::Round($cpu.Average, 1); idle_s = $idle
        free_gb = [math]::Round($free, 1); builds = $build; blocked_by = $why
    }
}

if ($Once) { Get-State | ConvertTo-Json -Compress; exit 0 }
$deadline = (Get-Date).AddMinutes($TimeoutMin)
$since = $null
$last = $null
while ((Get-Date) -lt $deadline) {
    # Windows can refuse the counters when it has no memory: that is not quiet.
    try { $state = Get-State } catch { $since = $null; Start-Sleep -Seconds 30; continue }
    $key = $state.blocked_by -join ','
    if ($key -ne $last) { $state | ConvertTo-Json -Compress; $last = $key }
    if ($state.blocked_by.Count) { $since = $null }
    elseif (-not $since) { $since = Get-Date }
    elseif (((Get-Date) - $since).TotalSeconds -ge $HoldSec) { exit 0 }
    Start-Sleep -Seconds 10
}
exit 1
