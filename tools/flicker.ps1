<#
.SYNOPSIS
  Changes tabs as a person does and says, frame by frame, what the screen
  showed: the old page, the picture, the live page, or an error (black,
  white, empty, a wrong page, two pages at once, the old page again).

.DESCRIPTION
  One command, one exe, one JSON file. The program is examples/flicker; this
  script builds it when it is missing and gives it the arguments.

  It starts Nea with a new temporary data folder and drives it through the
  test pipe. The frames come from the compositor (DXGI desktop duplication),
  so they are what a person sees; PrintWindow asks a window to draw again and
  hides these errors. The window of Nea stays over the other windows while the
  test runs, and nothing must cover it. The test does not use the mouse or
  the keyboard, except with -RealInput.

  Exit code: 0 no error. 1 a bad frame or a page that did not come alive.
  2 wrong arguments. 3 the screen could not be read (locked, or covered).

  Cases: two_dark, dark_light, hovered, burst, quick, away_35s, away_5min
  (-Long), loading, close, discarded, fresh, minimize, maximize, resize, split,
  panel, start. docs/design.md, "Test of the tab change", tells what each one
  does and what the columns mean.

.EXAMPLE
  tools\flicker.ps1 -Exe target\release\nea.exe -Out C:\Temp\flicker.json

.EXAMPLE
  tools\flicker.ps1 -Exe C:\old\nea.exe -Cases two_dark,split -Changes 100 -Keep C:\Temp\bad

.EXAMPLE
  # Real pages. No counters there: a frame is compared with how the page looked.
  tools\flicker.ps1 -Exe nea.exe -Sites https://github.com/rust-lang/rust,https://www.youtube.com/

.EXAMPLE
  # Real clicks and keys: only when nobody uses the computer.
  tools\flicker.ps1 -Exe nea.exe -RealInput -Long
#>
param(
    [string]$Exe,
    [string]$Out,
    [string[]]$Cases = @(),
    [int]$Changes = 40,
    [string]$Keep,
    [string[]]$Sites = @(),
    [switch]$Long,
    [switch]$RealInput,
    # Builds the test again, also when it is there.
    [switch]$Build
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $root 'target\release\nea.exe' }
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$test = Join-Path $target 'release\examples\flicker.exe'
if ($Build -or -not (Test-Path -LiteralPath $test)) {
    & cargo build --release --example flicker --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'the test did not build' }
}
$with = @('--exe', $Exe, '--changes', "$Changes")
if ($Out) { $with += @('--out', $Out) }
if ($Cases.Count) { $with += @('--cases', ($Cases -join ',')) }
if ($Sites.Count) { $with += @('--sites', ($Sites -join ',')) }
if ($Keep) { $with += @('--keep', $Keep) }
if ($Long) { $with += '--long' }
if ($RealInput) { $with += '--real-input' }
& $test @with
exit $LASTEXITCODE
