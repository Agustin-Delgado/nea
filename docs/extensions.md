# Extensions

Nea loads Chrome extensions through WebView2. It uses
`AreBrowserExtensionsEnabled` in the environment and `AddBrowserExtension` /
`GetBrowserExtensions` in the profile. This page records the tests on runtime
**159.0.4402.55** (`Edg/159.0.4402.55`): what works and what does not. It is
the list of known limitations. A line that names an older runtime was
tested on that one.

## Memory cost

Nea sets extension support **when it creates the engine**. Thus Nea turns on
extension support only if at least one extension is installed and enabled.
With no extensions, the engine starts without that flag and without extra
processes.

Nea cannot change this while the engine runs. If you install the first
extension, or disable the last one, the change applies at the next start. The
menu and Settings tell you this.

The table shows the private memory of the full process tree, with the same
tab (example.org):

| Engine | Processes | Total private | Without GPU |
|---|---|---|---|
| No extensions | 7 | 166.9 MB | 90.5 MB |
| Test extension enabled | 8 | 177.1 MB | 100.4 MB |

- Each extension with a service worker adds its own renderer process. For a
  minimal extension, this process uses about **20 MB**.
- A heavy extension, for example a blocker with lists, uses more.
- The GPU memory changes by ±10 MB between runs. The extensions do not
  change it.

Thus the last line of the menu is "Each enabled extension adds processes and
memory". Settings shows the same warning.

## Tested APIs

The test extension is in the private test repository (`tests/tools/extension-probe`): MV3, with a service worker,
a content script, a popup and an options page. It calls each API from the
service worker and shows the report on the page.

| API | Result |
|---|---|
| `storage.local`, `storage.sync` | Works |
| `runtime` (messages content ↔ SW, popup ↔ SW) | Works |
| `tabs.query` | Works |
| `tabs.create`, `windows.create` | Open the tab. Nea receives it as `NewWindowRequested` and opens it as a Nea tab. In the engine, the promise returns `undefined`. For a store extension, Nea gives back the new tab (see "Windows, tabs and tab groups"). `windows.create` with `type: 'popup'` or `'panel'` opens a small window of Nea for a store extension (see "Pop-up windows"). |
| `windows.getAll` | Works. In the engine, each tab is a window of its own, of type `popup`. |
| `windows.getLastFocused({windowTypes: ['normal']})`, `tabs.group`, `tabGroups.get`, `tabGroups.update` | Fail in the engine ("No last-focused window", "Tabs can only be moved to and from normal windows"). For a store extension, Nea supplies them. |
| `tabs.captureVisibleTab` | Never ends in the engine. For a store extension, Nea takes the picture with the debugger. |
| `debugger` (`attach`, `Runtime.evaluate`, `Input.dispatchMouseEvent`, `Input.insertText`, `Page.captureScreenshot`) | Works on a tab that is on screen. A tab out of sight draws nothing, and a sleeping tab does not answer: see "Windows, tabs and tab groups". |
| `bookmarks`, `history`, `downloads` | They respond with the data of **the engine**, not of Nea. Nea keeps its own bookmarks, history and downloads. Thus the extension sees empty or different lists. |
| `sidePanel.open`, `close`, `setOptions` (for all tabs or one tab: `path`, `enabled`), `getOptions`, `setPanelBehavior`, `getPanelBehavior`, `onOpened`, `onClosed`, and `side_panel.default_path` in the manifest | Store extensions: the panel opens on the right of the Nea window (see "The side panel"). In the engine there is no panel, so the engine's own answers are only kept for `getOptions` and `getPanelBehavior`. Unpacked extensions: the engine's own calls, which open nothing; the menu item "Open side panel" still works for them. |
| `identity.getRedirectURL` | Works: `https://<extension id>.chromiumapp.org/<path>` |
| `identity.getAuthToken` | Not supported ("not supported on Microsoft Edge") |
| `identity.launchWebAuthFlow` | Store extensions: a sign-in window of Nea, or a hidden view when it is not interactive (see "Sign-in windows"). Unpacked extensions: the engine's own call, which fails. |
| `nativeMessaging` | Works. Register the host in `HKCU\Software\Microsoft\Edge\NativeMessagingHosts\<name>` or in `HKCU\Software\Google\Chrome\NativeMessagingHosts\<name>`. |
| `action.setIcon`, `setTitle`, `setBadgeText`, `setBadgeBackgroundColor`, `setBadgeTextColor`, `enable`, `disable` (and `browserAction`, `pageAction` with `show` and `hide`) | Store extensions: Nea draws them on the pinned button and on the row of the puzzle piece menu, for all tabs or for one tab (see "The toolbar button"). The getters (`getTitle`, `getBadgeText`, …) are the engine's own and answer what was set. Unpacked extensions: the engine keeps the values, and Nea draws the icon of the manifest only. |
| `action.setPopup` | The engine keeps it, but Nea opens the popup of the manifest. Nea records the call in the errors of the extension ("Not supported"). |
| `commands` (`getAll`, `onCommand`, `suggested_key`, `_execute_action`) | Works for a store extension, while a window of Nea has the focus (see "Keyboard shortcuts of extensions"). |
| `windows.get`, `getAll`, `getCurrent`, `getLastFocused`, `update`, `remove`, `onCreated`, `onRemoved` | Work for the normal window and for the pop-up windows (see "Pop-up windows"). |
| `action.openPopup` | Store extensions: opens the popup bubble of the extension (a test extension called it from its worker). Unpacked extensions: the engine's own call, which opens nothing. |
| `tabs.query({ active: true, currentWindow: true })` in the popup | Store extensions: the tab under the bubble, with its address and title (uBlock Origin Lite, and a test extension with only `activeTab`). Unpacked extensions: the popup itself. |
| `desktopCapture.chooseDesktopMedia` then `getUserMedia`, in a page of the extension | The engine shows its list of screens, windows and tabs. Store extensions: a tab is recorded at its full size, with or without its sound, on screen or not (see "Recording a tab, a window or the screen"). Unpacked extensions: a tab gives frames only while it is on screen. |
| `contextMenus`, `alarms`, `scripting.executeScript`, `notifications`, `cookies`, `webRequest`, `declarativeNetRequest`, `i18n`, `permissions`, `offscreen` | Work |
| Go to `chrome-extension://<id>/popup.html` or `options.html` from Nea | Works |

## Windows, tabs and tab groups

The engine (WebView2) gives every tab a window of its own, of type `popup`,
and keeps no tab groups. An extension made for Chrome thus finds no normal
window and cannot group a tab. Claude in Chrome stopped with "Failed to create
fallback window for session group".

For each store extension, Nea loads a script before the code of the extension
(`src/extension_shim.js`, put in place by `src/extension_shim.rs`, at install
and at each start). The extension sees this:

- One normal window, with all the tabs in it, in the order of the engine.
- `tabs.create` and `windows.create` give back the new tab, after Nea gives it
  its view. A change made before that is lost, thus the script waits.
  `windows.create` with `type: 'popup'` or `'panel'` opens a window of its own
  ("Pop-up windows", below).
- Tab groups: `tabs.group`, `tabs.ungroup`, `tabGroups.get`, `query`,
  `update`, and their events. The script keeps them in `storage.session`.
  Nea does not show them in its tab strip.
- `active` is the tab whose page is on screen. Nea parks a sleeping view 1 px
  high, where the page still says that it is visible. Thus the script also
  reads the height of the page.
- `tabs.captureVisibleTab` uses `Page.captureScreenshot` of the debugger.
- The side panel is a view of its own on the right of the window, not a tab
  (refer to "The side panel"). The page of the panel is never the active tab:
  its `tabs.query({ active: true })` gives the tab beside it.

A tab out of sight draws nothing, and Nea puts it to sleep 0.4 s after it is
left. Thus, before a `debugger` command and before `tabs.update({active:
true})`, the script asks Nea to show the tab. It asks through a page of the
extension's tabs (`chrome.webview.postMessage`, in the main world of the page,
where the page can see the message). Each message carries an HMAC of its
content with a key of this run of Nea. The key is in the script, which pages
cannot read. A page can thus not make a message or change one. Nea also
refuses a message older than 3 s: a sleeping page runs its queued scripts
when it wakes.

A new tab tells Nea its engine id only when its page has loaded. When the
request to show it comes before that (Claude in Chrome opens a tab and acts on
it at once), Nea keeps the request for 15 s (`SHOW_WAIT`) and shows the tab
when the id arrives, if the person did not lock the window or go to that tab
meanwhile. The trace says "extension shows tab N (asked before it was
known)". Before this, Nea dropped the request: the tab stayed out of sight and
asleep, and every script on it failed.

The result: when Claude acts on a tab, Nea shows that tab, as Chrome does with
"put in front". If the person goes to another tab, the next action of Claude
shows the tab again.

The script reaches a page with `scripting.executeScript`. An extension
without the `scripting` permission (Screen Recorder, for example) cannot
do that, so the script tells Nea nothing about tabs for it. Such an
extension does not drive tabs, so it loses nothing. Its own pages in a tab
still tell Nea when they record (see "Recording a tab, a window or the
screen").

The puzzle piece menu starts with the extensions. A click on one does what
a click on its toolbar button does in Chrome: for an extension with a
popup, the popup opens in a bubble under the button (refer to "The popup
bubble"). The same occurs with a click on the initial of a pinned
extension. "Manage extensions" has, for each
extension, the other items: its pages, "Enabled", "Pin next to the button"
and "Remove…".

A click on the toolbar button goes to the code of the extension. WebView2 has
no way to send it. Thus, for an extension with a button and no popup, Nea
opens `nea-action.html` of the extension out of sight. That page sends the
click with the address of the tab on screen and closes. For Claude, this
opens its panel on the right of the page. An extension without the `tabs`
permission sees no address (Screen Recorder, for example). Its click goes
with the tab on screen, or with the first tab, as in Chrome.

Unpacked extensions are loaded as they are: the folder of a developer does not
change. Thus they get the popup bubble, but not what the script does for it:
their popup sees itself as the active tab.

### How the script gets into the extension

Nea changes three things in the folder of a store install
(`extension_shim::apply`, at install and at each start; a second run changes
nothing):

- **The worker.** The manifest names `nea-sw.js` in place of the service
  worker. That file loads `/nea-shim.js`, then the worker of the extension.
  It is **beside** the worker of the extension, in the same folder: a classic
  worker resolves `importScripts('config.js')` against its own address, so a
  wrapper at the root broke each worker in a subfolder that loads a file by
  a relative address ("I don't care about cookies", "Enhancer for YouTube":
  the worker failed at start). A module worker gets two `import` lines; its
  own imports resolve against its own file. A wrapper of an older Nea at
  the root is deleted. A manifest of version 2 with `background.scripts`
  gets the shim as its first script (not verified with a real extension:
  none of the 47 tested is of version 2).
- **Every HTML page**, at any depth (`popup/index.html`,
  `src/pages/options/index.html`), gets `<script src="/nea-shim.js">` before
  its own scripts. The address starts at the root, so the depth does not
  matter. Before, only pages at the root had it: the popup of AdGuard,
  Bitwarden, Dark Reader and Wappalyzer ran without the script. Pages of the
  manifest `sandbox` are left as they are (they have no `chrome` API), and
  so are `_metadata` and `_locales`. Limits: 2000 pages, 12 folders deep,
  8 MB for one page.
- **`nea-action.html`**, the page that sends a click on the button.

The script protects itself and the extension:

- It takes every global it uses (`Object`, `Promise`, `JSON`, `TextEncoder`,
  `crypto`, `setTimeout`…) once, in its first lines. MetaMask locks the
  globals after its start (LavaMoat "scuttling"): a later read of
  `globalThis.TextEncoder` throws. Before, the script threw 74 times in
  MetaMask and its worker logged an uncaught error.
- No error of the script reaches the extension. A function that the script
  replaces falls back to the engine's own function when the script fails
  (an error that the script means, such as "No tab with id", still reaches
  the caller). If the script fails at its start, the extension runs as in
  the engine alone.
- The messages that the script sends inside the extension (`neaAction`,
  `neaPopup`, `neaCapture`, `neaTell`, `neaHello`) never reach a listener of
  the extension: `runtime.onMessage` hides them in the worker and in each
  page. They are one-time messages; the script opens no port. Before, the
  click message reached Evernote, which logged "Unknown transport command"
  in its worker and its options page.

## The toolbar button

For a store extension, the pinned button and the row of the extension in
the puzzle piece menu show what the extension sets:

- **The icon**: `default_icon` of the manifest (else `icons`), then
  `setIcon` with a `path` (a PNG, JPEG or ICO file of the extension) or
  with `imageData` (the script sends the pixels, 64 on a side at most; of
  several sizes it sends the smallest of 32 or more). An icon that Nea
  cannot read (an SVG) leaves the icon of the manifest, else the initial.
- **The title** is the tooltip of the pinned button: `setTitle`, else
  `default_title` of the manifest, else the name.
- **The badge**: the text (4 characters, as in Chrome), its ground and the
  colour of its text. With no colour set, the ground is grey and the text
  is black or white, the one that reads.
- **Disabled** (`disable`, or `hide` of a page action): the icon is dim and
  a click does nothing.

A value set with a `tabId` shows while that tab is on screen; else the
value for all tabs shows, as in Chrome. The button draws again when the tab
changes. A tab that loads another page loses its own values, as in Chrome
(Nea sees the load itself; no extension wakes up for it).

How it works:

- The script wraps the setters. After the engine takes a value, the script
  tells Nea, through the signed messages of "Windows, tabs and tab groups".
  A page of the extension in a tab or in the popup bubble tells Nea itself;
  the worker tells it through a page of a tab (`scripting.executeScript`),
  or through an open page of the extension. Changes are joined for 120 ms
  and sent once. With no change, nothing runs: no timer, no poll.
- Nea keeps the values in memory (`src/action_look.rs`), by extension and
  by tab. They survive a restart of the worker, and they are gone when Nea
  closes, as in Chrome. The getters are the engine's own: they answered
  what was set, also after the worker stopped and started (tested).
- The decoded icons are kept (32 pixels, 4 KB each, 64 at most).
- Reload, disable and remove forget what the extension set.

Limits:

- An unpacked extension shows the icon and the title of its manifest only:
  it has no script.
- A worker with no page to speak through waits: an extension without the
  `scripting` permission and with no open page, or a profile where every
  tab is a page that scripts cannot enter (`about:blank`, the store). The
  change is sent when a tab finishes a load or a page of the extension
  opens. Until then the button shows the old value.
- A colour given as a CSS name is read back from the engine's getter.
- **The count of blocked requests** does not show (uBlock Origin Lite).
  With `declarativeNetRequest.setExtensionActionOptions({
  displayActionCountAsBadgeText: true })` the engine counts and would draw
  the number itself; the extension only gets the placeholder
  `<<declarativeNetRequestActionCount>>`, so the script has nothing to tell.
- `setPopup` is not supported. The keyboard shortcut of the action (the
  command `_execute_action` of the manifest) works ("Keyboard shortcuts of
  extensions").
- The script wraps `console.error`: in DevTools, the place of each
  `console.error` of the extension is a line of `nea-shim.js` (the next
  line of the stack is the real one).
- Nea does not know the engine's id of a tab until an extension tells it
  (the script does, at each page load). A value for one tab that arrives
  before that is matched by the address of the tab, when one tab only has
  that address.

## Keyboard shortcuts of extensions

The key `commands` of the manifest (23 of the 46 extensions of the bench have
it) works for a store extension:

- `suggested_key` is the shortcut at the first run: the `windows` entry, else
  `default`. Keys for Mac (`Command`, `MacCtrl`), media keys and a key that
  only types text (a letter with no Ctrl or Alt) are not taken.
- `_execute_action`, `_execute_browser_action` and `_execute_page_action` do
  what a click on the button of the extension does: they open its popup, or
  fire `action.onClicked`. They do nothing when the extension turned its
  button off for the tab.
- Any other command fires `commands.onCommand(name, tab)` in the extension
  (`tab` is the tab on screen). Nea opens `nea-action.html?command=name` out
  of sight, as it does for a click, and the page gives the command to the
  worker (the signed path of the script).
- `commands.getAll()` answers with the shortcuts that are in force in Nea, as
  Chrome writes them ("Ctrl+Alt+Shift+Comma"). Nea writes them into
  `nea-commands.json` in the folder of the extension each time they change
  (the engine does not need to reload it), and the script reads that file.
- Settings → Shortcuts lists the commands of the extensions after the
  commands of Nea ("Dark Reader: Toggle the extension"). The search finds
  them. You can change or clear the shortcut of each one, and "Reset" gives
  the shortcut of the manifest back. Nea keeps the choices in
  `extension_shortcuts` of `settings.json` ("<extension id>:<command>" ->
  chord, empty for none). An extension command has one shortcut.
- **A key of Nea always wins.** If a key of Nea is the same as a shortcut of
  an extension, the command of the extension has no shortcut (Settings says
  so when you pick it). If two extension commands want the same key, the one
  you set wins over a key that a manifest suggests; between two suggestions,
  the extension that was installed first wins. The other one has no shortcut
  until you assign one. When you give Nea's command a key that an extension
  command had, that command loses its key, and Settings tells you.

Limits:

- The shortcuts work while a window of Nea has the focus. `global: true` is
  read and ignored: Nea registers no key with the system.
- `onCommand` needs the script. An **unpacked** extension (Load unpacked) has
  no script: `_execute_action` works, and a command that needs `onCommand`
  is recorded in its errors ("Not supported"). It does not fire.
- A shortcut that fires `onCommand` opens a hidden tab of the extension
  (`nea-action.html`) for a moment, as a click on a button with no popup does.
  An extension that follows every tab can log an error for it (Bitwarden logs
  "No tab with id" twice after `autofill_login`). The command is delivered.
- `commands.onCommand` is delivered to a worker of manifest version 3. A
  background page of version 2 does not get it (its `_execute_*` commands
  work).

## Pop-up windows

`windows.create({type: 'popup' | 'panel'})` (22 of the 46 extensions of the
bench call it, for sign-in, a settings window or a floating tool) opens a
small window of Nea for a store extension. The window has a title bar and the
page, and nothing else: no tab strip, no address field. Its view is not a tab
of Nea, so the tabs of the window that opened it stay as they are. Nea makes
the window and its view when the call arrives and destroys both when the
window closes: nothing stays alive for it (`src/popup_window.rs`).

- **Size and place.** `width`, `height`, `left` and `top` are the outer size
  and the position in CSS pixels. Without a size the window is 520 x 640. It
  is never smaller than 160 x 120 and never bigger than the work area of the
  screen, and it is moved so that the whole window is on the screen. Without
  `left` and `top` it opens in the middle of the Nea window that is in front.
  `focused: false` opens it without taking the keyboard, and `state` is
  `normal`, `minimized` or `maximized` (`fullscreen` is `maximized`).
- **Closing.** The page closes it with `window.close()`, the person with the
  close button, Alt+F4 or Ctrl+W, and the extension with `windows.remove(id)`
  or `tabs.remove(tabId)`. A window also closes when its extension is removed
  or turned off, or when its page's process ends.
- **API.** Window ids start at 1000000, so none is the id of the normal
  window (1). `windows.get`, `getAll({populate, windowTypes})`, `getCurrent`
  (in the page of a pop-up window: its own window), `getLastFocused`,
  `update(id, {left, top, width, height, focused, state})`, `remove`,
  `onCreated` and `onRemoved` work for them. A window has one tab, of
  `type` `popup` or `panel`, and `tabs.query` knows it: its tab has that
  window's id, `index` 0, `groupId` -1 and `active: true`.
  `tabs.query({windowType})`, `windowId`, `currentWindow` and
  `lastFocusedWindow` filter by window. `tabs.onRemoved` says
  `isWindowClosing: true` for the tab of a window.
  `tabs.captureVisibleTab(windowId)` takes the picture of that window's tab.
- **The tab on screen.** A pop-up window is not the tab that an extension acts
  on: `tabs.query({active: true, currentWindow: true})` from a worker is
  still the tab on screen in the normal window.
- **Links and new windows from the page** (`window.open`, a link with
  `target=_blank`) open a Nea tab, as in the popup bubble.
- If Nea cannot open the window (eight are open already, the window is
  locked, or no page of Nea lets the script reach it), the script opens a
  tab, as before, and records a "Not supported" note.

Limits:

- `left`, `top`, `width` and `height` are what was asked, then what `update`
  asked, then what the page says after a resize (only a page of the
  extension itself tells; a window with a web page keeps the last known
  size).
- Only the first address of a `url` array opens (a window with several tabs
  is not made). A relative address is relative to the extension.
- `windows.create({tabId})` (move a tab into a window) is not supported.
- A window of manifest version 2 (a background page) is not covered: the
  script runs in version 3 only.
- The engine fires `windows.onCreated` and `onRemoved` for each of its own
  windows (one for each Nea tab). The script does not pass them on: the
  extension gets the events of the windows that it knows. `onFocusChanged`
  is told once for each change between the normal window and a pop-up
  window.
- `tabs.onCreated` for the tab of a pop-up window arrives before the script
  knows that the tab has a window: its first `windowId` is the normal window.

## Errors of an extension

Settings → Extensions shows "Errors (n)" on the row of an extension that
failed, and the button "Errors (n)" (or a double click on the row) opens
the list: for each error the time, the kind, the message, the file and the
line, and how many times it occurred. The whole text of the picked error
is under the list: its message, then the file and the line of the extension
that failed, then how many times it occurred. For an uncaught exception, the
file and the line are those of the extension's own code, never `nea-sw.js` or
`nea-shim.js` (the files of Nea that wrap the worker and the page). "Clear"
empties the list. "Copy" puts it on the
clipboard as text. "Back" returns to the extensions.

What is collected:

| Kind | From |
|---|---|
| Not loaded | `AddBrowserExtension` failed: the text of the engine. |
| Worker did not start | The wrapper caught an error of the first run of the worker (the message, the file and the line). A page of the extension passes it on. With no cause told, a page of the extension says after 10 s that the worker does not answer. |
| Uncaught exception | The `error` event, in the worker and in each page. |
| Unhandled rejection | The `unhandledrejection` event, in the worker and in each page. |
| console.error | A wrap of `console.error`; the call still prints. |
| Not supported | A call of an API that Nea does not have, by name, one time: `bookmarks`, `history`, `downloads`, `topSites`, `sessions` (the data of the engine, not of Nea), `identity.getAuthToken`, `windows.create` with `type: 'popup'` when Nea cannot open the window (it opens a tab), `action.setPopup`, a shortcut of an unpacked extension that needs `commands.onCommand`, `omnibox`. |

The script of the extension reports them (the same signed messages as the
button). Nea opens **no DevTools session** for this: a session for each
extension keeps its worker awake and costs memory in the engine all the
time, and the script is in every worker and page already. The cost when
nothing fails is two event listeners. The price: an error that happens
before the script runs, a syntax error in a file of the worker that is not
its first file, and the errors of content scripts in web pages are not
seen. Unpacked extensions have no script: only "Not loaded" is collected
for them.

The list is in memory only (`src/extension_errors.rs`): 50 errors for each
extension, the same error counted and moved to the end, texts cut at 600
characters. Nothing is written to disk; the list is empty at the next
start, and a reload of the extension empties it.

A worker that fails at its first run ends at once: no registration is left
(`getRegistrations()` is empty) and nothing can be sent from it. The
wrapper also writes the error to `storage.session`, but in the test that
write did not outlive the worker. When a page of the extension opens, its
hello makes the engine try the worker again; it fails again, and this time
the page passes the cause on (tested: "ReferenceError: missingThing is not
defined (js/bg.js:1)"). With no page of the extension open, Nea does not
know that the worker failed.

## The side panel

A store extension can show a page in a panel on the right of the Nea window,
as Chrome does. The panel is inside the window, beside the page. It is not
a tab, and the tab strip does not show it.

What the person sees:

- A card with a header: the icon and name of the extension, and a close button.
  When two or more extensions have a panel, the name is also a menu to show
  another panel (the one that is open has a check).
- A narrow gap between the page and the panel. The person drags it to change
  the width. The width stays in `settings.json` (`side_panel_width`, CSS
  pixels, 360 by default). It is never less than 240 or more than 720, and the
  page always keeps at least 360. All pages follow: the split view, the
  covers and the corners use the page area that stays.
- A window with less than 600 CSS pixels for the page area hides the panel (it
  does not fit). The panel comes back when the window is wide again. A locked
  window and a page in full screen hide it too.
- A way to open it: "Open side panel" in the puzzle piece menu (a list when two
  or more extensions have one), "Open side panel" in the menu of each
  extension under "Manage extensions", and the button of an extension that
  has no pop-up and asked for it (see `setPanelBehavior`).

Memory: **one view for the panel, made when it opens and destroyed when it
closes.** Nothing stays warm. A hidden panel (narrow window) has no view.

What the extension can do (the shim sends each call to Nea with a signed
message, `sidePanel` in `extension_shim.js`):

| Call | Result |
|---|---|
| `sidePanel.open({ tabId })`, `open({ windowId })` | The panel opens for the tab on screen. A `tabId` that is not the tab on screen has no panel to show now: it fails. The page is the one that `setOptions` set for the tab, else the one for all tabs, else `default_path`. |
| `sidePanel.close({ tabId })` | Closes the panel. |
| `sidePanel.setOptions({ tabId, path, enabled })` | The panel follows the tab on screen. When the tab changes, the options of the new tab decide: `enabled: false` closes the panel, another `path` swaps the page. A change for the tab on screen applies at once. Nea keeps the options for the run only; a closed tab loses its own. |
| `sidePanel.getOptions`, `getPanelBehavior` | The engine's own answers (the shim calls both before Nea). |
| `sidePanel.setPanelBehavior({ openPanelOnActionClick })` | When true, a click on the toolbar button of the extension opens (and a second click closes) its panel instead of the pop-up or `action.onClicked`. Nea saves it in `settings.json` (`side_panel_on_click`, by engine id). |
| `sidePanel.onOpened`, `onClosed` | Fire when the panel of the extension opens and closes (they carry `windowId`, `path` and `tabId`). The engine has no such events. |

The page of the panel is an extension page with the shim, and the shim treats
it as a pop-up that stays while the tab changes. Its `tabs.query({ active: true
})` gives the tab beside the panel, not the panel. At each change of tab, Nea
runs one script in the page (`__neaPanelUnder`) that tells which tab it is
now. The page of the panel is not in the list of tabs of the extension.

Limits:

- The panel is for the window, not for each tab: the page shows beside every tab
  that has the panel enabled. A site-specific panel (`enabled: false` for the
  other tabs) works through `setOptions`, as in Chrome.
- A private tab never has a panel (no extension runs there).
- The options of an extension are in memory: after a restart of Nea the
  extension has to set them again (a worker does it when it starts). The
  `default_path` of the manifest is always known.
- An extension with no `default_path` and no options set has no item in the
  menu: Nea does not know the page. Claude in Chrome sets its page for a tab when
  it opens the panel from its own button.
- Unpacked extensions have no shim: `sidePanel.open` does nothing in the engine,
  and their panel page sees itself as the active tab. The menu item
  works for them (it opens the `default_path`).
- The old behavior (the panel as a tab in a split view) is gone. It never gave a
  panel the active tab of the page beside it without the shim.

## Sign-in windows

`identity.launchWebAuthFlow` and `identity.getRedirectURL` work for store
extensions. Nea never connects to `*.chromiumapp.org`: it watches the
navigations of the window and ends the flow at the first one that goes to
`https://<extension id>.chromiumapp.org/…` (the redirects of the server too,
and a redirect by a script). It cancels that navigation, closes the window and
gives the extension the full address, with its query and fragment.

| Option | Result |
|---|---|
| `interactive: true` | A window of Nea (520 × 700 CSS pixels, near the centre of the screen), in the profile of the person: the cookies of the normal pages are the same, so a person who is signed in does not sign in again. It stays out of sight until its first page loads (at 8 s it shows anyway). If the person closes it, the call fails with "The user did not approve access." |
| `interactive: false` | A hidden view, destroyed at the end. The call ends at the redirect, or fails with "User interaction required." when the page loads and does not redirect (`abortOnLoadForNonInteractive`, true by default), or at `timeoutMsForNonInteractive` (15 s by default, 2 min at most). |
| Both | A promise or a callback; with a callback, `chrome.runtime.lastError` holds the error. An address that is not http or https fails at once with "Authorization page could not be loaded.", and so does a non-interactive page that the engine reports as failed. The engine can take long to report a host that does not resolve (18 s in a test, more than the 15 s limit): the call then ends with "User interaction required.". |

How the result reaches the extension: Nea cannot message a worker, so it opens
the page `nea-action.html` of the extension out of sight, with the result in the
query (`auth=<flow>&result=<address>` or `&error=<text>`). The page sends an own
message to the worker and the shim answers the pending call. The extension
never sees the page, and the address is not written to the trace.

Limits: the window of the flow is a view of the engine. In the test it was not
in the tabs that the extension saw. Turning off or removing the extension
while a flow is in progress leaves that call without an answer. A flow uses
one of the pop-up windows (refer to "Pop-up windows" for the limit); when no
window can open, the call fails with "Authorization page could not be loaded.".

## Limitations and solutions

- **The options open in a tab.** The popup opens in a bubble under its
  button (refer to "The popup bubble"). The side panel opens on the right
  of the window (refer to "The side panel").
  - WebView2 has no extension toolbar and no popup bubble: the bubble is a
    window of Nea with a view of the engine.
  - A click on an extension in the puzzle piece menu opens its popup, else
    its side panel (a click again closes it), else its options. An extension
    with a button and no popup gets the click (Claude), unless it asked for
    its panel with `setPanelBehavior`. Under "Manage extensions", each
    extension also has "Open pop-up" (the same bubble), "Options" and "Open
    side panel".
  - When no bubble can open (no engine yet), the popup opens in a tab.
  - Pinned extensions show their icon next to the button (their initial
    when they have no icon that Nea can read). A click on it does the same
    as a click on the extension in the menu.
  - The puzzle piece button is always next to the gear. With no extension
    installed, its menu shows "No extensions installed", "Get extensions
    from the Chrome Web Store…" (it opens the store in a new tab) and
    "Manage extensions…" (Settings).
  - The popup of a store extension sees the tab under the bubble as the
    active tab: uBlock Origin Lite shows the site and its filtering mode.
    The popup of an unpacked extension **sees itself as the active tab**.
- **The badge, the icon and the title** that an extension sets with `action`
  show on its button for store extensions (refer to "The toolbar button").
  Unpacked extensions show the icon of their manifest only.
- **Browser data.** Bookmark, history and download extensions use the store of
  the engine, not the store of Nea.
- **Reload.**
  - Nea calls `AddBrowserExtension` again with the same folder. The engine
    reloads the extension in place, with the same id. It keeps its `storage`
    and loads the new version (tested from 1.0 to 1.1).
  - A remove and add also reloads, but deletes the `storage`. Thus Nea does
    not use it.
  - During the reload, Chromium sends the extension tabs to
    `chrome-search://local-ntp/local-ntp.html`. In WebView2, this address
    gives `ERR_INVALID_URL`. Thus Nea records these tabs before the reload and
    opens their addresses again after it.
- **Disable** closes the `chrome-extension://` tabs of that extension and
  stops its service worker.
- **Ids.**
  - An unpacked extension gets an id from its folder.
  - For Web Store extensions, Nea writes the public key of the package
    (`key`) into the unpacked `manifest.json`. Thus the engine uses the store
    id, and the pages and the `storage` agree with Chrome.
- **Built-in engine extensions.** WebView2 includes the Microsoft Clipboard
  Extension and the PDF viewer. Nea never changes them. Nea removes from the
  engine only the ids that it registered and that the person removed.

## Install from the Chrome Web Store

### The "Add to Chrome" button

The store page calls `chrome.webstorePrivate.beginInstallWithManifest3` and
then `completeInstall`. WebView2 has this API, but its install cannot work:

- The engine shows its own dialog: "Add … to Microsoft Edge?".
- Then it downloads the package from
  `https://permanently-removed.invalid/?…&prod=chromiumcrx&…&x=id%3D<id>…`.
  WebView2 removes the address of the store update service. Thus the
  download always stops, and the page shows "Download error: Download
  interrupted" (seen on runtime 157.0.4341.60).

Nea changes this. In each document, Nea runs `assets/webstore.js`. On
`https://chromewebstore.google.com` (top frame only), the script replaces
these calls:

| Call of the page | What Nea does |
|---|---|
| `webstorePrivate.beginInstallWithManifest3` | Nea installs the extension (refer to the steps below). Then the page gets `""` (installed), `"user_cancelled"` or `"unknown_error"`. The engine dialog does not open. |
| `webstorePrivate.completeInstall` | Nothing: the extension is already installed. |
| `webstorePrivate.getExtensionStatus` | `"enabled"` or `"disabled"` for a store extension of Nea, else the answer of the engine. |
| `management.getAll`, `management.get` | The answer of the engine, plus the store extensions of Nea. Thus the page shows "Remove from Chrome" also when the engine started without extension support. |
| `management.uninstall` | For a store extension of Nea: Nea asks the person ("Remove '<name>'?"), then removes it. If the person says no, the page gets the error "User cancelled uninstall". |

After an install or a removal, the script also tells the `onInstalled` and
`onUninstalled` listeners of the page. Without this, the store button shows
a spinner and does not stop.

The script sends `{nea: "webstore", kind, id}` messages (`list`, `install`,
`remove`). Nea accepts them only when the engine gives the store origin as
the source.

If the engine starts its own package download anyway, Nea cancels it
(`DownloadStarting`) and installs the extension itself. The download does
not go into the downloads list.

### Other ways to start an install

- Paste the link into the field. Both formats work:
  - `chromewebstore.google.com/detail/<slug>/<id>`
  - `chrome.google.com/webstore/detail/<slug>/<id>`

  Nea shows the row "Install extension from the Chrome Web Store".
- On a store page, the extensions menu shows "Install extension from this
  page".

### The steps

All the slow steps run on a worker thread. The UI thread does not wait.

1. Nea downloads the CRX3 from `clients2.google.com/service/update2/crx`.
   The `prodversion` is the version of the installed runtime.
   - Nea follows each redirect itself (https only, 6 at most).
   - First, Nea downloads without cookies. If the store refuses (401, 403
     or 404), Nea tries again with the cookies of the engine profile for
     `clients2.google.com`, as Chromium does. Some extensions are only for
     persons who are signed in to the store. The cookies go only to
     `clients2.google.com`, never to the host of the package
     (`clients2.googleusercontent.com`).
2. Nea verifies the package before it writes a file:
   - The format is `Cr24` version 3.
   - All signatures are correct (RSA PKCS#1 and ECDSA P-256 with SHA-256,
     through CNG).
   - At least one developer signature has a key that gives the signed
     `crx_id`.
   - The Web Store signature has a public key hash equal to the Chromium
     `kPublisherKeyHash`.
   - The id is the same as the id in the request.
3. Nea extracts the package to `%APPDATA%\Nea\extensions\<id>.new`. Nea
   reads the zip file with its own code. It rejects:
   - absolute paths, drives and paths with `..`,
   - names that Windows changes: device names (`nul`, `com1`…), the
     characters `<>:"|?*`, control characters, and a dot or a space at the
     end of a name,
   - encrypted entries and zip64,
   - more than 100 000 entries or more than 1 GB in total, and packages
     larger than 256 MB.
4. Nea asks the person: "Add the extension '<name>'?". The question lists
   the access that the manifest asks for, in the words that Chrome uses
   ("Read and change all your data on all websites"…). Nea reads this from
   the verified package, not from the page.
5. Yes: Nea moves `<id>.new` to `<id>` (an update replaces the old version
   only now) and calls `AddBrowserExtension`. No: Nea deletes `<id>.new`.
6. If the engine started without extension support, Nea registers the
   extension. The extension loads at the next start, and Nea shows a notice.

`extensions.json` in the data folder lists the installed extensions and their
states (enabled, pinned). At start, Nea deletes the folders in `extensions`
that no extension uses (for example a `<id>.new` that waited when Nea
closed).

### Errors

Nea says why an install did not occur, on the page and in the extensions
menu:

| Cause | Message |
|---|---|
| The store answers 204 or 404 | The store does not give this extension to Nea: it is not available for this browser, for your country, or for a person who is not signed in to the store. |
| The store answers 401 or 403 | Sign in to the store in Nea, then try again. |
| A bad signature, a different id, a damaged zip | The cause, for example "the package signature is not valid". |

### Tested store extensions

With a new data folder. The first three rows are from runtime
157.0.4341.60; the bench below is from 159.0.4402.55.

| Extension | Result |
|---|---|
| JSON Formatter (`bcjindcccaagfpapjjmafapmmgkkhgoa`) | Installed from "Add to Chrome" after the question of Nea, loaded after the restart and formatted JSON pages; "Remove from Chrome" on the store page removed it from Nea and from the engine. Since 2026-12-19 the store answers 204 for this id: it gives no package, and Nea says why (see "Errors"). |
| Screen Recorder (`hniebljpgcogalllopnjokppmgbhaden`) | Opens its page in a tab. "Only Screen" with "None" or "System" sound, "Start Recording", a tab picked in the engine's list: it records the tab while the person is on any tab, and "Stop" gives the video (2026-12-19, see "Recording a tab, a window or the screen"). Before, nothing occurred after the pick. |
| Claude (`fcoeoabgfenejglbffodgkkbkcdhcgfn`) | The package downloads now, without a sign-in (2026-12-19; before, the update service answered 404). With the windows, tabs and tab groups of Nea (0.1.31), Claude Code can create its tab group, navigate, read the page, click and type. A click on Claude in the puzzle piece menu opens its panel on the right of the page (0.1.34). |

### The compatibility bench

`tests/tools/extension-compat` (private test repository) installs store
extensions in a Nea of its own, one at a time, and records what breaks:
the worker, each page, the calls that fail, the errors, what Nea draws on
the button and the errors that Nea kept. Its README says how to run it.

```
node tests/tools/extension-compat/bench.mjs --exe <a copy of nea.exe> --out <folder> --only <id,id>
```

The first run (47 extensions, runtime 159.0.4402.55, 2026-12-19) found four
faults of Nea, fixed since: the wrapper of the worker at the root, the
script that failed under locked globals, the script only in pages at the
root, and the click message that reached the extension. Eleven extensions
were run again after the fixes:

| Extension | Before | After |
|---|---|---|
| I don't care about cookies | The worker failed at start (`importScripts` of a file beside it). | Loads. |
| Enhancer for YouTube | The worker failed at start (the same). | Loads; the worker stops and starts again. |
| MetaMask | 5 uncaught errors and 4 console errors; the script threw 74 times ("TextEncoder of globalThis is inaccessible"). | No error of the script. Its own errors stay: "Failed to connect to MetaMask" in a page, "Lost connection" when the bench stops the worker. The bench cannot read its pages (locked globals). |
| Evernote Web Clipper | "Unknown transport command" in the worker and in the options page (the click message of Nea). | Loads, no error. |
| Wappalyzer | A console error in the popup (it ran without the script and took itself for the active tab). | Loads, no error. |
| AdGuard AdBlocker | 2 uncaught errors (the popup ran without the script). | Loads. In one of three runs its popup failed ("listenerId" of undefined) because the bench opened it while the worker was starting again; it did not repeat. |
| Bitwarden | The popup ran without the script. | The popup has it. One error of its own worker stays ("Could not establish connection", at start). |
| Dark Reader | 2 uncaught errors in content scripts; the popup ran without the script. | The popup has it. One error of its content script stays (an image of GitHub that it cannot load). |
| uBlock Origin Lite | Loads. | Loads. Its count of blocked requests does not show on the button (see "The toolbar button"). |
| Claude | Loads. | Loads. The bench check "the worker starts again after a stop" is flaky for it: it failed in 3 of 3 runs of the build before the button work too, with the worker alive, so the check races, not Nea. |
| Screen Recorder | Not in the first run. | Loads. |

Each of them now shows its icon on the button. The gaps that stay for
several of them: `userScripts`. (The side panel is a panel of Nea now, not a tab.)
Since the build that added "Keyboard shortcuts of extensions" and "Pop-up
windows", the shortcuts of the manifest (`commands`) and `windows.create` of a
popup window are not gaps any more (the bench of the next run measures them).

## For developers

- **Load unpacked.** The menu and Settings have the item "Load unpacked
  extension…". It opens a folder picker (`IFileOpenDialog` with
  `FOS_PICKFOLDERS`). Nea does not copy the folder. It loads the extension
  from its current location.
- **Reload from folder.** This item is also in the menu and in Settings. It
  reads `manifest.json` again and reloads the extension. The `storage` stays.
- **Run the API test again:**

  ```
  cargo run --release --manifest-path tests/probes/Cargo.toml --bin extension_probe -- tests/tools/extension-probe 9335
  node tests/tools/probe-extension.mjs 9335
  ```

  - `PROBE_DATA=<folder>` keeps the data folder between runs.
  - `PROBE_SKIP_ADD=1` starts without a new add of the extension.
