# Features

## Appearance

Nea draws its interface with Direct2D and DirectWrite on Win32 windows. It
has no web interface and no Mica, because Mica tints the window with the
wallpaper color. Colors, type, corners, shadows and motion follow one design
system. The system uses neutral grays and an indigo for active items. No text
is heavier than medium. [design.md](design.md) has the table of all tokens.

These items move with measured curves and durations:

- The hover on tabs and buttons (150 ms).
- The card of the active tab, which slides to the selected tab.
- The neighbor tabs, which make space when a tab opens, closes or moves.
- The tab strip column, which comes back from the edge.
- The focus line of the split view.
- The field, the tab card, Settings and the password bar. They fade in and
  fade out.
- The toasts, with a spring curve.
- The checkboxes in Settings.

An interrupted animation continues from its current position. Animations do
not block input. At rest, Nea uses no timer and 0% CPU. If the Windows
animations are off, all items move to their final position immediately.

Nea has no title bar. The tab strip uses that space. The window buttons are
small versions of the Windows buttons: minimize, maximize and close. They are
at the right end of the caption row. Their glyphs are 8 px. They sit on a light
capsule with three 28 px segments. The Windows 11 buttons are 46 px.

The position of the window buttons depends on the tab strip:

- Tab strip on top: after the tabs, at the right end of their row.
- Tab strip on the side: at the right end of the toolbar, or of the column's
  top row without the toolbar.
- Tabs hidden: at the right of the window row.

The segment under the pointer becomes darker. The close segment becomes red.
When the window is inactive, the glyphs become dim. When the pointer is on
maximize, Windows shows its snap layouts.

**Back, Forward and Reload** are next to the window buttons. With the tab
strip on the side, they are at the right of the same row, as in Arc. They
apply to the active tab. An arrow with no destination is dim and does not
respond. Right-click an arrow, or hold it down, to open the tab history in
that direction. The menu shows up to 15 entries, the nearest first. Mouse
buttons 4 and 5 go back and forward on the tab strip. On the page, the page
handles them.

A reload keeps the page on screen until the new page draws, also when F5
is pressed many times. Two hard reloads (Ctrl+F5) in 3 s make the view of
the tab again: that is the recovery for a page that stays blank.

The gear opens Settings and is always visible:

- Tab strip on top: at the end of the tab strip, at the right of the
  extensions.
- Tab strip on the side: at the bottom of the column.
- Tabs hidden: at the end of the window row.

When the pointer is on the gear, the tooltip "Settings (Ctrl+,)" appears.

**Zoom.** Ctrl+wheel, Ctrl+= and Ctrl+- zoom the page. Nea keeps the
level for each site, as Chrome does: every page of that site opens at that
level, also after a restart. A private tab keeps its level only while it
is open. When the level of the active tab is not 100%, a small chip
shows the level, for example "125%". The chip is at the left of the
extensions button, on the row of the gear. It flashes at each change of the
level. Click the chip, or push Ctrl+0, to set the level back to 100%. At
100%, the chip is not shown. A tab that sleeps keeps its level for the next
view.

**New tab position.** A new tab (Ctrl+T, the + button) opens at the end of
the strip, as in Chrome. A link that opens in a new tab and a duplicate
open next to the tab they come from.

Each tab shows the icon of its site. A tab without an icon, or a private tab,
shows the initial of the site. When the pointer stops on a tab, a card
appears, as in Chrome. The card shows these items:

- The full title and the site.
- The state of the tab: asleep, suspended or always awake.
- A small preview of the page from the last time you saw it, if you turn it on.

Nea keeps the previews only in memory, with a limit of 3 MB for all tabs. A
sleeping tab keeps its preview. When the pointer moves to a different tab,
the card moves immediately. A click, a drag or the field closes the card. The
preview is off by default (since 0.1.27): a tab gets a picture only after you
leave it, so most cards had none. Turn it on in Settings → Tabs. Off, Nea
takes no pictures of the pages.

| | |
|---|---|
| ![Tab strip on top, light theme](showcase/01-tabs-top-light.png) | ![Tab strip on top, dark theme](showcase/01-tabs-top-dark.png) |
| ![Tab strip on the side, light theme](showcase/02-tabs-side-light.png) | ![Tab strip on the side, dark theme](showcase/02-tabs-side-dark.png) |
| ![The gear with its tooltip and the window buttons](showcase/04-settings-button-and-window-buttons-light.png) | ![The gear and the window buttons, dark theme](showcase/04-settings-button-and-window-buttons-dark.png) |
| ![The empty field](showcase/08-field-empty-light.png) | ![The field with suggestions, dark theme](showcase/09-field-autocomplete-dark.png) |
| ![Settings, light theme](showcase/16-settings-light.png) | ![Settings, dark theme](showcase/16-settings-dark.png) |
| ![Tabs hidden: only the window row](showcase/03-tabs-collapsed-light.png) | ![History, dark theme](showcase/13-history-panel-dark.png) |
| ![A tab card, light theme](showcase/06-tab-card-light.png) | ![A tab card, dark theme](showcase/06-tab-card-dark.png) |
| ![A tab group and its menu](showcase/28-tab-groups-light.png) | ![The tab menu](showcase/24-tab-menu-light.png) |

`tools/capture.ps1` and `tools/showcase.ps1` make the screenshots with
PrintWindow. They do not bring the window to the front. The screenshots do
not show the shadow and the border that Windows draws. `tools/frames.ps1`
records the intermediate frames of an animation, with the time of each frame.

The [showcase](showcase/README.md) has one screenshot for each feature and a
video.

![Card on hover, tab switch and tab reorder](showcase/animations.gif)

## Status of each feature

This table gives the status of each feature in this version. "Verified" means
that a test used the built program through the script control channel. The
table marks the items that this method cannot test.

| Feature | Status |
|---|---|
| One field for addresses and searches | Verified. Nea sends nothing until Enter. The live page's address is always on screen: a round pill in the toolbar, under the tabs of a top strip or over the column. A click on it opens the field. A click, Ctrl+L and Ctrl+T type in the pill itself; the setting "Toolbar with the address at the top" (Settings → General) turns the toolbar off: the field opens over the page, and the column holds its own field under its caption row. A test clicked both with the real mouse. |
| Site menu | Done, a person checks it. The icon at the left end of the address pill opens it: the host, whether the connection is secure, notifications (allow, block, ask), "Block ads and trackers", "Allow pop-ups", "Keep site awake", "Mute tab" and "Delete cookies and site data" (cookies, storage, cache and service workers of the origin; the page loads again). |
| Mute a tab | Done, a person checks it. "Mute tab" in the tab menu and in the site menu. The tab stays muted after it sleeps or its page crashes; not after a restart. |
| Suggestions from the local history | Verified (suggestions and inline completion). |
| Tab strip on top or on the side, collapsible column | Verified. Select it in Settings → Tabs → Position, in the right-click menu of the tab strip or the window, or with Ctrl+Shift+S. |
| Column with icons only | Verified: the layout (unit tests) and the switch with the shortcut (Ctrl+Alt+S). The column is 52 px wide and shows one icon for each tab: pinned tabs, tabs and bookmarks are all 36 px squares. The + is a 28 px square (the size of Back), centred in the column, 8 px under the last tab. The window's buttons, back, forward, reload and the gear go to a slim row over the column and the page. A group shows as a short bar of its color. A tab has no cross: close it with a middle click or Ctrl+W. The bookmarks bar does not show. |
| Pinned tabs | Verified. They stay across sessions. |
| Deferred restore | Verified. At startup, Nea creates only the view of the active tab and of its split pair. |
| Switch to tab by name | Verified (fuzzy search by title and address). |
| Sleep and discard of background tabs | Verified. Nea lowers their memory target after 20 s and suspends them (all but the last one at once, that one after the time in Settings). A suspended tab comes back as it was, with no load. Nea then empties the working set of the renderers that have only suspended pages. It discards a tab only when the system has almost no commit left, or after the time in Settings (off by default). Since 0.1.30 the time in Settings is 0 by default (an older 60 s, the old default, changes to 0 one time): a tab sleeps as soon as you leave it, and it also gives back its drawing in the GPU process. Thus Nea uses what the page on screen needs, and not more for each tab you visited. Measured with 11 tabs, visiting 10 one after the other: private RAM 214-306 MB for each page (505 MB on a heavy page), before 266-528 MB, more for each visit; commit 963-1137 MB, before 1026-1304 MB. The return to a tab shows its picture in the first frame (see Picture on return). Sites that notify are lowered and, when out of sight, their renderers are emptied with the suspended ones (measured with 7 tabs: private RAM 273 → 195 MB, CPU 1.6 → 1.3 s/min, and their pages keep running). Refer to [memory.md](memory.md). |
| Picture on return | Verified. When you leave a tab, Nea writes a picture of its page as you last saw it to disk (50-180 KB, no RAM). The view stays under the new page until the engine has the picture (one or two frames, at most 300 ms): a hidden view gives an empty picture. Nea also writes one when a page has been on screen for 1.5 s and 5.5 s, and when the pointer rests on another tab. Before 0.1.45 only these were written: after a scroll or a jump in the page (`#section`), the picture was old or missing, and the return showed an empty ground and a white page, or a page that moved when it replaced the picture. When you go back to a tab whose view has nothing drawn (a tab loaded at start that you did not open yet, or one whose surfaces the engine let go), the picture is on screen in the first frame, and the page replaces it when it draws (200-400 ms later). Before, the page area stayed empty for 280-350 ms. Not for private tabs. |
| Keep site awake | Verified. |
| Split view | Verified (pairs, persistence, private tabs). A person checks the drag of tabs and of the divider. |
| More windows | Verified (a tab moved to a new window, its file of tabs, and the window back after Nea opens again). Each window is a process; the history and the settings are merged between them. As in Chrome, a held tab is raised on its card and follows the pointer along the list (after 4 px; less is a click), the other tabs glide out of its way, and on release it glides to its place. Pulled out of the list (past the column, or below the strip), the tab floats under the pointer and stays faded in the list. Released on the outer quarters of the page it makes a split; anywhere else it opens in a new window, or goes to the Nea window under the pointer, at the place on its tab list. The only tab of a second window moves its window. Verified: the card and the new window (posted mouse messages). A person checks a drop on another window. |
| Spaces | Verified: swipe (to the next space, back, too short, past the first space, past the last space and back), switch with the shortcuts and Ctrl+K, move a tab, persistence, deferred restore and old session files. The swipe was sent as wheel messages: a person checks it on a real touchpad. A person checks the menus of a space and of a tab. |
| Profiles | Verified: separate folders and passwords for a second profile, its own process, the button and the title with two profiles, and nothing with one. The lock by script: no page shows while locked, the title, and the page back after the unlock. A person checks the menu, the Settings group, the desktop shortcut, the window that comes to the front, the Windows Hello and password prompts and the look of the lock screen. Read [Profiles](#profiles). |
| Tab groups | Verified: create, name, color, collapse, expand, persistence and split pairs in a group. Nea does not save private tabs. A test sent mouse messages to the Nea window to check the tab drag. A person checks the drag of the group label. |
| Reader mode | Verified (Readability). |
| Hide element for each site | Verified. You select the element with a click. Nea hides it before the page appears. A person checks the list of hidden elements (Ctrl+Shift+U), because it is a menu. |
| Floating video | Uses the Picture-in-Picture of the engine. Not verified in this pass, because it needs a page with video. |
| Ad and tracker blocking | Verified, with an exception for each site in the tab menu. It uses EasyList and EasyPrivacy. A small built-in list applies while they download. Read [privacy.md](privacy.md). |
| Links in a new tab | Verified with a probe of the engine (`tests/probes`): the page tells Nea of a middle click or a Ctrl+click on a link before the engine asks for the new window. Such a link opens in a tab behind the current one, as in Chrome; the next links from the same tab go after it, in the order of the clicks. Ctrl+Shift+click opens it in front. A person checks it in Nea. |
| Pop-ups | Verified with local pages. Nea blocks pop-ups that nobody asked for and ad pop-ups. You can allow pop-ups for one site from the tab menu. A pop-up opens as a tab that keeps its `window.opener`, and it can close itself. |
| Sign in to Google one time | Verified without an account: the session cookies stay after a restart, a discard and an engine restart. "Sign in with Google" pop-ups, the Google button and One Tap work with strict tracking prevention. No Chrome Sync. Read [sign-in.md](sign-in.md). |
| Trackers and cookie banners | Verified. Nea uses the balanced tracking prevention of the engine and blocks trackers with EasyPrivacy (strict hid the pictures of meta.com). It hides banners before the first frame (EasyList Cookie List). The sites that EasyList marks with `$generichide` (Gmail, Drive, Docs, Calendar and others) get only the rules written for them: the generic rules matched their short class names and hid their icons. |
| Passwords in Credential Manager | Verified. Nea offers to save a password after a sign-in. It never fills in a password without your action. Ctrl+Alt+L opens the panel. |
| Password import from other browsers | Done for Chrome, Edge, Brave, Vivaldi, Opera, Arc and CSV, all on the local computer. Not verified in this pass, because the tests do not read real profiles. The engine's right-click menu of a text field has **Import passwords**; it opened an engine page that a WebView2 view does not have ("can't reach this page"). That item now starts Nea's import at the pointer. A private tab does not show it. `tests/probes/context_menu_probe.rs` lists the items of that menu. |
| Passkeys | The engine sends WebAuthn to the Windows Hello dialog (`tests/probes/webauthn_probe.rs`, in the private test repository). Not verified in this pass. |
| Light, dark or system theme | Light and dark verified. "System" follows the Windows theme when it changes. |
| Bookmarks, history and downloads | Verified. |
| Default browser | The installed copy adds Nea to the list of browsers in Windows Settings → Apps → Default apps, for http, https, .htm, .html, .shtml, .xhtml and .pdf. **Make Nea the default…** in Settings → General opens that page. Windows does not let a program select itself: you select Nea there. Verified: a link from another app opens in a new tab, and when the window of the profile is open, the new process gives the link to it and stops (95 ms). A person checks the Windows Settings page. |
| Usage log | Off by default. Settings → About turns it on. Each minute, `usage.log` in the data folder gets the memory and processor time of Nea and its engine processes, and the tab counts. It also gets events: start, exit, failed navigations (the site only), engine failures, discards and memory pressure. Nea does not send it. Verified: the samples, the events and the file limit (4 MB). Refer to [building.md](building.md#usage-log). |
| Bookmarks bar | Verified: chips under a top strip, tiles in the column, the overflow, the setting and its shortcut, click, Ctrl+click, middle click, rename, remove and the drag that reorders. A test sent mouse messages to the Nea window. A person checks the menus. A middle click or Ctrl+click opens the bookmark in a tab behind the current one, and that tab loads at once. |
| Private tabs | Verified. They have their own InPrivate profile. Nea writes nothing to the history, the session, Ctrl+Shift+T or settings.json. |
| Chrome extensions | Verified: install with the "Add to Chrome" button of the Chrome Web Store (Nea asks first), load, remove, the button and pinned extensions. One normal window with every tab, tab groups and the new tab given back to store extensions: Claude in Chrome works from Claude Code (a probe extension ran the APIs in Nea). The limitations are in [docs/extensions.md](extensions.md). |
| Find in page | Verified. |
| Signed updates | Verified. Nea checks soon after it starts and then every 4 hours. **Check now** in Settings → About checks at once, also when the timed check is off, and says what it found; when a new version is ready the button becomes **Update** and restarts Nea into it. When a verified update is ready, the **Update** chip next to the gear (and **Restart to update** in the menu of the tab strip) restarts Nea into the new version and opens the tabs again. After any start, the sites that may notify and the two tabs used last before the active one load in the background, one at a time: the next starts when the one before ends its load, or after 30 s (none under memory pressure): the same tabs the memory policy keeps awake, so a restart does not leave them to load from the start when they are opened. Measured with small local pages: two tabs preloaded add about 115 MB of RAM at start. With **Load every tab at start** (Settings → Memory, off by default) every tab loads after them, one at a time, and then sleeps (suspended, not discarded). A load that is not done after 30 s stops, as with Esc: the page keeps what arrived, and its tab does not show a load that never ends. Before 0.1.39, a new tab started each 1.5 s; with 17 real sites, 6 heavy ones were still loading at 30 s, went to sleep in the middle of the load and showed a spinner until they were opened. The same test now ends with none. Opening one later resumes it instead of loading it again. Measured with 13 real sites (not signed in), 2 min after start: RAM 193 MB → 263 MB, private memory 1.29 GB → 2.07 GB (the same as opening each tab by hand), and opening a tab that was never shown 832 ms → 477 ms. A development build never downloads or installs an update. The updater uses the releases of this repository. |
| Script control | Verified. Read [building.md](building.md#script-control). |
| Settings | Verified: general, tabs, passwords, extensions, shortcuts, updates, privacy and testing. Nea saves each change immediately. A person checks the Profiles group. |
| Web notifications | Unit tests cover the site keys, the toast text and a real toast in the notification center (an ignored test, without the pop-up). Not verified with a page in this pass. A person checks the question, the toast and its click. Read [Notifications](#notifications). |

[docs/benchmarks.md](benchmarks.md) compares the memory of Nea with Edge. [docs/memory.md](memory.md) tells how Nea keeps its memory low.

## Spaces

A space is a set of tabs with a name and a color, for example "Work" and
"Personal". The window shows the tabs of one space at a time. Go to a
different space to see its tabs. The tabs of the other spaces stay open in
the background. A new window has one space, "Personal".

- **Swipe:** put two fingers on the touchpad over the tabs (the top strip
  or the column) and move them to the side. The tabs move with your
  fingers, and the tabs of the next space (or of the previous space) come in
  beside them. Lift your fingers: if the tabs moved more than a third of the
  way, or if you swiped quickly, the other space comes in. If not, the tabs
  go back. One swipe moves one space. Before the first space, the tabs
  stretch a little and go back. With a mouse, hold Shift and turn the
  wheel over the tabs: each turn moves one space.
- **New space:** swipe past the last space (it must have one tab or more).
  A new, empty space comes in, and the field opens for its first tab. If you
  swipe back before you open a tab in it, Nea removes the new space. You can
  also right-click an empty area of the tab strip and select "New space":
  the field then opens to name it. New spaces are "Space 2", "Space 3"…
  until you rename them. Nea keeps at most nine spaces.
- **Shortcuts:** Ctrl+N makes a new space. Alt+1 … Alt+9 go to space 1
  to 9. Ctrl+Right and Ctrl+Left go to the next and the previous space,
  except in a text field, where they move the cursor by word. The tabs
  slide in from the side of the space, as with a swipe.
- **Ctrl+K** finds the tabs of all spaces. A tab of a different space shows
  the name of its space. Select it to go to its space and its tab.
- **Which space:** with two spaces or more, a top strip has a 2 px line
  in the color of the active space at its bottom. The column shows the color dot and the
  name of the active space at its bottom, next to the gear. When a switch
  is done (with a key, a swipe or a menu), the color dot and the name of
  the new space show on a small card at the bottom center of the page for
  about one second. The card does not take clicks or the keyboard. It moves
  with the window, and it does not show when the window is minimized or
  when a video fills the screen.
- **Go to a space:** click the name at the bottom of the column. The menu
  lists every space, with a check on the active one; select one to go to it.
- **Rename, color, delete:** the same menu, under the list of spaces (a
  right click opens it too). On a top strip, right-click an empty area of the strip and
  select "This space". The commands are "Rename space…", the color, "New
  space" and "Delete space (keep its tabs)". A deleted space never closes a
  tab: its tabs go to the space before it (the first space gives its tabs
  to the next one).
- **Move a tab:** right-click a tab and select "Move to space", then a space
  or "New space". The tab leaves its group. The two tabs of a split view
  pair move together.

Each space remembers its active tab. When you come back to a space, that
tab is active again. An empty space opens the field for a new tab. When you
close the last tab of a space, the window stays open.

A switch is as fast as a tab switch. Nea moves the tabs from one list to the
other, shows one page and hides one. It creates no page and closes no page.
During a swipe, Nea draws only the tab strip: the page changes one time,
when you lift your fingers and the other space comes in. If the Windows
animations are off, the tabs do not follow the fingers, and the change is
immediate.
The tabs of the other spaces are background tabs: they go to sleep and are
discarded as all other background tabs.

The session keeps the spaces, their names, their colors and their active
tabs. At startup, Nea creates only the view of the active tab of the active
space (and of its split pair). A session file of an older version opens in
one space. A private tab stays in the space where you opened it, and Nea
never saves it.

## Profiles

A profile is a separate browser for one person or one role, for example
"Personal" and "Work". A profile keeps its own tabs, spaces, bookmarks,
history, passwords and site sign-ins, in its own window. Two profiles never
see the cookies, the history or the passwords of each other.

With one profile, nothing about profiles shows, except the **Profiles**
group in Settings. The data that Nea had before profiles is the first
profile, "Personal". It keeps its folders: nothing moves.

- **New profile:** in Settings → Profiles, type a name and click **New
  profile**. Nea gives it the next free color and opens its window. With
  **Add a desktop shortcut** (on by default), a shortcut "Nea (name)" on the
  desktop opens that profile.
- **Rename:** select a profile in the list, type the new name and click
  **Rename**.
- **Open:** select a profile and click **Open** (or double-click it). If its
  window is open, it comes to the front. If not, Nea starts it.
- **With two profiles or more:** a round button with the color and the
  initial of the profile shows in the tab strip. In the column it is at the
  bottom, left of the space mark. On a top strip it is left of the controls
  at the right. Click it to see the profiles: the current one has a check,
  select another one to open it. The menu also has "New profile…" and
  "Profile settings", which open Settings. The window title ends with the
  name of the profile, for example "Nea — Work".
- Deleting a profile is not available yet.

### Locking a profile

A profile can ask for Windows Hello before it shows its pages. It is off
for every profile, and nothing changes for a person who never turns it on.
It works with one profile too. In Settings → Profiles, select the profile
in the list:

- **Ask for Windows Hello to open it:** the profile opens locked.
- **Lock after:** when an open window of the profile locks again. *Never*
  (the default), *5 minutes away*, *15 minutes away*, *1 hour away* or *When
  the window closes*. "Away" is no keyboard or mouse input on the whole
  computer for that long (Nea looks every 15 seconds). With any choice but
  *Never*, the window also locks when Windows locks (Windows+L). *When the
  window closes* means it opens locked the next time, as the box does.

To turn a lock on, Nea first asks for Windows Hello once: a person who
cannot pass it cannot lock themselves out by mistake. Turning a lock off in
the window of that profile does not ask. Any change to the lock of another
profile asks too. When Windows Hello is not set up, the two controls are off
and Settings says "Set up Windows Hello in Windows Settings first" (Accounts
→ Sign-in options). A lock that is already on can still be turned off.

A locked window hides every page. The pages keep running: downloads and
audio continue. The tabs, the bookmarks bar, the field, the previews, the
menus and Settings do not show. The window title is "Nea — *name*
(locked)", so the taskbar shows no page title, and its thumbnail shows the
lock screen. The lock screen shows the profile's mark and name, why it is
locked ("Locked after 15 minutes away.") and **Unlock with Windows Hello**.
Enter or Space does the same; no other shortcut of Nea works. With two
profiles or more, **Use another profile** opens the profiles' menu. After
the unlock, the window is as it was: the active page shows and has the
keyboard.

If Windows Hello is not available when the window unlocks, Nea asks for the
Windows password of the account instead, so nobody is locked out of a
profile. Only the password of the account that runs Nea opens it.

The lock hides the pages from a person at the computer. It does not encrypt
the files of the profile. The options are in `profiles.json` (`lock`,
`lock_after`); a file from before the lock reads as "off".

Each profile runs in its own process (`nea.exe --profile <id>`; without the
argument, the first profile opens). Its files are in
`%APPDATA%\Nea\Profiles\<id>` and `%LOCALAPPDATA%\Nea\Profiles\<id>` (the
engine data is there too). Its passwords are in Credential Manager under
`Nea:p<id>:`. The list of profiles is `%APPDATA%\Nea\profiles.json`. The
profiles share the update (its state and the downloaded package) and the
cache of the filter lists. Profile numbers are never used again.

## Tab groups

Tab groups work as in Chrome and Edge. Right-click a tab to see these
commands:

- "Add tab to new group" (Ctrl+Shift+G).
- "Add to group", with the existing groups.
- "Remove tab from group".

A new group asks for its name in the field. Press Enter with an empty field
to keep the group without a name.

- **Tab strip on top:** each group has a label before its tabs. The label
  shows the name in the group color on a light tint of that color. A group
  without a name shows only a dot. A thin line of the same color joins the
  tabs.
- **Tab strip on the side:** each group is a row with a dot, the name in its
  color and an arrow. A group without a name shows the site of its first tab.
  Its tabs are below the row, with a small indent and a thin guide at the
  left.
- **Click the label** to collapse the group in 220 ms. The tabs fold and fade
  out, and the arrow turns. Only the label stays. On the side, the label shows
  the number of tabs. If the active tab was in the group, a visible tab
  becomes active. Ctrl+Tab skips collapsed tabs. If you select a collapsed tab
  with Ctrl+K or Ctrl+1…8, its group expands.
- **Right-click the label** to see these commands: "Rename group", the color,
  "New tab in group", "Collapse group" or "Expand group", "Ungroup" and "Close group".
  There are nine colors, from the brand hues. They are easy to read in light
  and dark.
- **Drag a tab** onto a different tab to put it in the group of that tab.
  Drop it onto a label to put it before that group, outside it. Drop it after
  the last tab to put it at the end, without a group. Drag the label to move
  the full group. The tabs of a group always stay together.
- Pinned tabs cannot be in groups. Private tabs can be in groups, but Nea
  does not save them. In the next session, the group comes back without them.
  The two tabs of a split view pair always stay in the same group.

The commands "Remove tab from group" and "Collapse or expand group" have no
default shortcut. You can assign a shortcut in Settings.

## Bookmarks bar

The bookmarks bar shows your bookmarks above the tabs, as Safari and Arc do.
It shows only when you have one or more bookmarks. Ctrl+D bookmarks
the current page.

- **Tab strip on top:** on the toolbar, after the address. Each bookmark is
  a chip with the icon of the site and the title. A long title stops at
  160 px. The address keeps at least half of the row; the bookmarks that do
  not fit go into the **»** menu at the right end. With the toolbar off, the
  bookmarks are a slim bar (28 px) under the strip, and the page moves down
  by its height.
- **Tab strip on the side:** square tiles at the top of the column, above
  the tabs, as the favorites of Arc. Each tile shows the icon of the site,
  or its initial. The tiles fill the width of the column, with up to three
  rows. The bookmarks that do not fit go into the **…** tile.
- When the pointer stops on a bookmark, a tooltip shows the title and the
  site.
- **Click** a bookmark to open it in the current tab. **Ctrl+click** or
  **middle-click** it to open it in a new tab behind the current tab. The
  new tab sleeps until you select it.
- **Right-click** a bookmark to see these commands: "Open in new tab", "Open
  in new private tab", "Rename…", "Remove" and "Hide bookmarks bar".
  "Rename…" asks for the name in the field.
- **Drag** a bookmark along the bar to change its place. The bookmarks panel
  (Ctrl+Shift+O) uses the same order. A new bookmark goes first.
- To hide or show the bar, use Settings → Tabs → "Show bookmarks bar", or
  Ctrl+Shift+B.

Nea keeps the bar in memory. A paint reads no file, and Nea measures the
titles one time for each change. A change in the bookmarks panel, Ctrl+D
and the commands of the bar update it immediately.

## Notifications

A site such as Slack can show notifications in Windows, as in Chrome.

- The first time a site asks, a question shows at the top right corner of
  its page: **Allow**, **Block** or **Not now**. Nea asks each site once.
  "Not now" lets the site ask again later.
- A notification shows as a Windows notification with the title, the text
  and the site. A click on it brings Nea to the front, on the space and the
  tab of the site. A silent notification makes no sound. Windows keeps the
  notifications that you did not close in the notification center until Nea
  closes.
- A notification that a page asks its service worker to show is shown the
  same way. The engine does not give those to Nea (it showed them in its own
  pop-up), so a page in Nea has no push messages: a subscription made
  before ends at the next visit, and the site sends its notifications from
  the open tab.
- A page that asks whether its service worker can show notifications
  (`'showNotification' in ServiceWorkerRegistration.prototype`) gets "no".
  Telegram Web asks this and, with "yes", sent some of its notifications to
  its service worker as a message: those came in the engine's pop-up and
  not in the notification center.
- A tab of a site that may show notifications does not sleep: a sleeping
  page sends nothing.
- Settings → Privacy shows how many sites you allowed or blocked.
  **Forget** clears all the decisions, and each site asks again.
- A private tab asks too, and its decision lasts until Nea closes.
- Only secure pages can ask: https, and http on the computer itself.

Nea registers its notification name and icon for the current user in
`HKCU\Software\Classes\AppUserModelId\Nea.Browser`. The uninstall removes
it. The taskbar pins and the shortcuts do not change.

## Manual checks

A person checks these items manually:

- The drag of tabs and of the split view divider.
- The menus with a real mouse and a real keyboard: tab, group, space, extensions, hidden elements, the bookmarks bar, the history of Back and Forward and the password import. A script checked how they open, their items, the keys, the submenus and how they close (`tools\menus.ps1`). A person checks the click outside a menu, the release of the right button on an item, a second monitor and a screen reader.
- The accounts of a sign-in.
- The floating video.
- The password import.
- The passkeys.
- The lock of a profile: the Windows Hello prompt over the window, the password prompt without Hello, the lock after Windows+L and the look of the lock screen in both themes.
- The notifications question, a toast from a real site, and a click on it from the pop-up and from the notification center.
