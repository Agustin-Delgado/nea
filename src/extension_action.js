// Nea: a click on the button of an extension with no pop-up, one of its
// keyboard shortcuts (`commands`), or the end of a sign-in window
// (`identity.launchWebAuthFlow`). Nea opens this page out of sight with the
// address of the tab on screen (for a shortcut, also the name of the
// command; for a sign-in, the number of the flow and its result or error);
// the service worker gives it to the extension (extension_shim.js), and the
// page closes.
const params = new URLSearchParams(location.search);
const url = params.get('url') ?? '';
const command = params.get('command');
const flow = params.get('auth');
let message;
if (flow !== null) {
  message = { neaAuth: { id: Number(flow), url: params.get('result') ?? undefined, error: params.get('error') ?? undefined } };
} else {
  message = command === null ? { neaAction: url } : { neaCommand: { name: command, url } };
}
chrome.runtime.sendMessage(message, () => {
  void chrome.runtime.lastError;
  window.close();
});
