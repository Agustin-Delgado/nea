<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/nea-dark.svg">
    <img src="assets/logo/nea.svg" width="96" height="96" alt="Nea logo: a white feather on a graphite square">
  </picture>
</p>

<h1 align="center">Nea</h1>

<p align="center">Nea is a Windows browser that uses little memory. It has one tab strip, one field and the page.</p>

<p align="center">
  <a href="https://github.com/Agustin-Delgado/nea/actions/workflows/ci.yml"><img src="https://github.com/Agustin-Delgado/nea/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Agustin-Delgado/nea/actions/workflows/release.yml"><img src="https://github.com/Agustin-Delgado/nea/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="https://github.com/Agustin-Delgado/nea/releases/latest"><img src="https://img.shields.io/github/v/release/Agustin-Delgado/nea" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4" alt="Windows 10 and 11">
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/showcase/01-tabs-top-dark.png">
  <img src="docs/showcase/01-tabs-top-light.png" alt="Nea with the tab strip on top and a page open">
</picture>

Nea has one slim toolbar (back, forward, reload and the address), no start
page, no accounts and no telemetry of its own. You use one field for
addresses and searches. Nea is written in Rust. Its native Win32 interface is
drawn with Direct2D. It uses the WebView2 engine that Windows already
includes. That engine is a Microsoft component: see [Privacy](#privacy).

## Why Nea uses little memory

The program itself uses a few MB. A tab that you leave goes to sleep in
seconds: its scripts and timers stop. Then Nea takes the pages of that tab
out of the working set of its process. These pages are not freed. Windows
keeps them in a compressed store in RAM, or writes them to the page file,
and the commit of the tab stays. The tab is not closed, so it comes back as
it was, with no load. At startup, Nea creates only the view of the active
tab. The [comparison](#comparison) gives the working set and the memory
that the system really gives up.

## Comparison

| | Nea | Edge | Chrome | Brave |
|---|---:|---:|---:|---:|
| **Memory (private working set)** | | | | |
| One blank tab | 119 MB | 165 MB | 245 MB | 200 MB |
| 20 heavy sites, open | 107 MB ⁷ | 2620 MB | 2893 MB | 2654 MB |
| 20 heavy sites, 5 min with no input | 23 MB ⁹ | 2726 MB | 3241 MB | 2519 MB |
| 20 light pages, open | 60 MB | 403 MB | 435 MB | 448 MB |
| 20 light pages, 5 min with no input | 16 MB | 417 MB | 461 MB | 462 MB |
| **Other memory measures (20 heavy sites, 5 min with no input)** | | | | |
| Commit of the process tree (private bytes) | 2462–2563 MB | 3134–3143 MB | not measured | not measured |
| Memory taken from the system | 653–757 MB | 2717–3315 MB | not measured | not measured |
| **Speed ⁸** | | | | |
| Start to the first paint | 847 ms | 857 ms | 984 ms | 978 ms |
| CPU at rest, 10 sites open (% of one core) | 3.7 | 32.2 | 7.8 | 12.5 |
| Speedometer 3.1 (more is better) | 17.0 | 16.3 | 16.6 | 15.6 |
| JetStream 2.2 (more is better) | 201.7 | 204.9 | 202.3 | 207.6 |
| MotionMark 1.3.2 (more is better) | 1366 | 1225 | 1615 | 1487 |
| **Size** | | | | |
| Installed size | 4.2 MB ¹ | 1177 MB | 527 MB | 1104 MB |
| **Features** | | | | |
| Engine | WebView2 (Chromium) | Chromium | Chromium | Chromium |
| Blocks ads by default | Yes | No ² | No | Yes |
| Extensions from the Chrome Web Store | Partly ³ | Yes | Yes | Yes |
| Accounts and sync | No | Yes | Yes | Yes |
| Telemetry on by default | None from Nea ⁶ | Yes | Yes | Yes ⁴ |
| Built-in AI assistant | No | Yes (Copilot) | Yes (Gemini) | Yes (Leo) |
| Open source | Yes (MIT) | No | Partly ⁵ | Yes (MPL 2.0) |

Each browser opened the same pages with a new profile, with nothing forced,
on the full process tree. "Heavy sites" are 10 real sites, each two times:
Wikipedia, GitHub, MDN, YouTube, Reddit, Infobae, La Nación, Amazon, Stack
Overflow and NYTimes. All the memory figures were measured on one day,
2026-12-08. The speed is of 2026-12-10, 12-29 and 12-31 (note 8), and the
installed size of Nea has its own bullet.

- **The two figures of Nea with heavy sites are not repeated now.** No
  version of Nea gives 107 and 23 MB today, not even the one that gave them.
  On 2026-12-31, with the same sites, the medians were 337 MB open and 65 MB
  at rest for 0.1.49 (6 runs), 347 and 93 MB for 0.1.48 (5 runs), and 334 and
  85 MB for 0.1.46 (4 runs). The other browsers were not measured again that
  day. Most of the difference is the page on screen. See
  [History by version](#history-by-version) and
  [the runs](docs/memory.md#2026-12-31-release-0149).

- **Private working set** (first group): the pages of the process tree that
  are in RAM and private to a process. The trims of Nea act on this counter
  directly (they empty the working set of the engine processes), so it is
  the figure most favorable to Nea. The trimmed pages are not freed: see
  [Why Nea uses little memory](#why-nea-uses-little-memory).
- **Commit and memory taken from the system** (second group, 2026-12-08,
  two runs on a quiet machine; the ranges are the two runs). Commit is the
  private bytes of the process tree, as the mean of the samples from 2 to
  5 min: memory that the system promised, which counts against RAM plus the
  page file. "Taken from the system" is the rise of available memory when
  the browser closes after the 5 min. At rest, Edge takes 3.6 to 5.1 times
  what Nea takes (about 4 times; two runs). Just after the pages open, it
  takes 2.3 times: Nea takes 1214 to 1324 MB and Edge 2810 to 3011 MB. The
  tree of Nea has 18 to 22 % less commit than that of Edge (mean of the
  samples from 2 to 5 min), and 22 to 27 % less at the sample at 5 min. The
  commit counter of the whole system shows no clear difference: when the
  browser opens, the two runs gave 1 % less for Nea in one and 7 % more in
  the other. About 0.5 GB of the memory that Nea takes is the compressed
  store that holds its trimmed pages (480 and 577 MB when the tabs open).
  The tool measures only Edge with these counters, so Chrome and Brave have
  no figure for them.
- **Rest is a snapshot.** The trims at rest come each 60 s, so the figure
  depends on the moment of the sample. In the runs of 2026-12-08, the working
  set of Nea was 19.6 to 39.7 MB in the 3 runs of the table and in the 8
  samples from 2 min on of the two runs of the second group. On 2026-12-01,
  with the light pages and no input, Nea gave 2 to 38 MB from one run to the
  next.
- **Runs.** One blank tab: the median of 3 runs for each browser, each the
  median of 3 samples (Nea 118.6, 118.9 and 118.7 MB; Edge 164.8, 161.9 and
  166.9; Chrome 244.6, 242.6 and 244.8; Brave 199.5, 199.5 and 202.1). The
  other rows are the median of 31 samples taken 2 s apart, in one run, except
  Nea with the heavy sites (3 runs: open 181.9, 102.9 and 107.4 MB; at rest
  21.2, 39.7 and 23.3 MB; the median is in the table). Thus the Edge,
  Chrome and Brave cells of those rows, and the light pages of Nea, are one
  run, and their spread from run to run was not measured. The figures are
  rounded to the nearest MB.
- **Machine and versions.** Windows 11 Pro (10.0.26200) with 32 GB of RAM
  and a Ryzen 5 2600. Edge 158.0.4370.61, Chrome 158.0.8127.108, Brave
  158.1.100.62 and the WebView2 runtime 158.0.4370.61. The Nea of the table
  is the development build of 2026-12-08 after release 0.1.45 (`nea.exe` of
  3,781,120 bytes). Release 0.1.46 is that code plus two later changes of
  the memory policy at Low pressure (the park before the suspend also runs
  at Low). The scenarios of the table do not reach them: they have no
  memory pressure. A check of 0.1.46 on 2026-12-09, Nea alone, built from
  the release tag, gave 118.9 MB for one blank tab, 133.1 MB open and
  32.5 MB at rest for 20 heavy sites, and 59.7 MB open and 14.4 MB at rest
  for 20 light pages. Each figure is inside the spread of 2026-12-08 where
  that spread exists (the light pages had one run): see
  [the check of 0.1.46](docs/memory.md#2026-12-09-release-0146-nea-alone).
  The real sites change from day to day, so compare only figures of one
  day. No machine with less RAM was measured: see
  [Machines with little RAM](docs/memory.md#machines-with-little-ram).
- **Blocker.** Nea blocks ads by default, and Edge and Chrome do not. This
  lowers the "open" figures of Nea: with the blocker off, an earlier version
  had 735 MB open, against 416 MB with it on (2026-11-27).
- **Installed size.** The sum of the sizes of all program files of the
  current version, with no user data, in MB of 1,048,576 bytes. Edge, Chrome
  and Brave were measured on 2026-12-08: Edge 158.0.4370.61, Chrome
  158.0.8127.108 and Brave 158.1.100.62. Nea is `nea.exe` of release 0.1.49
  as published (4,375,040 bytes, read on 2026-12-31 from the release, not
  downloaded). An older Edge version folder that Edge keeps for a time is not
  counted.
- **Coming back.** A tab that comes back from sleep answers a script in the
  page after a median of 132 ms (10 tabs, maximum 198 ms, 2026-12-07), with
  no load. The trimmed pages were still in RAM: a return from the page file
  on a slow disk was not measured.

1. `nea.exe` only (4,375,040 bytes, release 0.1.49 as published). Nea needs
   the WebView2 Runtime (1152 MB on disk), and Windows 11 includes it. On a
   PC with Edge, the files of the runtime and of Edge of the same version are
   hard links to the same data. So the runtime adds almost no disk space of
   its own there: Edge and the runtime together take 969 MB.
2. Edge blocks trackers, not ads.
3. Some extension APIs are not available: see
   [docs/extensions.md](docs/extensions.md).
4. Brave sends private product analytics (P3A) by default.
5. Chromium is open source. Chrome adds closed parts.
6. Nea sends no telemetry. The WebView2 runtime that Nea uses is a Microsoft
   component: it follows the Windows diagnostic data setting, and it can
   send crash reports and SmartScreen requests to Microsoft. Read
   [Privacy](#privacy).
7. The figure is the median of 31 samples from 10 to 70 s after the last
   page loaded, and the median of 3 runs (181.9, 102.9 and 107.4 MB). One
   sample taken in the first 25 s or so after the last load can read from
   about 150 MB to about 1,600 MB: the tabs that just loaded stay awake
   until the next sleep tick (each 15 s). The 218 MB that this row had for
   version 0.1.33 (2026-12-01) was not reproduced, and its cause is not
   known.
8. `tools/compare.py`. The scores are of 2026-12-10, with a development build
   of Nea between 0.1.47 and 0.1.48. Start: 2026-12-31, with 0.1.49, the
   median of 4 rounds of 7 starts for each browser, in turns (Nea and Edge
   are equal inside the spread). On a computer with an AMD graphics card,
   Nea up to 0.1.48 can start much later: see
   [docs/benchmarks.md](docs/benchmarks.md#start-with-an-amd-graphics-card).
   CPU at rest: 2026-12-29, a build after 0.1.48, the median of
   3 rounds of 120 s (Nea 3.5, 3.7 and 5.8; Edge 35.0, 31.1 and 32.2; Chrome
   6.5, 7.8 and 8.2; Brave 12.5, 11.6 and 16.7). The figures before that day
   did not count the processes that start in those 120 s, and they took away
   the time of the ones that end. That made a browser that starts and ends
   many processes look better than it is. The three scores are one run each,
   so a small difference between two browsers says nothing.
9. One sample, near the lowest point of a cycle: at rest, Nea empties the
   memory of its processes again and again, and it grows between two times.
   Later samples of one build went from 5 to 165 MB. Read it as the best
   moment, not as the usual one.

The runs, the method and the limits are in
[docs/memory.md](docs/memory.md#results). The tables of the same day are in
[docs/memory.md](docs/memory.md#2026-12-08-the-same-day-comparison-of-four-browsers),
the tables of 2026-12-07 are in
[docs/memory.md](docs/memory.md#2026-12-07-three-measures-of-memory), and
`tools/system-memory.ps1` repeats the second group. The older single-page
scenarios are in [docs/benchmarks.md](docs/benchmarks.md): they are from
2026-11-20, with another build, and they are not the source of the figures
above.

## History by version

How each measure moved from release to release. An empty cell was not
measured: no figure is an estimate. Real sites and the load of the computer
change from day to day, so compare only the rows of one day: a difference
between two days is not always a difference between two versions. The runs
are in [docs/memory.md](docs/memory.md#by-version), and the data is in
[docs/performance-history.json](docs/performance-history.json).

<!-- history:start (tools/performance_history.py writes this part) -->

**Memory** (private working set in MB, less is better)

| Version | Measured on | One blank tab | 20 heavy sites, open | 20 heavy sites, 5 min idle | 20 light pages, open | 20 light pages, 5 min idle | Commit ᵃ | Taken from the system ᵃ |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 0.1.9 | 2026-11-27 |  | 1025 | 442 | 225 | 151 |  |  |
| 0.1.16 [1] | 2026-11-27 | 109 | 416 | 47 | 192 | 20 |  |  |
| 0.1.16 | 2026-12-01 |  | 1020 | 58 | 215 | 6.2 |  |  |
| 0.1.32 | 2026-12-01 |  | 632 | 38 | 209 | 5.6 |  |  |
| 0.1.32 | 2026-12-01, later |  | 396 | 44 | 202 | 18 |  |  |
| 0.1.33 | 2026-12-01, later |  | 218 | 31 | 53 | 20 |  |  |
| 0.1.45+ [2] | 2026-12-08 | 119 | 107 | 23 | 60 | 16 | 2513 | 705 |
| 0.1.46 | 2026-12-09 | 119 | 133 | 33 | 60 | 14 |  |  |
| 0.1.47+ [3] | 2026-12-11 |  | 459 | 190 |  |  |  |  |
| 0.1.47 [4] | 2026-12-12 | 123 |  |  | 81 | 14 |  |  |
| 0.1.48 [4] | 2026-12-12 | 119 |  |  | 70 | 15 |  |  |
| 0.1.46 | 2026-12-31 | 118 | 334 | 85 | 48 | 16 |  |  |
| 0.1.48 [5] | 2026-12-31 |  | 347 | 93 |  |  |  |  |
| 0.1.49 [6] | 2026-12-31 | 120 | 337 | 65 | 49 | 6.1 |  |  |

**Speed**

| Version | Measured on | Start (ms) ↓ | CPU at rest (% of one core) ↓ | Speedometer 3.1 ↑ | JetStream 2.2 ↑ | MotionMark 1.3.2 ↑ |
|---|---|---:|---:|---:|---:|---:|
| 0.1.47+ [3] | 2026-12-11 | 922 | 3.5 | 17.0 | 201.7 | 1366 |
| 0.1.47 [4] | 2026-12-12 | 929 |  | 17.0 |  |  |
| 0.1.48 [4] | 2026-12-12 | 941 |  | 16.6 |  |  |
| 0.1.48 [5] | 2026-12-31 | 1245 | 3.5 | 18.5 | 212.8 | 2974 |
| 0.1.49 [6] | 2026-12-31 | 847 | 2.4 | 18.4 | 213.5 | 3004 |

ᵃ 20 heavy sites, 5 min with no input, in MB.

1. The build that became 0.1.16. The blank tab is of 2026-11-28.
2. Development build after 0.1.45: 0.1.46 without its last two changes. The commit is the middle of two runs (2462 and 2563 MB), and so is the memory taken from the system (653 and 757 MB).
3. Development builds between 0.1.47 and 0.1.48, on a busier computer (5 to 9 GB of RAM available, 14 GB on 2026-12-08). The start and the scores are of 2026-12-10. One run for each score. The CPU at rest did not count the processes that start or end during the measure.
4. The start is the mean of two medians of 7 starts, and the score is the mean of two runs.
5. Runs in turns on one day. With an AMD graphics card, the start of 0.1.48 depends on the entries that the driver left behind (docs/benchmarks.md).
6. Medians of 3 to 6 runs. Most of the runs used the build just before its last change, which is only of the start (docs/memory.md).

<details>
<summary><b>Installed size of each release</b></summary>

| Version | Date | `nea.exe` (MB) | Change (KB) |
|---|---|---:|---:|
| 0.1.0 | 2026-11-21 | 2.27 |  |
| 0.1.1 | 2026-11-21 | 2.40 | +136 |
| 0.1.2 | 2026-11-21 | 2.45 | +54 |
| 0.1.3 | 2026-11-22 | 2.49 | +44 |
| 0.1.4 | 2026-11-22 | 2.51 | +16 |
| 0.1.5 | 2026-11-22 | 2.52 | +12 |
| 0.1.6 | 2026-11-22 | 2.53 | +8 |
| 0.1.7 | 2026-11-23 | 2.59 | +64 |
| 0.1.8 | 2026-11-23 | 2.61 | +18 |
| 0.1.9 | 2026-11-24 | 2.70 | +94 |
| 0.1.10 | 2026-11-24 | 2.71 | +6 |
| 0.1.11 | 2026-11-24 | 2.71 | +4 |
| 0.1.12 | 2026-11-25 | 2.71 | +0 |
| 0.1.13 | 2026-11-25 | 2.83 | +124 |
| 0.1.14 | 2026-11-25 | 2.83 | +0 |
| 0.1.15 | 2026-11-25 | 2.93 | +102 |
| 0.1.16 | 2026-11-28 | 3.02 | +94 |
| 0.1.17 | 2026-11-28 | 3.04 | +16 |
| 0.1.18 | 2026-11-28 | 3.04 | +5 |
| 0.1.19 | 2026-11-28 | 3.07 | +22 |
| 0.1.20 | 2026-11-28 | 3.07 | +4 |
| 0.1.21 | 2026-11-28 | 3.08 | +8 |
| 0.1.22 | 2026-11-29 | 3.08 | +2 |
| 0.1.23 | 2026-11-29 | 3.17 | +89 |
| 0.1.24 | 2026-11-30 | 3.17 | +8 |
| 0.1.25 | 2026-11-30 | 3.18 | +3 |
| 0.1.26 | 2026-11-30 | 3.19 | +18 |
| 0.1.27 | 2026-11-30 | 3.20 | +6 |
| 0.1.28 | 2026-11-30 | 3.20 | +4 |
| 0.1.29 | 2026-12-01 | 3.22 | +16 |
| 0.1.30 | 2026-12-01 | 3.22 | +1 |
| 0.1.31 | 2026-12-01 | 3.26 | +38 |
| 0.1.32 | 2026-12-01 | 3.28 | +22 |
| 0.1.33 | 2026-12-01 | 3.28 | +0 |
| 0.1.34 | 2026-12-02 | 3.28 | +5 |
| 0.1.35 | 2026-12-02 | 3.31 | +29 |
| 0.1.36 | 2026-12-02 | 3.31 | +0 |
| 0.1.37 | 2026-12-02 | 3.31 | +0 |
| 0.1.38 | 2026-12-04 | 3.32 | +10 |
| 0.1.39 | 2026-12-04 | 3.32 | +0 |
| 0.1.40 | 2026-12-04 | not published |  |
| 0.1.41 | 2026-12-05 | 3.35 | +32 |
| 0.1.42 | 2026-12-05 | 3.35 | +1 |
| 0.1.43 | 2026-12-05 | 3.35 | +0 |
| 0.1.44 | 2026-12-05 | 3.36 | +2 |
| 0.1.45 | 2026-12-05 | 3.36 | +5 |
| 0.1.46 | 2026-12-09 | 3.61 | +252 |
| 0.1.47 | 2026-12-10 | 3.61 | +6 |
| 0.1.48 | 2026-12-12 | 3.63 | +18 |
| 0.1.49 | 2026-12-31 | 4.17 | +554 |

</details>

<!-- history:end -->

## Features

- **One field** for addresses and searches, with suggestions from the local
  history. Nea sends nothing until you press Enter.
- **Tab strip on top or on the side.** You can hide it, or make the column
  narrow with only the icons (Ctrl+Alt+S). It has pinned tabs, colored groups
  and a search for tabs by name.
- **Split view**: two pages side by side.
- **Private tabs** with their own InPrivate profile.
- **Reader mode**, **floating video** and **hide element** for each site.
- **Passwords** in Windows Credential Manager. You can import them from
  Chrome, Edge, Brave, Vivaldi, Opera, Arc or a CSV file. Nea cannot read
  passwords under Chrome's app-bound encryption: it tells you, and you export
  a CSV from that browser.
- **Bookmarks, history and downloads** in panels that open from the field.
- **Default browser.** Settings → General → **Make Nea the default…** opens
  the page in Windows Settings where you select Nea. Links from other apps
  then open in a new tab.
- **Chrome extensions** from the Web Store, with
  [known limitations](docs/extensions.md).
- **Light, dark or system theme.** The animations obey the Windows setting.
- **Signed updates** with an Ed25519 signature. Nea checks every 4 hours
  and shows **Update** when a new version is ready. Settings → About →
  **Check now** checks at once.

The status of each feature and the screenshots are in
[docs/features.md](docs/features.md). The [showcase](docs/showcase/README.md)
has 28 scenes of the main features (47 screenshots, most of them in light and
in dark) and a video. Some features have no screenshot there, for example
spaces, profiles and notifications.

## Install

Requirements: Windows 10 or 11 (x64) and the
[WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/).
Windows 11 and almost all updated Windows 10 installations include it.

1. Download `nea.exe` from the
   [latest release](https://github.com/Agustin-Delgado/nea/releases/latest).
2. Run it.

Nea runs from where it is, as a portable app. Your data goes to
`%APPDATA%\Nea`. A portable `nea.exe` writes to the registry, for the current
user only, in two cases: when you select **Make Nea the default…** (it adds
Nea to the list of browsers in Windows), and when a site shows its first
notification (it adds the name and icon of Nea's notifications).

To install Nea for the current user, download `Nea-<version>-setup.exe`
instead and run it, or run `nea.exe --install`. The installer copies Nea to
`%LOCALAPPDATA%\Programs\Nea` and adds a Start menu shortcut, an entry in
Settings → Apps and Nea in the list of browsers in Windows. It does not need
administrator rights. Use the entry in Settings → Apps to uninstall Nea.

**SmartScreen warning.** The files are not signed with a code signing
certificate. When you run them for the first time, Windows can show "Windows
protected your PC". Select **More info**, then **Run anyway**. To make sure
that the file is the published one, compare its SHA-256 hash with
`SHA256SUMS.txt` in the release:

```powershell
Get-FileHash .\nea.exe -Algorithm SHA256
```

Nea checks for updates soon after it starts and then every 4 hours. It keeps
an update only if the Ed25519 signature of the update is correct. When an
update is ready, a small **Update** button shows next to the gear. Click it
(or select **Restart to update** in the menu of the tab strip) to restart
Nea. Nea saves your tabs, starts the new version and opens your tabs again.
If you do not click it, Nea installs the update at the next start.

### Build from the source code

You need the Visual Studio build tools (MSVC) with the Windows SDK, and
[rustup](https://rustup.rs). `rust-toolchain.toml` selects the Rust version.

```powershell
git clone https://github.com/Agustin-Delgado/nea.git
cd nea
cargo build --release
.\target\release\nea.exe
```

If you have access to the tests, clone with `--recurse-submodules`. The
tests are in a private repository. For a pull request from a branch of this
repository, CI runs them. A pull request from a fork has no access to them:
CI checks only the format, the lints and the build, and the maintainer runs
the tests before the merge (see [CONTRIBUTING.md](CONTRIBUTING.md#tests)).
[docs/building.md](docs/building.md) explains the build, the tests and the
release.

## Shortcuts

| Action | Shortcut |
|---|---|
| Field | Ctrl+L |
| Switch to tab by name | Ctrl+K |
| New tab / close tab / reopen closed tab | Ctrl+T / Ctrl+W / Ctrl+Shift+T |
| New private tab | Ctrl+Shift+N |
| Tab strip on top or on the side / hide tabs | Ctrl+Shift+S / Ctrl+S |
| Side tabs: icons only / with titles | Ctrl+Alt+S |
| Find in page | Ctrl+F |
| Reader mode | Ctrl+Shift+R |
| Split view | Ctrl+Alt+N |
| Bookmarks / history / downloads | Ctrl+Shift+O / Ctrl+Y / Ctrl+Shift+J |
| Settings | Ctrl+, |

You can change all shortcuts in Settings. The full list is in
[docs/shortcuts.md](docs/shortcuts.md).

## Privacy

Nea has no accounts, no sync, no telemetry and no crash reporting of its own.
Nea itself contacts only these servers:

- `easylist.to` and `secure.fanboy.co.nz`: the filter lists, once a day. No
  setting turns this off.
- `github.com`: the update check, soon after Nea starts and then every 4
  hours. Settings → About → **Check for a new version every 4 hours** turns it
  off.
- `clients2.google.com`: only when you install an extension from the Chrome
  Web Store.

The engine makes all other requests: the pages that you open, their icons, and
what their scripts and your extensions ask for. The field sends nothing until
you press Enter.

The WebView2 runtime is a Microsoft component with its own services. It
follows the Windows diagnostic data setting, it can send crash reports of its
processes to Microsoft, and Microsoft Defender SmartScreen is on by default.
Nea does not turn these off. Microsoft describes them in
[Data and privacy in WebView2](https://learn.microsoft.com/microsoft-edge/webview2/concepts/data-privacy).

- **Ads and trackers:** Nea blocks them at the network level with EasyList and
  EasyPrivacy.
- **Trackers and third-party cookies:** Nea uses the balanced level of the
  engine's tracking prevention (the basic level when you turn the setting
  off).
- **Cookie banners:** Nea hides them before they appear. It uses the EasyList
  Cookie List.
- **Pop-ups:** Nea blocks pop-ups that nobody asked for and ad pop-ups.
  Sign-in pop-ups continue to work.

You can allow ads and pop-ups for one site from the tab menu.
[docs/privacy.md](docs/privacy.md) gives the details and the location of each
data file.

## Code signing policy

Nea is not signed with a code signing certificate yet. The SignPath
Foundation declined the application in November 2026 until the project is
better known, and invited a new application later. When a certificate
comes, these rules apply to it.

- Committers and reviewers: [Agustin-Delgado](https://github.com/Agustin-Delgado)
- Approvers: [Agustin-Delgado](https://github.com/Agustin-Delgado)

Only the files that the [Release workflow](.github/workflows/release.yml)
builds from this repository on GitHub-hosted runners get a signature. A
person approves each signing request. Each change from outside the team gets
a review before the merge.

Privacy: Nea itself sends no data about you or your browsing to the
project or to any analytics service. Its own network requests are the filter
lists, the update check and the extension download. The web engine makes the
other requests. [Privacy](#privacy) and [docs/privacy.md](docs/privacy.md)
give the details.

## Documentation

- [Features](docs/features.md): what Nea does, how it looks and what is verified.
- [Shortcuts](docs/shortcuts.md).
- [Privacy and data](docs/privacy.md).
- [Sign-in with Google](docs/sign-in.md): one sign-in for all sites, and what Nea cannot sync.
- [Build, install and publish](docs/building.md): `build.ps1`, script control,
  diagnostics and updates.
- [Memory benchmarks](docs/benchmarks.md).
- [Extensions](docs/extensions.md).
- [Design and motion](docs/design.md).
- [Showcase](docs/showcase/README.md): screenshots and video.

## Status

- **Code signing certificate.** Nea has none yet. Thus SmartScreen shows a
  warning when you open the installer or the program, and Microsoft Defender
  can quarantine it by mistake (see [Code signing policy](#code-signing-policy)).
- **winget.** The package `Nea.Browser` is in review in
  [microsoft/winget-pkgs#486029](https://github.com/microsoft/winget-pkgs/pull/486029).
  `packaging/winget/` holds the submitted manifest.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). To report a vulnerability, read
[SECURITY.md](SECURITY.md). Do not open a public issue.

## License

[MIT](LICENSE). The ideas come from the
[Search](https://github.com/driceroland/Search) browser by driceroland (MIT).
Search was a functional reference. Nea does not contain its code, its name or
its icon. The third-party components are in [NOTICE](NOTICE).
