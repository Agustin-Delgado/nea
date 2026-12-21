// Nea: loaded before the code of a store extension (extension_shim.rs).
//
// The engine (WebView2) gives every tab a window of its own, of type
// "popup", and keeps no tab groups. An extension made for Chrome then finds
// no normal window, cannot group a tab, and gets nothing back from
// tabs.create and windows.create. Here the extension sees one normal window
// with every tab in it, tab groups are kept for it (in storage.session, so
// they outlive a service worker restart), the new tab is given back, and
// tabs.captureVisibleTab (which never ends in the engine) takes the picture
// through the debugger.
//
// Nea shows the pop-up of the extension in a bubble: a view of its own,
// which the engine counts as one more tab. Here it is no tab, as in Chrome,
// and the tab under the bubble is the active one ("the pop-up", below).
//
// The engine draws a tab only while its view is visible, and Nea hides the
// view of every tab out of sight. A page that records a tab (getUserMedia
// with a desktop source, getDisplayMedia, tabCapture) tells Nea when it
// starts and when it ends ("recordings", below): Nea finds the recorded
// tab and keeps it drawn (capture.rs).
//
// The engine has no toolbar. What the extension sets on its button (icon,
// title, badge, enabled) is told to Nea, which draws the button ("the
// look of the button", below). The errors of the extension are told too
// ("errors", below): Settings shows them.
//
// Two rules for all of this file. It takes every global it needs once, at
// its start: an extension can lock its globals later (LavaMoat), and a
// read of `TextEncoder` then throws. And it never throws into the
// extension: when a part of it fails, the engine's own call answers.
(() => {
  const G = globalThis;
  let c;
  try {
    c = G.chrome;
    if (!c?.runtime?.id || G.__neaShim) return;
    G.__neaShim = true;
  } catch {
    return;
  }
  const { Object, Array, Promise, JSON, Date, Math, Set, Map, WeakSet, Number, String, Error, Uint8Array, TextEncoder, URL, console, crypto, navigator, location, btoa } = G;
  const setTimeout = G.setTimeout.bind(G);
  const setInterval = G.setInterval.bind(G);
  const clearInterval = G.clearInterval.bind(G);
  const listen = G.addEventListener?.bind(G);
  const inWorker = typeof G.ServiceWorkerGlobalScope === 'function' && G instanceof G.ServiceWorkerGlobalScope;
  const subtle = crypto?.subtle;

  try {
    // A secret of this run of Nea (extension_shim.rs): pages cannot read it.
    const TOKEN = '__NEA_TOKEN__';
    const ME = c.runtime.id;
    const manifest = c.runtime.getManifest();
    const MV3 = manifest.manifest_version >= 3;
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const within = (promise, ms) => Promise.race([promise, sleep(ms).then(() => undefined)]);
    // Signed with this run's key (HMAC): the page sees the message, but
    // cannot make one or change it. chrome.webview is only in the page's
    // own world.
    let key = null;
    const encoder = new TextEncoder();
    async function sign(body) {
      key ??= await subtle.importKey('raw', encoder.encode(TOKEN), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
      const mac = new Uint8Array(await subtle.sign('HMAC', key, encoder.encode(body)));
      return [...mac].map((b) => b.toString(16).padStart(2, '0')).join('');
    }
    const signed = async (message) => {
      const body = JSON.stringify({ ...message, at: Date.now() });
      return { nea: await sign(body), body };
    };

    // ---------- messages of this file ----------

    // The parts of an extension (worker, pages) talk with runtime messages.
    // The ones of this file have one key each, and the extension never
    // sees them: its listeners are wrapped below, and `heard` gets them
    // from a listener added before that.
    const OWN = ['neaAction', 'neaCommand', 'neaPopup', 'neaWinBounds', 'neaCapture', 'neaTell', 'neaHello', 'neaPanel', 'neaAuth'];
    const isOwn = (message) => {
      if (!message || typeof message !== 'object') return false;
      for (const name of OWN) if (message[name] !== undefined) return true;
      return false;
    };
    // Key -> what to do with its value: (value, sender, reply) => true when
    // the answer comes later.
    const heard = {};
    try {
      c.runtime.onMessage.addListener((message, sender, reply) => {
        try {
          for (const name of OWN) {
            if (message?.[name] !== undefined) return heard[name]?.(message[name], sender, reply) === true;
          }
        } catch {}
        return false;
      });
    } catch {}
    // Never fails: no answer is `undefined`. The callback form also works
    // in a manifest of version 2, which gives no promise.
    const sendOwn = (message) =>
      new Promise((resolve) => {
        try {
          c.runtime.sendMessage(message, (answer) => {
            void c.runtime.lastError;
            resolve(answer);
          });
        } catch {
          resolve(undefined);
        }
      });

    // ---------- events ----------

    // Listeners of an engine event get what the engine sends, mapped; `fire`
    // calls them for what only this file knows (a tab joins a group). An
    // event that `map` gives nothing for is not told (one of a pop-up).
    // When `map` fails, the listener gets what the engine sent.
    function wrapEvent(event, map) {
      if (!event?.addListener) return () => {};
      const add = event.addListener.bind(event);
      const remove = event.removeListener.bind(event);
      const has = event.hasListener.bind(event);
      const wrapped = new Map();
      event.addListener = (fn, ...rest) => {
        if (typeof fn !== 'function' || wrapped.has(fn)) return add(wrapped.get(fn) ?? fn, ...rest);
        const w = function (...args) {
          let mapped = args;
          try {
            mapped = map(args);
          } catch {}
          if (mapped) return fn.apply(this, mapped);
        };
        wrapped.set(fn, w);
        add(w, ...rest);
      };
      event.removeListener = (fn) => {
        remove(wrapped.get(fn) ?? fn);
        wrapped.delete(fn);
      };
      event.hasListener = (fn) => has(wrapped.get(fn) ?? fn);
      return (...args) => {
        for (const fn of wrapped.keys()) {
          try {
            fn(...args);
          } catch (e) {
            console.error(e);
          }
        }
      };
    }
    // What a pop-up sends has no tab ("the pop-up", below).
    let fixSender = (sender) => sender;
    try {
      wrapEvent(c.runtime.onMessage, ([message, sender, reply]) => (isOwn(message) ? null : [message, fixSender(sender), reply]));
    } catch {}

    // ---------- Nea ----------

    // A page in a view of Nea (a tab, the pop-up bubble) tells Nea itself:
    // chrome.webview.postMessage. The worker and a page with no view (an
    // offscreen document) tell through the page of a tab
    // (scripting.executeScript), else through a page of the extension that
    // is open ("neaTell").
    const direct = !!c.webview?.postMessage;
    // A page that sleeps answers nothing: its script waits, and the time
    // limit ends it. Never fails.
    const run = (tabId, func, args = [], ms = 400) => {
      try {
        return within(
          c.scripting
            ?.executeScript({ target: { tabId }, func, args })
            .then((r) => r?.[0]?.result)
            .catch(() => undefined),
          ms,
        );
      } catch {
        return Promise.resolve(undefined);
      }
    };
    async function tell(tabId, message) {
      // An extension without the "scripting" permission (Screen Recorder)
      // cannot reach a page: Nea is not told this way.
      try {
        if (!c.scripting) return undefined;
        const letter = await signed(message);
        return await within(
          c.scripting
            .executeScript({
              target: { tabId },
              world: 'MAIN',
              func: (m) => {
                if (!window.chrome?.webview) return false;
                window.chrome.webview.postMessage(m);
                return true;
              },
              args: [letter],
            })
            .then((r) => r?.[0]?.result)
            .catch(() => undefined),
          400,
        );
      } catch {
        return undefined;
      }
    }
    // Nea learns which of its tabs each engine tab is.
    const introduce = (tabId) => tell(tabId, { tab: tabId });

    // The tabs to tell through, best first ("tabs", below, fills it).
    let reachable = async () => [];
    let lastTold;
    // Tells Nea from this part of the extension. `tab`: the engine tab the
    // message is about; told through its own page, Nea also learns which
    // of its tabs it is ("via").
    async function deliver(message, tab) {
      try {
        if (direct) {
          c.webview.postMessage(await signed(message));
          return true;
        }
        if (!c.scripting) return false;
        if (typeof tab === 'number' && (await tell(tab, { ...message, via: tab }))) return true;
        if (lastTold !== undefined && lastTold !== tab && (await tell(lastTold, message))) return true;
        for (const id of await reachable()) {
          if (id === tab || id === lastTold) continue;
          if (await tell(id, message)) {
            lastTold = id;
            return true;
          }
        }
        lastTold = undefined;
      } catch {}
      return false;
    }
    const post = async (message, tab) => (await deliver(message, tab)) || (await within(sendOwn({ neaTell: message }), 1000)) === true;
    // The worker said itself why it did not start: no page says it again.
    let startTold = false;
    heard.neaTell = (message, _sender, reply) => {
      if (!direct && !c.scripting) return false;
      if (message?.error?.kind === 'start') startTold = true;
      deliver(message).then(reply, () => reply(false));
      return true;
    };

    // What waits to be told: the look of the button and the errors. Sent a
    // short time after the first change, together. When Nea cannot be
    // reached (no page of a tab that this extension may run a script in,
    // and no page of its own open), it waits for a sign that it can: a tab
    // that ends a load, a page of the extension that opens. No timer runs
    // while nothing changes.
    const outbox = { look: new Map(), errors: new Map() };
    let flushing = null;
    let waitUntil = 0;
    function kick(now = false) {
      if (now) waitUntil = 0;
      if (flushing || Date.now() < waitUntil) return;
      flushing = setTimeout(async () => {
        try {
          if (!(await flush())) waitUntil = Date.now() + 5000;
        } catch {}
        flushing = null;
        if (waitUntil === 0 && (outbox.look.size || [...outbox.errors.values()].some((e) => e.more > 0))) kick();
      }, 120);
    }
    async function flush() {
      for (const [tab, patch] of [...outbox.look]) {
        outbox.look.delete(tab);
        const state = { ...patch, tab: tab === '*' ? null : tab };
        if (tab !== '*' && !direct) state.url = await tabUrl(tab);
        if (!(await post({ ext: ME, look: state }, tab === '*' ? undefined : tab))) {
          // Not told: it waits, under what changed meanwhile.
          outbox.look.set(tab, { ...patch, ...outbox.look.get(tab) });
          return false;
        }
      }
      for (const entry of outbox.errors.values()) {
        if (!entry.more) continue;
        const count = entry.more;
        entry.more = 0;
        if (!(await post({ ext: ME, error: { ...entry.what, count } }))) {
          entry.more += count;
          return false;
        }
      }
      return true;
    }
    // The address of a tab, for Nea to know the tab by when no page of it
    // can tell: only what the engine lets this extension see.
    const tabsGet = c.tabs?.get?.bind(c.tabs);
    const tabUrl = (tab) =>
      new Promise((resolve) => {
        try {
          tabsGet(tab, (found) => {
            void c.runtime.lastError;
            resolve(found?.url || undefined);
          });
        } catch {
          resolve(undefined);
        }
      });
    heard.neaHello = (_hello, _sender, reply) => {
      kick(true);
      // Only the worker answers: a page that gets no answer knows that
      // the worker is not there.
      if (inWorker) reply('worker');
      return false;
    };
    // A page of the extension in a view of Nea can pass the word on.
    const hello = direct && G.top === G ? sendOwn({ neaHello: 1 }) : null;

    // ---------- errors ----------

    // What fails in this part of the extension, for Settings: an uncaught
    // exception, a promise refused with no handler, console.error, and a
    // call of an API that Nea does not have. Each one is told one time;
    // a repeat only adds to its count.
    const WHERE = inWorker ? 'worker' : 'page';
    const cut = (text, most) => (text.length > most ? `${text.slice(0, most - 1)}…` : text);
    const FRAME = /(chrome-extension:\/\/[a-p]{32}\/[^\s)]*?):(\d+)(?::\d+)?\)?\s*$/;
    // The two files that Nea adds: an error never belongs to them.
    const NEA_FILE = /\/nea-(shim|sw)\.js$/;
    // The first line of a stack that is not of Nea's files: [file, line].
    function origin(stack) {
      for (const text of String(stack ?? '').split('\n')) {
        const found = FRAME.exec(text);
        if (found && !NEA_FILE.test(found[1])) return [found[1], Number(found[2])];
      }
      return [undefined, undefined];
    }
    const words = (value) => {
      if (typeof value === 'string') return value;
      if (value instanceof Error) return `${value.name}: ${value.message}`;
      try {
        const text = JSON.stringify(value);
        if (text !== undefined && text !== '{}') return text;
      } catch {}
      return String(value?.message ?? value);
    };
    function report(kind, text, file, line) {
      try {
        const own = c.runtime.getURL('');
        file = typeof file === 'string' && file.startsWith(own) ? file.slice(own.length) : undefined;
        text = cut(String(text), 600);
        const name = `${kind}\n${text}\n${file}\n${line}`;
        let entry = outbox.errors.get(name);
        if (!entry) {
          // Many different errors: the first ones tell enough.
          if (outbox.errors.size >= 40) return;
          entry = { what: { kind, text, file, line: Number(line) || undefined, where: WHERE }, more: 0 };
          outbox.errors.set(name, entry);
        }
        entry.more++;
        kick();
      } catch {}
    }
    try {
      // The wrapper of the worker (nea-sw.js) throws again the error of the
      // worker's first run, and the event then names the wrapper: the
      // error's own stack has the extension's file and line.
      listen?.('error', (event) => {
        let [file, line] = [event?.filename, event?.lineno];
        if (typeof file !== 'string' || NEA_FILE.test(file.split('?')[0])) [file, line] = origin(event?.error?.stack);
        report('exception', event?.message ?? 'Error', file, line);
      });
      listen?.('unhandledrejection', (event) => {
        const reason = event?.reason;
        const [file, line] = origin(reason?.stack);
        report('rejection', words(reason), file, line);
      });
      const error = console.error;
      if (typeof error === 'function') {
        console.error = function (...args) {
          try {
            const [file, line] = origin(args.find((a) => a instanceof Error)?.stack ?? new Error().stack);
            report('console', args.map(words).join(' '), file, line);
          } catch {}
          return error.apply(this, args);
        };
      }
    } catch {}
    // The wrapper of the worker (nea-sw.js) calls this when the worker of
    // the extension fails at its start. The worker ends at once, so the
    // error is also kept for the next part of the extension that starts.
    const FAILED = '__neaFailed:';
    try {
      Object.defineProperty(G, '__neaWorkerFailed', {
        value: (e) => {
          try {
            const [file, line] = origin(e?.stack);
            const what = { kind: 'start', text: cut(words(e), 600), file: file?.slice(c.runtime.getURL('').length), line, where: 'worker' };
            c.storage?.session?.set({ [FAILED + Date.now()]: what }, () => void c.runtime.lastError);
            void sendOwn({ neaTell: { ext: ME, error: { ...what, count: 1 } } });
          } catch {}
        },
      });
    } catch {}
    // An error kept by a worker that ended: told now, by a page.
    if (direct) {
      try {
        const area = c.storage?.session;
        area?.getKeys?.((names) => {
          void c.runtime.lastError;
          const kept = (names ?? []).filter((name) => name.startsWith(FAILED));
          if (!kept.length) return;
          area.get(kept, (found) => {
            void c.runtime.lastError;
            area.remove(kept, () => void c.runtime.lastError);
            for (const what of Object.values(found ?? {})) {
              const name = `start\n${what?.text}`;
              if (!what?.text || outbox.errors.has(name)) continue;
              outbox.errors.set(name, { what, more: 1 });
              startTold = true;
            }
            kick();
          });
        });
      } catch {}
    }
    // A worker that fails at its first run ends before it can keep or
    // tell why, and the engine does not start it again. The hello of a
    // page then gets no answer: the page tells that much. A worker that
    // starts takes far less than this.
    if (hello && manifest.background?.service_worker) {
      within(hello, 10000)
        .then((answer) => {
          if (answer === 'worker' || startTold) return;
          const text = 'The service worker does not answer: it did not start, or it failed at its start.';
          outbox.errors.set(`start\n${text}`, { what: { kind: 'start', text, where: 'worker' }, more: 1 });
          kick();
        })
        .catch(() => {});
    }

    // What an extension made for Chrome can call and Nea does not have.
    // Told one time for each part of the extension, with the name of the API.
    const noted = new Set();
    const note = (api, why) => {
      if (noted.has(api)) return;
      noted.add(api);
      report('api', `${api}: ${why}`);
    };
    // A function of the engine, with a note at its first call.
    const noteCall = (ns, name, api, why, when = () => true) => {
      try {
        const real = ns?.[name];
        if (typeof real !== 'function') return;
        ns[name] = function (...args) {
          try {
            if (when(args)) note(api, why);
          } catch {}
          return real.apply(ns, args);
        };
      } catch {}
    };
    const ENGINE_DATA = "answers with the data of the engine, not with Nea's";
    for (const name of ['bookmarks', 'history', 'downloads', 'topSites', 'sessions']) {
      try {
        const ns = c[name];
        if (!ns) continue;
        for (const fn of Object.keys(ns)) noteCall(ns, fn, name, ENGINE_DATA);
      } catch {}
    }
    noteCall(c.identity, 'getAuthToken', 'identity.getAuthToken', 'the engine has no Google account to sign in with');
    for (const ns of [c.action, c.browserAction, c.pageAction]) noteCall(ns, 'setPopup', 'action.setPopup', 'Nea opens the pop-up that the manifest names');
    // `commands.getAll()` answers with the shortcuts in force in Nea: the
    // app writes them (Settings can change them) into nea-commands.json,
    // beside the manifest. The engine knows none of them. With no file (an
    // unpacked extension, or one with no command) the engine's answer stands.
    try {
      const real = c.commands?.getAll;
      if (typeof real === 'function') {
        const ask = async () => {
          const answer = await fetch(c.runtime.getURL('nea-commands.json'), { cache: 'no-store' });
          if (!answer.ok) throw new Error('no file');
          const list = await answer.json();
          if (!Array.isArray(list)) throw new Error('bad file');
          return list;
        };
        c.commands.getAll = function (callback) {
          const result = ask().catch(() => new Promise((resolve) => real.call(c.commands, resolve)));
          if (typeof callback !== 'function') return result;
          result.then((list) => callback(list));
        };
      }
    } catch {}
    for (const event of ['onInputStarted', 'onInputChanged', 'onInputEntered']) {
      noteCall(c.omnibox?.[event], 'addListener', 'omnibox', 'the field of Nea has no keywords of extensions');
    }
    // A permission of the manifest with no API in the engine (userScripts
    // needs a switch that Nea does not have): told at its first read.
    // Not for an optional permission: its API comes when the person
    // gives it.
    const GATED = ['userScripts', 'sidePanel', 'tabGroups', 'readingList', 'tabCapture', 'desktopCapture', 'pageCapture', 'offscreen', 'proxy', 'privacy', 'contentSettings', 'search', 'tts', 'gcm', 'fontSettings', 'browsingData'];
    try {
      for (const name of manifest.permissions ?? []) {
        if (!GATED.includes(name) || c[name] !== undefined) continue;
        Object.defineProperty(c, name, {
          configurable: true,
          get() {
            note(name, 'the engine does not have this API');
            return undefined;
          },
        });
      }
    } catch {}

    // ---------- recordings ----------

    // A page of the extension in a tab tells Nea itself. A page with no view
    // (an offscreen document) asks the other parts of the extension to pass
    // the word on ("neaCapture", below).
    const media = navigator?.mediaDevices;
    if (media) {
      const PAGE = [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, '0')).join('');
      // How often a page that records says so, and how often a call with no
      // answer yet says "start" again (capture.rs: BEAT_EVERY, START_AGAIN_EVERY).
      const BEAT_MS = Number('__NEA_BEAT_MS__');
      const START_AGAIN_MS = Number('__NEA_START_AGAIN_MS__');
      // Nea hears the pages of its tabs. The page of a pop-up is in a bubble,
      // which is no tab.
      const ownTab = direct && !G.__neaPopup;
      const say = async (state) => {
        const message = { capture: state, page: PAGE };
        try {
          if (ownTab) c.webview.postMessage(await signed(message));
          else await sendOwn({ neaCapture: message });
        } catch {}
      };
      // The live tracks of the recordings, and the calls that did not answer yet.
      const tracks = new Set();
      let calls = 0;
      let beat = null;
      let again = null;
      const settle = () => {
        const live = calls > 0 || tracks.size > 0;
        if (live && beat === null) {
          beat = setInterval(() => void say('live'), BEAT_MS);
        } else if (!live && beat !== null) {
          clearInterval(beat);
          beat = null;
          void say('end');
        }
      };
      const drop = (track) => {
        if (tracks.delete(track)) settle();
      };
      const watch = (stream) => {
        for (const track of stream?.getTracks?.() ?? []) {
          if (track.readyState !== 'live' || tracks.has(track)) continue;
          tracks.add(track);
          track.addEventListener('ended', () => drop(track));
        }
      };
      // Before the engine is asked: Nea looks for the recorded tab from now,
      // and again while the call waits (the person picks a tab in the
      // engine's list). Nea gives no answer, so the wait is only for the
      // message to leave.
      const begin = async () => {
        calls++;
        again ??= setInterval(() => void say('start'), START_AGAIN_MS);
        settle();
        await within(say('start'), 300);
      };
      const end = () => {
        calls--;
        if (calls === 0 && again !== null) {
          clearInterval(again);
          again = null;
        }
        settle();
      };
      const recorded = async (call) => {
        try {
          await begin();
        } catch {}
        try {
          const stream = await call();
          watch(stream);
          return stream;
        } finally {
          end();
        }
      };
      const SOURCES = ['desktop', 'tab', 'screen', 'system'];
      const isRecording = (constraints) =>
        [constraints?.video, constraints?.audio].some((kind) => SOURCES.includes(kind?.mandatory?.chromeMediaSource ?? kind?.chromeMediaSource));
      try {
        const proto = Object.getPrototypeOf(media);
        const getUserMedia = proto.getUserMedia;
        const getDisplayMedia = proto.getDisplayMedia;
        if (typeof getUserMedia === 'function') {
          proto.getUserMedia = function (...args) {
            if (!isRecording(args[0])) return getUserMedia.apply(this, args);
            return recorded(() => getUserMedia.apply(this, args));
          };
          // The old form, with callbacks.
          const old = navigator.webkitGetUserMedia;
          if (typeof old === 'function') {
            navigator.webkitGetUserMedia = function (constraints, ok, failed) {
              if (!isRecording(constraints)) return old.call(this, constraints, ok, failed);
              recorded(() => getUserMedia.call(media, constraints)).then(ok, failed);
            };
          }
        }
        if (typeof getDisplayMedia === 'function') {
          proto.getDisplayMedia = function (...args) {
            return recorded(() => getDisplayMedia.apply(this, args));
          };
        }
        if (typeof c.tabCapture?.capture === 'function') {
          const capture = c.tabCapture.capture.bind(c.tabCapture);
          c.tabCapture.capture = (options, callback) => {
            begin().then(() =>
              capture(options, (stream) => {
                watch(stream);
                end();
                // Inside the engine's own callback: runtime.lastError is still there.
                callback?.(stream);
              }),
            );
          };
        }
        // stop() sends no "ended" event, and a copy of a track is a track.
        const track = G.MediaStreamTrack?.prototype;
        if (track) {
          const stop = track.stop;
          track.stop = function (...args) {
            const result = stop.apply(this, args);
            drop(this);
            return result;
          };
          const clone = track.clone;
          track.clone = function (...args) {
            const copy = clone.apply(this, args);
            if (tracks.has(this)) watch({ getTracks: () => [copy] });
            return copy;
          };
        }
        const streams = G.MediaStream?.prototype;
        if (streams) {
          const clone = streams.clone;
          streams.clone = function (...args) {
            const copy = clone.apply(this, args);
            if (this.getTracks().some((t) => tracks.has(t))) watch(copy);
            return copy;
          };
        }
        // The page goes away: its recordings end with it. When this message
        // does not leave in time, Nea ends them itself (the tab closed, or
        // no word for some time).
        listen?.('pagehide', (event) => {
          if (beat === null || event.persisted) return;
          clearInterval(beat);
          clearInterval(again);
          beat = again = null;
          void say('end');
        });
      } catch (e) {
        console.warn('Nea: recordings are not watched', e);
      }
    }
    // The word of a page with no view, passed on: by a page of the extension
    // in a tab, or by the worker through the page of a tab on screen.
    let passOn = null;
    heard.neaCapture = (told) => {
      if (direct && !G.__neaPopup) void signed(told).then((m) => c.webview.postMessage(m)).catch(() => {});
      else void passOn?.(told)?.catch?.(() => {});
      return false;
    };

    // ---------- the look of the button ----------

    // The engine keeps what the extension sets on its button, and its own
    // getters answer it (getBadgeText, getTitle, isEnabled…), also after
    // the worker starts again. It draws nothing: Nea draws the button, so
    // each change is told to Nea. `tabId` given: for that tab only.
    const sentLook = new Map();
    function look(tabId, patch) {
      try {
        const tab = typeof tabId === 'number' ? tabId : '*';
        // The same value again (a blocker sets its count at each request).
        const text = JSON.stringify(patch);
        const [name] = Object.keys(patch);
        if (sentLook.get(`${tab}:${name}`) === text) return;
        if (sentLook.size > 2000) sentLook.clear();
        sentLook.set(`${tab}:${name}`, text);
        if (outbox.look.size >= 300 && !outbox.look.has(tab)) return;
        outbox.look.set(tab, { ...outbox.look.get(tab), ...patch });
        kick();
      } catch {}
    }
    // The size Nea draws best: the smallest of 32 pixels or more, else the
    // largest.
    const bestSize = (sizes) => {
      const sorted = sizes.map(Number).filter((n) => n > 0).sort((a, b) => a - b);
      return sorted.find((n) => n >= 32) ?? sorted[sorted.length - 1];
    };
    // Pixels as Nea reads them: RGBA in base64, 64 pixels wide at most
    // (a larger picture is made smaller by a whole factor).
    function pixels(image) {
      const { width, height, data } = image ?? {};
      if (!(width > 0 && height > 0) || data?.length !== width * height * 4) return undefined;
      const by = Math.ceil(Math.max(width, height) / 64);
      const w = Math.floor(width / by);
      const h = Math.floor(height / by);
      if (!w || !h) return undefined;
      let out = data;
      if (by > 1) {
        out = new Uint8Array(w * h * 4);
        for (let y = 0; y < h; y++) {
          for (let x = 0; x < w; x++) {
            const sum = [0, 0, 0, 0];
            for (let dy = 0; dy < by; dy++) {
              for (let dx = 0; dx < by; dx++) {
                const at = ((y * by + dy) * width + x * by + dx) * 4;
                for (let k = 0; k < 4; k++) sum[k] += data[at + k];
              }
            }
            for (let k = 0; k < 4; k++) out[(y * w + x) * 4 + k] = sum[k] / (by * by);
          }
        }
      }
      let text = '';
      for (let at = 0; at < out.length; at += 0x6000) text += String.fromCharCode.apply(null, out.subarray(at, at + 0x6000));
      return { w, h, rgba: btoa(text) };
    }
    // The icon of a setIcon call: a file of the extension, or pixels.
    // `undefined`: nothing that Nea can read, so the icon stays.
    function iconOf(details) {
      let { path, imageData } = details ?? {};
      if (imageData) {
        if (typeof imageData.width !== 'number') imageData = imageData[bestSize(Object.keys(imageData))];
        return pixels(imageData);
      }
      if (path && typeof path === 'object') path = path[bestSize(Object.keys(path))];
      if (typeof path !== 'string' || !path) return undefined;
      // As the engine reads it: from the address of this part of the extension.
      const url = new URL(path, location.href);
      const own = c.runtime.getURL('');
      return url.href.startsWith(own) ? { path: decodeURIComponent(url.pathname).replace(/^\/+/, '') } : undefined;
    }
    const tabOf = (details) => (typeof details?.tabId === 'number' ? details.tabId : undefined);
    for (const button of [c.action, c.browserAction, c.pageAction]) {
      if (!button) continue;
      // After the engine's own call, which answers the extension: what
      // was set, read for Nea.
      const after = (name, read) => {
        try {
          const real = button[name];
          if (typeof real !== 'function') return;
          button[name] = function (...args) {
            const result = real.apply(button, args);
            try {
              read(...args);
            } catch {}
            return result;
          };
        } catch {}
      };
      // A colour as the engine keeps it ([r, g, b, a]): a name or "#rgb"
      // is read back from the engine.
      const colour = (getter, field) => (details) => {
        const tab = tabOf(details);
        const given = details?.color;
        if (Array.isArray(given)) return look(tab, { [field]: given.slice(0, 4).map(Number) });
        if (given === null || given === undefined) return look(tab, { [field]: null });
        button[getter]?.(tab === undefined ? {} : { tabId: tab }, (found) => {
          void c.runtime.lastError;
          if (Array.isArray(found)) look(tab, { [field]: found.slice(0, 4).map(Number) });
        });
      };
      after('setTitle', (details) => look(tabOf(details), { title: details?.title ? cut(String(details.title), 300) : null }));
      after('setBadgeText', (details) => {
        const text = details?.text;
        look(tabOf(details), { badge: text === null || text === undefined ? null : cut(String(text), 8) });
      });
      after('setBadgeBackgroundColor', colour('getBadgeBackgroundColor', 'badgeColor'));
      after('setBadgeTextColor', colour('getBadgeTextColor', 'textColor'));
      after('enable', (tabId) => look(typeof tabId === 'number' ? tabId : undefined, { enabled: true }));
      after('disable', (tabId) => look(typeof tabId === 'number' ? tabId : undefined, { enabled: false }));
      // A page action shows on the tabs it is shown for.
      after('show', (tabId) => look(typeof tabId === 'number' ? tabId : undefined, { enabled: true }));
      after('hide', (tabId) => look(typeof tabId === 'number' ? tabId : undefined, { enabled: false }));
      after('setIcon', (details) => {
        const icon = iconOf(details);
        if (icon) look(tabOf(details), { icon });
      });
    }

    // A tab that loads again or closes: what was set for it is gone. Nea
    // sees the load and the close itself, so nothing is told. After a
    // load, the same value set again is told again; what waits to be told
    // stays (an extension sets its badge while the page loads).
    function forgetLook(tab, closed) {
      try {
        for (const name of [...sentLook.keys()]) if (name.startsWith(`${tab}:`)) sentLook.delete(name);
        if (closed) outbox.look.delete(tab);
      } catch {}
    }

    // The windows and the tabs are changed for a manifest of version 3
    // only: version 2 gives no promises, and the engine's own answers stay.
    if (!c.tabs || !c.windows || !MV3) return;

    // ---------- callbacks ----------

    // An error that the extension must get: one that the engine gave, or
    // one that this file made on purpose (`fail`). Any other error is a
    // failure of this file.
    const meant = new WeakSet();
    const mark = (e) => {
      try {
        if (e && typeof e === 'object') meant.add(e);
      } catch {}
      return e;
    };
    const fail = (text) => mark(new Error(text));
    const engine =
      (fn) =>
      (...args) => {
        try {
          const result = fn(...args);
          return typeof result?.then === 'function' ? result.then(undefined, (e) => Promise.reject(mark(e))) : result;
        } catch (e) {
          throw mark(e);
        }
      };

    const WINDOW = 1;
    const NONE = -1;
    const KEY = '__neaTabGroups';
    const COLORS = ['grey', 'blue', 'red', 'yellow', 'green', 'pink', 'purple', 'cyan', 'orange'];
    const NEW_TAB = /^(chrome|edge):\/\/newtab\/?$/i;
    const bind = (ns, names) => Object.fromEntries(names.filter((n) => typeof ns?.[n] === 'function').map((n) => [n, engine(ns[n].bind(ns))]));
    const tabs = bind(c.tabs, ['query', 'get', 'create', 'update', 'remove', 'captureVisibleTab', 'getCurrent']);
    const windows = bind(c.windows, ['getLastFocused']);
    const runtime = bind(c.runtime, ['sendMessage']);
    const action = bind(c.action, ['openPopup']);
    const panel = bind(c.sidePanel, ['open', 'setOptions', 'getOptions', 'setPanelBehavior']);
    const debug = bind(c.debugger, ['sendCommand']);

    // ---------- Nea ----------

    // Whether the page of a tab is on screen. Nea parks a sleeping view 1 px
    // high, where the page still says it is visible.
    const onScreen = (tabId, ms) => run(tabId, () => document.visibilityState === 'visible' && innerHeight > 2, [], ms);

    // The tabs whose page is on screen. When no page answers in time (a busy
    // one), the last one seen on screen.
    let shown = { at: 0, ids: new Set() };
    let lastShown = null;
    async function shownTabs() {
      if (Date.now() - shown.at < 300) return shown.ids;
      const all = (await tabs.query({})).filter((t) => !isPopup(t.id) && winOfTab(t.id) === undefined);
      const states = await Promise.all(all.map((t) => onScreen(t.id, 1000)));
      let ids = new Set(all.filter((t, i) => states[i] === true).map((t) => t.id));
      // A page of this extension beside a site (its side panel) is not the
      // tab it acts on: the site is.
      const own = c.runtime.getURL('');
      const sites = all.filter((t) => ids.has(t.id) && !(t.url ?? '').startsWith(own)).map((t) => t.id);
      if (sites.length) ids = new Set(sites);
      if (ids.size) lastShown = [...ids][0];
      else if (all.some((t) => t.id === lastShown)) ids.add(lastShown);
      shown = { at: Date.now(), ids };
      return shown.ids;
    }

    // Brings a tab on screen and waits until it is: an extension acts on it,
    // and a tab out of sight (or asleep) draws nothing.
    async function show(tabId) {
      // A pop-up window is on screen by itself.
      if (winOfTab(tabId) !== undefined) return;
      if (shown.ids.has(tabId) && Date.now() - shown.at < 2000) return;
      if ((await shownTabs()).has(tabId)) return;
      const message = { show: tabId };
      await introduce(tabId);
      const asked = await tell(tabId, message);
      if (!asked) await Promise.all([...shown.ids].map((id) => tell(id, message)));
      for (let i = 0; i < 20; i++) {
        await sleep(100);
        if ((await onScreen(tabId, 300)) === true) {
          lastShown = tabId;
          shown = { at: Date.now(), ids: new Set([tabId]) };
          return;
        }
      }
    }

    passOn = async (message) => {
      for (const id of await shownTabs()) {
        if (await tell(id, message)) return;
      }
    };
    reachable = async () => [...(await shownTabs())];

    // ---------- the pop-up ----------

    // In the page of a bubble, Nea leaves `__neaPopup` before any script
    // (bubble.rs): what it knows of the tab under the bubble. The page finds
    // its own engine tab id and keeps it, with the tab under it, in
    // storage.session: one key for each pop-up, so that the worker and the
    // other pages of the extension know them too. Without the "storage"
    // permission the pop-up tells them in a message, before each message of
    // its own: a worker that started again meanwhile then knows too.
    const POPUP = '__neaPopup:';
    const hint = G.__neaPopup ?? null;
    // The engine tab id of this page, when it is the page of a bubble.
    let me = null;
    // Engine tab id of each open pop-up -> { under, url, title }.
    let popups = {};
    const isPopup = (id) => id !== undefined && (id === me || popups[id] !== undefined);
    // "activeTab": a click on the button lets the extension read the tab
    // under its pop-up. The engine has no button to click, so Nea tells.
    const mayReadUnder = (c.runtime.getManifest().permissions ?? []).includes('activeTab');
    // Asked before all else: the engine still has the page under the bubble
    // as the window focused last. The bubble gets the keyboard later.
    const focusedAtStart = hint && windows.getLastFocused ? windows.getLastFocused().catch(() => null) : null;

    async function loadPopups() {
      try {
        const area = c.storage.session;
        const keys = area.getKeys ? (await area.getKeys()).filter((k) => k.startsWith(POPUP)) : null;
        const kept = keys && !keys.length ? {} : await area.get(keys);
        const found = {};
        for (const [key, value] of Object.entries(kept)) {
          if (key.startsWith(POPUP)) found[key.slice(POPUP.length)] = value;
        }
        if (me !== null && popups[me]) found[me] = popups[me];
        popups = found;
      } catch {}
    }
    const popupsLoaded = loadPopups();
    const shared = !!c.storage?.session;
    const announce = () => (shared || me === null ? undefined : sendOwn({ neaPopup: { id: me, ...popups[me] } }));
    heard.neaPopup = (told) => {
      if (typeof told.id === 'number' && told.id !== me) popups[told.id] = { under: told.under, url: told.url, title: told.title };
      return false;
    };

    function forgetPopup(id) {
      if (popups[id] === undefined || id === me) return;
      delete popups[id];
      c.storage?.session?.remove(POPUP + id).catch(() => {});
    }

    // The tab under the bubble, from the most certain sign to the least:
    // the id that Nea knows, the address, the window focused last.
    async function tabUnder(others, h = hint) {
      if (others.some((t) => t.id === h.tab)) return h.tab;
      const same = h.url ? others.filter((t) => t.url === h.url) : [];
      if (same.length === 1) return same[0].id;
      const pool = same.length ? same : others;
      const focused = (await focusedAtStart)?.id;
      return (pool.find((t) => t.windowId === focused) ?? pool[0])?.id;
    }

    // Done before the first answer of tabs.query in this page.
    const registered = (async () => {
      if (!hint || !tabs.getCurrent) return;
      try {
        await popupsLoaded;
        const mine = await tabs.getCurrent();
        if (!mine) return;
        const others = (await tabs.query({})).filter((t) => t.id !== mine.id && popups[t.id] === undefined);
        const under = await tabUnder(others);
        me = mine.id;
        popups[me] = { under, url: hint.url, title: hint.title };
        await c.storage?.session?.set({ [POPUP + me]: popups[me] }).catch(() => {});
        await announce();
      } catch {}
    })();

    // The side panel stays while the tab beside it changes: Nea tells which
    // tab it is now, and the panel (and every other part of the extension,
    // through storage.session) takes it as the tab under it.
    if (hint?.panel) {
      try {
        Object.defineProperty(G, '__neaPanelUnder', {
          value: async (told) => {
            await registered;
            if (me === null || !told) return;
            const others = (await tabs.query({})).filter((t) => t.id !== me && popups[t.id] === undefined);
            const under = await tabUnder(others, told);
            popups[me] = { under, url: told.url, title: told.title };
            await c.storage?.session?.set({ [POPUP + me]: popups[me] }).catch(() => {});
            await announce();
            shown = { at: 0, ids: new Set() };
          },
        });
      } catch {}
    }

    // ---------- groups ----------

    let state = { groups: {}, member: {}, next: 1 };
    const ready = (async () => {
      try {
        const saved = (await c.storage.session.get(KEY))[KEY];
        if (saved) state = saved;
      } catch {}
    })();
    const save = () => c.storage?.session?.set({ [KEY]: state }).catch(() => {});
    try {
      c.storage.onChanged.addListener((changes, area) => {
        if (area !== 'session') return;
        if (changes[KEY]?.newValue) state = changes[KEY].newValue;
        for (const [key, change] of Object.entries(changes)) {
          if (key.startsWith(WIN)) {
            const id = Number(key.slice(WIN.length));
            if (change.newValue) learnWindow(change.newValue);
            else delete wins[id];
            continue;
          }
          if (!key.startsWith(POPUP)) continue;
          const id = key.slice(POPUP.length);
          if (change.newValue) popups[id] = change.newValue;
          else if (Number(id) !== me) delete popups[id];
        }
      });
    } catch {}
    const groupOf = (tabId) => state.member[tabId] ?? NONE;

    // ---------- pop-up windows ----------

    // windows.create({type: 'popup' | 'panel'}) opens a small window of Nea
    // with only the page in it (popup_window.rs). The engine sees its page
    // as a tab; this file gives that tab a window of its own. Ids start
    // high, so none is the id of the engine's window. A window is kept in
    // storage.session, one key for each, so that the worker and the other
    // pages of the extension know it (as the pop-ups above).
    const WIN_BASE = 1000000;
    const WIN = '__neaWin:';
    // In the page of a pop-up window, Nea leaves what it did before any script.
    const myWindow = G.__neaWindow ?? null;
    // Window id -> { id, type, tabId, left, top, width, height, state }.
    let wins = {};
    // Tab id -> window id, for every window seen: a window that is gone
    // still names its tab until the tab's own event has been told.
    const tabWin = new Map();
    const closedWins = new Set();
    let winCounter = 0;
    let focusedWin = WINDOW;
    // The engine's tabs of pop-up windows, as the last refresh saw them.
    let windowTabs = [];
    const winOfTab = (tabId) => {
      for (const w of Object.values(wins)) if (w.tabId === tabId) return w.id;
      return undefined;
    };
    function learnWindow(w) {
      if (!w || typeof w.id !== 'number') return;
      wins[w.id] = w;
      tabWin.set(w.tabId, w.id);
      winCounter = Math.max(winCounter, w.id - WIN_BASE);
    }
    const winsLoaded = (async () => {
      try {
        for (const [key, value] of Object.entries(await c.storage.session.get(null))) {
          if (key.startsWith(WIN)) learnWindow(value);
        }
      } catch {}
    })();
    const saveWindow = (w) => c.storage?.session?.set({ [WIN + w.id]: w }).catch(() => {});
    let fireWindowCreated = () => {};
    let fireWindowRemoved = () => {};
    function dropWindow(pid) {
      delete wins[pid];
      c.storage?.session?.remove(WIN + pid).catch(() => {});
      if (focusedWin === pid) focusedWin = WINDOW;
      if (closedWins.has(pid)) return;
      closedWins.add(pid);
      fireWindowRemoved(pid);
    }
    // What a page of a pop-up window knows of its own window.
    const hintWindow = () =>
      myWindow && {
        id: myWindow.id,
        type: myWindow.type,
        tabId: undefined,
        left: myWindow.left,
        top: myWindow.top,
        width: myWindow.width,
        height: myWindow.height,
        state: 'normal',
      };
    const typeOfWindow = (windowId) => wins[windowId]?.type ?? 'normal';
    const currentWindowId = () => myWindow?.id ?? WINDOW;

    // ---------- tabs ----------

    let order = [];
    let activeWindow = null;
    let visible = null;
    // The open pop-up whose tab under it is known: { under, url, title }.
    let over = null;

    const fix = (t) => {
      if (!t || typeof t !== 'object') return t;
      const pid = winOfTab(t.id);
      if (pid !== undefined) {
        return { ...t, windowId: pid, groupId: NONE, index: 0, active: true, highlighted: true };
      }
      const index = order.indexOf(t.id);
      const tab = {
        ...t,
        windowId: WINDOW,
        groupId: groupOf(t.id),
        index: index < 0 ? t.index : index,
        active: isActive(t),
        highlighted: isActive(t),
      };
      if (mayReadUnder && over && t.id === over.under) {
        if (tab.url === undefined && over.url) tab.url = over.url;
        if (tab.title === undefined && over.title) tab.title = over.title;
      }
      return tab;
    };

    // On screen: its page is visible; with no page to ask (about:blank, a
    // page of the browser), the window the engine saw focused last.
    const isActive = (t) => {
      if (visible?.size) return visible.has(t.id);
      return activeWindow !== null && t.windowId === activeWindow;
    };

    // The engine's tabs in their order, and which ones are on screen.
    // A pop-up is no tab, and the tab under an open one is the active tab:
    // Nea said which, so no page is asked.
    async function refresh() {
      await Promise.all([ready, popupsLoaded, registered, winsLoaded]);
      const raw = await tabs.query({});
      for (const id of Object.keys(popups)) {
        if (!raw.some((t) => t.id === Number(id))) forgetPopup(Number(id));
      }
      // A window whose tab is gone is closed (its event may have been missed).
      for (const w of Object.values(wins)) {
        if (w.tabId !== undefined && !raw.some((t) => t.id === w.tabId)) dropWindow(w.id);
      }
      windowTabs = raw.filter((t) => winOfTab(t.id) !== undefined);
      const all = raw.filter((t) => !isPopup(t.id) && winOfTab(t.id) === undefined);
      const bubbles = raw.filter((t) => isPopup(t.id));
      order = all.map((t) => t.id);
      over = bubbles.map((t) => popups[t.id]).find((p) => p && all.some((t) => t.id === p.under)) ?? null;
      if (over) {
        visible = new Set([over.under]);
        return all;
      }
      visible = await shownTabs();
      try {
        const focused = (await windows.getLastFocused()).id ?? null;
        // The bubble has the keyboard: the window seen before it stays.
        if (!bubbles.some((t) => t.windowId === focused) && !windowTabs.some((t) => t.windowId === focused)) activeWindow = focused;
      } catch {
        activeWindow = null;
      }
      return all;
    }

    async function query(q = {}) {
      const { windowId, currentWindow, lastFocusedWindow, windowType, groupId, active, highlighted, index, ...rest } = q ?? {};
      const all = await refresh();
      const found = Object.keys(rest).length ? await tabs.query(rest) : [...all, ...windowTabs];
      // An id that no pop-up window has is the window of Nea.
      const known = (id) => (wins[id] ? id : WINDOW);
      const current = currentWindowId();
      return found
        .filter((t) => !isPopup(t.id))
        .map(fix)
        .filter(
          (t) =>
            (windowId === undefined || windowId < 0 || t.windowId === (windowId === -2 ? current : known(windowId))) &&
            (currentWindow === undefined || (t.windowId === current) === currentWindow) &&
            (lastFocusedWindow === undefined || (t.windowId === focusedWin) === lastFocusedWindow) &&
            (windowType === undefined || typeOfWindow(t.windowId) === windowType) &&
            (groupId === undefined || t.groupId === groupId) &&
            (active === undefined || t.active === active) &&
            (highlighted === undefined || t.highlighted === highlighted) &&
            (index === undefined || t.index === index),
        );
    }

    async function get(id) {
      await refresh();
      if (isPopup(id)) throw fail(`No tab with id: ${id}.`);
      return fix(await tabs.get(id));
    }

    // The pop-up has no tab of its own, as in Chrome.
    async function getCurrent() {
      await registered;
      if (me !== null) return undefined;
      const tab = await tabs.getCurrent();
      return tab && get(tab.id).catch(() => tab);
    }

    // The worker shows the pop-up through Nea: the engine has no bubble.
    async function openPopup(...args) {
      const [target] = [...(await shownTabs())];
      const told = target !== undefined && (await tell(target, { popup: c.runtime.id }));
      if (!told) return action.openPopup(...args);
    }

    // One at a time: the new tab is the id that was not there before.
    let creating = Promise.resolve();
    function create(props = {}) {
      const run = async () => {
        const { windowId, index, openerTabId, pinned, ...asked } = props;
        if (!asked.url || NEW_TAB.test(asked.url)) asked.url = 'about:blank';
        const before = new Set((await tabs.query({})).map((t) => t.id));
        const made = await tabs.create(asked);
        let id = made?.id;
        for (let i = 0; id === undefined && i < 100; i++) {
          await new Promise((r) => setTimeout(r, 50));
          id = (await tabs.query({})).map((t) => t.id).find((n) => !before.has(n));
        }
        if (id === undefined) throw fail('Nea: the new tab did not appear');
        // Nea gives the new tab its view; until then a change is lost.
        for (let i = 0; i < 60; i++) {
          const tab = await tabs.get(id).catch(() => null);
          if (!tab || tab.status === 'complete') break;
          await sleep(50);
        }
        await sleep(150);
        void introduce(id);
        return get(id);
      };
      const result = creating.then(run, run);
      creating = result.catch(() => {});
      return result;
    }

    async function captureVisibleTab(...args) {
      try {
        return await takePicture(...args);
      } catch (e) {
        throw mark(e);
      }
    }
    async function takePicture(...args) {
      const options = (typeof args[0] === 'object' && args[0]) || (typeof args[1] === 'object' && args[1]) || {};
      const format = options.format === 'png' ? 'png' : 'jpeg';
      // A window of the engine's: its own tab is what is on screen in it.
      const ofWindow = typeof args[0] === 'number' && wins[args[0]] ? args[0] : WINDOW;
      const [shown] = await query({ active: true, windowId: ofWindow });
      if (!shown) throw fail('Nea: no tab is on screen');
      const target = { tabId: shown.id };
      const params = format === 'jpeg' ? { format, quality: options.quality ?? 92 } : { format };
      // The engine's own command: this tab is on screen already.
      const send = debug.sendCommand ?? c.debugger.sendCommand.bind(c.debugger);
      const shot = async () => (await send(target, 'Page.captureScreenshot', params)).data;
      let data;
      try {
        data = await shot();
      } catch {
        await c.debugger.attach(target, '1.3');
        try {
          data = await shot();
        } finally {
          await c.debugger.detach(target).catch(() => {});
        }
      }
      return `data:image/${format};base64,${data}`;
    }

    // ---------- windows ----------

    async function theWindow(options = {}) {
      const window = { id: WINDOW, type: 'normal', state: 'normal', focused: focusedWin === WINDOW, incognito: false, alwaysOnTop: false };
      if (options?.populate) window.tabs = await query({ windowId: WINDOW });
      return window;
    }

    async function windowObject(pid, populate) {
      const w = wins[pid] ?? (pid === myWindow?.id ? hintWindow() : undefined);
      if (!w) throw fail(`No window with id: ${pid}.`);
      const window = {
        id: pid,
        type: w.type,
        state: w.state ?? 'normal',
        focused: focusedWin === pid || (myWindow?.id === pid && document.hasFocus()),
        incognito: false,
        alwaysOnTop: false,
        left: w.left,
        top: w.top,
        width: w.width,
        height: w.height,
      };
      if (populate && w.tabId !== undefined) {
        const tab = await tabs.get(w.tabId).catch(() => null);
        window.tabs = tab ? [fix(tab)] : [];
      }
      return window;
    }

    const numberOf = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);
    const boundsOf = (o) => ({ left: numberOf(o?.left), top: numberOf(o?.top), width: numberOf(o?.width), height: numberOf(o?.height) });
    // 'fullscreen' and the rest of Chrome's states are the nearest that Nea has.
    const stateOf = (text) => ({ normal: 'normal', minimized: 'minimized', maximized: 'maximized', fullscreen: 'maximized', 'locked-fullscreen': 'maximized' })[text];

    // One at a time, as the tabs: the new view is the id that was not there.
    async function createPopupWindow(props) {
      const type = props.type === 'panel' ? 'panel' : 'popup';
      const first = [].concat(props.url ?? [])[0];
      let url = 'about:blank';
      try {
        if (first) url = new URL(first, c.runtime.getURL('')).href;
      } catch {}
      await Promise.all([ready, winsLoaded]);
      const pid = WIN_BASE + ++winCounter;
      const asked = boundsOf(props);
      const before = new Set((await tabs.query({})).map((t) => t.id));
      const message = { ext: c.runtime.id, window: { id: pid, op: 'open', url, type, ...asked, focused: props.focused !== false, state: stateOf(props.state) } };
      if (!(await post(message))) return null;
      let tab;
      for (let i = 0; !tab && i < 50; i++) {
        await sleep(100);
        const fresh = (await tabs.query({})).filter((t) => !before.has(t.id));
        tab = fresh.find((t) => t.url === url || t.pendingUrl === url) ?? fresh.sort((a, b) => b.id - a.id)[0];
      }
      if (!tab) {
        // Nea did not open it (no room, locked): it must not open late.
        await post({ ext: c.runtime.id, window: { id: pid, op: 'close' } });
        return null;
      }
      const w = { id: pid, type, tabId: tab.id, engineWindow: tab.windowId, ...asked, state: stateOf(props.state) ?? 'normal' };
      w.width ??= 520;
      w.height ??= 640;
      w.left ??= 0;
      w.top ??= 0;
      learnWindow(w);
      saveWindow(w);
      if (props.focused !== false) focusedWin = pid;
      const made = await windowObject(pid, true);
      fireWindowCreated(await windowObject(pid, false));
      return made;
    }
    let windowsBeingMade = Promise.resolve();

    async function createWindow(props = {}) {
      if (props?.type === 'popup' || props?.type === 'panel') {
        const run = () => createPopupWindow(props);
        const result = windowsBeingMade.then(run, run);
        windowsBeingMade = result.catch(() => {});
        const made = await result;
        if (made) return made;
        note('windows.create', 'Nea could not open a window for it: it opened a tab');
      }
      const url = [].concat(props?.url ?? [])[0];
      const tab = await create({ url, active: props?.focused !== false });
      return { ...(await theWindow()), focused: props?.focused !== false, tabs: [tab] };
    }

    async function updateWindow(pid, info = {}) {
      const w = wins[pid];
      if (!w) {
        if (pid >= WIN_BASE) throw fail(`No window with id: ${pid}.`);
        return theWindow();
      }
      const asked = boundsOf(info);
      const state = stateOf(info.state);
      await post({ ext: c.runtime.id, window: { id: pid, op: 'update', ...asked, focused: info.focused, state } });
      for (const [key, value] of Object.entries(asked)) if (value !== undefined) w[key] = value;
      if (state) w.state = state;
      if (info.focused === true) focusedWin = pid;
      else if (info.focused === false && focusedWin === pid) focusedWin = WINDOW;
      saveWindow(w);
      return windowObject(pid, false);
    }

    async function removeWindow(pid) {
      const w = wins[pid];
      if (!w) {
        if (pid >= WIN_BASE) throw fail(`No window with id: ${pid}.`);
        return;
      }
      // Nea closes the window and its view; a window that Nea cannot reach
      // is closed through its tab.
      if (!(await post({ ext: c.runtime.id, window: { id: pid, op: 'close' } }))) await tabs.remove(w.tabId).catch(() => {});
      for (let i = 0; i < 30; i++) {
        if (!(await tabs.get(w.tabId).then(() => true, () => false))) break;
        await sleep(100);
      }
      dropWindow(pid);
    }

    // The page of a pop-up window says where its window is.
    heard.neaWinBounds = (told) => {
      const w = wins[told?.id];
      if (!w) return false;
      for (const [key, value] of Object.entries(boundsOf(told))) if (value !== undefined) w[key] = value;
      saveWindow(w);
      return false;
    };
    if (myWindow && location.protocol === 'chrome-extension:') {
      // Nea told where it put the window (outer size, in CSS pixels). What
      // changes after that is measured against the page as it was then.
      const base = { x: G.screenX, y: G.screenY, w: G.innerWidth, h: G.innerHeight };
      let timer;
      const report = () => {
        clearTimeout(timer);
        timer = setTimeout(() => {
          const told = {
            id: myWindow.id,
            left: myWindow.left + (G.screenX - base.x),
            top: myWindow.top + (G.screenY - base.y),
            width: myWindow.width + (G.innerWidth - base.w),
            height: myWindow.height + (G.innerHeight - base.h),
          };
          sendOwn({ neaWinBounds: told });
        }, 300);
      };
      G.addEventListener('load', report);
      G.addEventListener('resize', report);
    }

    // ---------- tab groups ----------

    let fireGroupCreated = () => {};
    let fireGroupUpdated = () => {};
    let fireGroupRemoved = () => {};
    let fireTabUpdated = () => {};

    function dropEmptyGroups() {
      const used = new Set(Object.values(state.member));
      for (const id of Object.keys(state.groups)) {
        if (!used.has(Number(id))) {
          const group = state.groups[id];
          delete state.groups[id];
          fireGroupRemoved(group);
        }
      }
    }

    async function group(options = {}) {
      await ready;
      const ids = [].concat(options.tabIds ?? []);
      if (!ids.length) throw fail('No tab ids given.');
      const found = await Promise.all(ids.map((id) => tabs.get(id)));
      let id = options.groupId;
      let made = null;
      if (id === undefined || id === null) {
        id = state.next++;
        made = { id, title: '', color: COLORS[(id - 1) % COLORS.length], collapsed: false, windowId: WINDOW };
        state.groups[id] = made;
      } else if (!state.groups[id]) {
        throw fail(`No group with id: ${id}.`);
      }
      for (const tab of found) state.member[tab.id] = id;
      dropEmptyGroups();
      await save();
      if (made) fireGroupCreated({ ...made });
      await refresh();
      for (const tab of found) fireTabUpdated(tab.id, { groupId: id }, fix(tab));
      return id;
    }

    async function ungroup(tabIds) {
      await ready;
      const ids = [].concat(tabIds ?? []);
      for (const id of ids) delete state.member[id];
      dropEmptyGroups();
      await save();
      for (const id of ids) {
        try {
          fireTabUpdated(id, { groupId: NONE }, await get(id));
        } catch {}
      }
    }

    async function getGroup(id) {
      await ready;
      const found = state.groups[id];
      if (!found) throw fail(`No group with id: ${id}.`);
      return { ...found };
    }

    async function queryGroups(q = {}) {
      await ready;
      return Object.values(state.groups)
        .filter(
          (g) =>
            (q.title === undefined || g.title === q.title) &&
            (q.color === undefined || g.color === q.color) &&
            (q.collapsed === undefined || g.collapsed === q.collapsed),
        )
        .map((g) => ({ ...g }));
    }

    async function updateGroup(id, props = {}) {
      await ready;
      const found = state.groups[id];
      if (!found) throw fail(`No group with id: ${id}.`);
      for (const key of ['title', 'color', 'collapsed']) if (props[key] !== undefined) found[key] = props[key];
      await save();
      fireGroupUpdated({ ...found });
      return { ...found };
    }

    // ---------- the side panel ----------

    // The engine opens no side panel. Nea shows the panel page in a view of
    // its own on the right of the window (side_panel.rs). The calls of the
    // extension reach it here: the options (for all tabs or one tab), the
    // behavior of the button, open and close. The page of the panel is a
    // pop-up that stays while the tab beside it changes (`__neaPanelUnder`,
    // above).
    const sendPanel = (op) => post({ ext: ME, sidePanel: op });
    // The page the engine knows for the panel of `tabId` (what was set, else
    // the manifest's default_path).
    async function panelPathOf(tabId) {
      try {
        const options = await panel.getOptions?.(tabId === undefined ? {} : { tabId });
        if (options?.path) return options.path;
      } catch {}
      return manifest.side_panel?.default_path;
    }
    async function setPanelOptions(options = {}) {
      const result = panel.setOptions ? await panel.setOptions(options) : undefined;
      await sendPanel({ op: 'options', tab: options.tabId, path: options.path, enabled: options.enabled });
      return result;
    }
    async function openPanel(options = {}) {
      const path = await panelPathOf(options.tabId);
      if (!path) throw fail('Nea: this extension has no side panel');
      if (!(await sendPanel({ op: 'open', tab: options.tabId, path }))) throw fail('Nea: the side panel could not be opened');
    }
    async function closePanel(options = {}) {
      await sendPanel({ op: 'close', tab: options?.tabId });
    }
    async function setPanelBehavior(behavior = {}) {
      const result = panel.setPanelBehavior ? await panel.setPanelBehavior(behavior) : undefined;
      if (typeof behavior?.openPanelOnActionClick === 'boolean') await sendPanel({ op: 'behavior', onClick: behavior.openPanelOnActionClick });
      return result;
    }
    // onOpened and onClosed: the page of the panel tells the worker when it
    // is in and when it goes (the engine has no panel to tell it).
    let firePanelOpened = () => {};
    let firePanelClosed = () => {};
    function panelEvent(name) {
      const own = c.sidePanel?.[name];
      if (own?.addListener) return wrapEvent(own, (a) => a);
      const listeners = new Set();
      try {
        c.sidePanel[name] = {
          addListener: (fn) => typeof fn === 'function' && listeners.add(fn),
          removeListener: (fn) => listeners.delete(fn),
          hasListener: (fn) => listeners.has(fn),
        };
      } catch {}
      return (...args) => {
        for (const fn of listeners) {
          try {
            fn(...args);
          } catch (e) {
            console.error(e);
          }
        }
      };
    }
    heard.neaPanel = (told) => {
      const info = { windowId: WINDOW, path: told?.path, ...(told?.tabId === undefined ? {} : { tabId: told.tabId }) };
      if (told?.event === 'opened') firePanelOpened(info);
      else if (told?.event === 'closed') firePanelClosed(info);
      return false;
    };
    if (hint?.panel) {
      // Told after the page knows its own tab.
      const path = () => (location.pathname + location.search).replace(/^\//, '');
      registered.then(() => sendOwn({ neaPanel: { event: 'opened', path: path(), tabId: popups[me]?.under } }));
      listen?.('pagehide', () => void sendOwn({ neaPanel: { event: 'closed', path: path(), tabId: popups[me]?.under } }));
    }

    // ---------- sign-in windows ----------

    // identity.launchWebAuthFlow: Nea opens a window at the address (web_auth.rs)
    // and watches its navigations for the redirect address of the extension,
    // `https://<id>.chromiumapp.org/…`, which is never requested. When the
    // flow ends, Nea tells the result through a page of the extension
    // (`neaAuth`, like a click on the button), and the call that waits gets it.
    const redirectBase = `https://${ME}.chromiumapp.org/`;
    const getRedirectURL = (path) => redirectBase + String(path ?? '').replace(/^\/+/, '');
    const authPending = new Map();
    const AUTH_NOT_LOADED = 'Authorization page could not be loaded.';
    async function launchWebAuthFlow(details) {
      const url = details?.url;
      if (typeof url !== 'string' || !/^https?:\/\//i.test(url)) throw fail(AUTH_NOT_LOADED);
      let id;
      do id = -(1 + Math.floor(Math.random() * 1e9));
      while (authPending.has(id));
      const interactive = details.interactive === true;
      const abort = details.abortOnLoadForNonInteractive ?? details.abortOnLoadTimeForNonInteractive;
      const timeout = details.timeoutMsForNonInteractive;
      const done = new Promise((resolve, reject) => authPending.set(id, { resolve, reject }));
      const told = await post({
        ext: ME,
        auth: { id, op: 'start', url, interactive, abortOnLoad: abort !== false, timeoutMs: typeof timeout === 'number' ? timeout : undefined },
      });
      if (!told) {
        authPending.delete(id);
        throw fail(AUTH_NOT_LOADED);
      }
      return done;
    }
    heard.neaAuth = (told) => {
      const wait = authPending.get(told?.id);
      if (!wait) return false;
      authPending.delete(told.id);
      if (typeof told.url === 'string') wait.resolve(told.url);
      else wait.reject(fail(typeof told.error === 'string' ? told.error : AUTH_NOT_LOADED));
      return false;
    };
    // ---------- the replaced functions ----------

    // The callback form of a call that failed gets `runtime.lastError`
    // while the callback runs, as the engine's own calls do.
    const withLastError = (e, run) => {
      let own;
      let set = false;
      try {
        own = Object.getOwnPropertyDescriptor(c.runtime, 'lastError');
        Object.defineProperty(c.runtime, 'lastError', { configurable: true, get: () => ({ message: String(e?.message ?? e) }) });
        set = true;
      } catch {}
      try {
        run();
      } finally {
        if (set) {
          try {
            if (own) Object.defineProperty(c.runtime, 'lastError', own);
            else delete c.runtime.lastError;
          } catch {}
        }
      }
    };

    // Every replaced function also takes the old callback form. When it
    // fails with an error that is not `meant`, the engine's own function
    // answers the call (`own`: the engine has none that works).
    const put = (ns, name, fn, own = false) => {
      if (!ns) return;
      try {
        const real = !own && typeof ns[name] === 'function' ? ns[name].bind(ns) : null;
        ns[name] = function (...args) {
          const callback = typeof args[args.length - 1] === 'function' ? args.pop() : null;
          let result;
          try {
            result = Promise.resolve(fn(...args));
          } catch (e) {
            result = Promise.reject(e);
          }
          result = result.catch((e) => {
            if (!real || meant.has(e)) throw e;
            return real(...args);
          });
          if (!callback) return result;
          result.then(callback, (e) => {
            console.warn('Nea:', e);
            withLastError(e, () => callback(undefined));
          });
        };
      } catch (e) {
        console.warn('Nea: cannot replace', name, e);
      }
    };

    put(c.tabs, 'query', query);
    put(c.tabs, 'get', get);
    if (tabs.getCurrent) put(c.tabs, 'getCurrent', getCurrent);
    if (action.openPopup) put(c.action, 'openPopup', openPopup);
    // A message of the pop-up goes after the worker can know that its
    // sender is a pop-up.
    if (hint && runtime.sendMessage) {
      put(c.runtime, 'sendMessage', async (...args) => {
        await registered;
        await announce();
        return runtime.sendMessage(...args);
      });
    }
    put(c.tabs, 'create', create);
    put(c.tabs, 'group', group);
    put(c.tabs, 'ungroup', ungroup);
    put(c.tabs, 'update', async (...args) => {
      const id = typeof args[0] === 'number' ? args[0] : undefined;
      const props = (typeof args[0] === 'object' ? args[0] : args[1]) ?? {};
      const { url } = props;
      if (url && NEW_TAB.test(url)) props.url = 'about:blank';
      // A tab asleep answers nothing: it comes on screen first.
      if (props.active && id !== undefined) await show(id);
      const updated = await (id === undefined ? tabs.update(props) : tabs.update(id, props));
      return fix(updated);
    });
    if (debug.sendCommand) {
      put(c.debugger, 'sendCommand', async (target, method, params) => {
        if (target?.tabId !== undefined) await show(target.tabId);
        return debug.sendCommand(target, method, params);
      });
    }
    put(c.tabs, 'move', async (ids) => {
      const list = await Promise.all([].concat(ids).map(get));
      return Array.isArray(ids) ? list : list[0];
    });
    put(c.tabs, 'highlight', async () => theWindow({ populate: true }));
    put(c.tabs, 'captureVisibleTab', captureVisibleTab, true);

    // The window of Nea is one (an id the engine gives is that one); the
    // pop-up windows are the ones that were opened with windows.create.
    const windowFor = async (id, options) => {
      await refresh();
      if (id === -2) return myWindow ? windowObject(myWindow.id, options?.populate) : theWindow(options);
      if (wins[id] || id >= WIN_BASE) return windowObject(id, options?.populate);
      return theWindow(options);
    };
    put(c.windows, 'get', (id, options) => windowFor(id, options));
    put(c.windows, 'getCurrent', (options) => windowFor(-2, options));
    put(c.windows, 'getLastFocused', async (options) => (await refresh(), focusedWin === WINDOW ? theWindow(options) : windowFor(focusedWin, options)));
    put(c.windows, 'getAll', async (options) => {
      await refresh();
      const types = options?.windowTypes;
      const list = [];
      if (!types || types.includes('normal')) list.push(await theWindow(options));
      for (const pid of Object.keys(wins).map(Number)) {
        if (!types || types.includes(wins[pid].type)) list.push(await windowObject(pid, options?.populate));
      }
      return list;
    });
    put(c.windows, 'create', createWindow);
    put(c.windows, 'update', updateWindow);
    // The window of Nea is not closed by an extension; a pop-up window is.
    put(c.windows, 'remove', removeWindow);
    // A tab of a pop-up window is closed through its window.
    put(c.tabs, 'remove', async (ids) => {
      const rest = [];
      for (const id of [].concat(ids)) {
        const pid = winOfTab(id);
        if (pid === undefined) rest.push(id);
        else await removeWindow(pid);
      }
      if (rest.length) await tabs.remove(rest);
    });

    if (c.tabGroups) {
      put(c.tabGroups, 'get', getGroup);
      put(c.tabGroups, 'query', queryGroups);
      put(c.tabGroups, 'update', updateGroup);
      put(c.tabGroups, 'move', getGroup);
      fireGroupCreated = wrapEvent(c.tabGroups.onCreated, (a) => a);
      fireGroupUpdated = wrapEvent(c.tabGroups.onUpdated, (a) => a);
      fireGroupRemoved = wrapEvent(c.tabGroups.onRemoved, (a) => a);
    }
    if (c.identity) {
      try {
        c.identity.getRedirectURL = getRedirectURL;
      } catch {}
      put(c.identity, 'launchWebAuthFlow', launchWebAuthFlow, true);
    }

    if (c.sidePanel) {
      put(c.sidePanel, 'setOptions', setPanelOptions);
      put(c.sidePanel, 'open', openPanel);
      put(c.sidePanel, 'close', closePanel, true);
      if (panel.setPanelBehavior) put(c.sidePanel, 'setPanelBehavior', setPanelBehavior);
      firePanelOpened = panelEvent('onOpened');
      firePanelClosed = panelEvent('onClosed');
    }

    // What a pop-up sends has no tab, as in Chrome.
    fixSender = (sender) => {
      if (!sender?.tab) return sender;
      if (!isPopup(sender.tab.id)) return { ...sender, tab: fix(sender.tab) };
      const { tab, ...rest } = sender;
      return rest;
    };
    fireTabUpdated = wrapEvent(c.tabs.onUpdated, ([id, change, tab]) => (isPopup(id) ? null : [id, change, fix(tab)]));
    wrapEvent(c.tabs.onCreated, ([tab]) => (isPopup(tab?.id) ? null : [fix(tab)]));
    const fireActivated = wrapEvent(c.tabs.onActivated, ([info]) =>
      isPopup(info?.tabId) || winOfTab(info?.tabId) !== undefined ? null : [{ ...info, windowId: WINDOW }],
    );
    // The engine has a window for each tab of Nea: its events say nothing
    // of the windows an extension knows. These are fired by this file.
    fireWindowCreated = wrapEvent(c.windows.onCreated, () => null);
    fireWindowRemoved = wrapEvent(c.windows.onRemoved, () => null);
    // Closing a tab closes its engine window; to the extension the window stays.
    wrapEvent(c.tabs.onRemoved, ([id, info]) => {
      const pid = tabWin.get(id);
      if (pid !== undefined) {
        // After the other listeners of this event: the window is gone then.
        setTimeout(() => dropWindow(pid), 0);
        return [id, { ...info, windowId: pid, isWindowClosing: true }];
      }
      if (!isPopup(id)) return [id, { ...info, windowId: WINDOW, isWindowClosing: false }];
      // After the other listeners of this event: for them it is still a pop-up.
      setTimeout(() => forgetPopup(id), 0);
      return null;
    });
    wrapEvent(c.runtime.onConnect, ([port]) => {
      if (port?.sender?.tab) {
        try {
          Object.defineProperty(port, 'sender', { value: fixSender(port.sender) });
        } catch {}
      }
      return [port];
    });

    // Nea learns each tab once its page is in.
    // A tab that loads has no look of its own any more (the engine drops
    // it too), and a tab that is in can pass on what waits.
    c.tabs.onUpdated.addListener((id, change) => {
      if (change.status === 'complete') void introduce(id).then(() => (outbox.look.size || outbox.errors.size) && kick(true));
      if (change.status === 'loading') forgetLook(id, false);
    });
    tabs.query({}).then((all) => all.forEach((t) => !isPopup(t.id) && void introduce(t.id)), () => {});

    // A tab that leaves keeps no group.
    c.tabs.onRemoved.addListener(async (id) => {
      forgetLook(id, true);
      await ready;
      if (state.member[id] === undefined) return;
      delete state.member[id];
      dropEmptyGroups();
      await save();
    });

    // Nea shows another tab: the engine sees another window focused.
    c.windows.onFocusChanged?.addListener(async (id) => {
      if (id === c.windows.WINDOW_ID_NONE) return;
      try {
        const [tab] = await tabs.query({ windowId: id });
        // A bubble took the keyboard: the tab under it stays the active one.
        await Promise.all([loadPopups(), registered]);
        if (tab && isPopup(tab.id)) return;
        activeWindow = id;
        if (tab) fireActivated({ tabId: tab.id, windowId: WINDOW });
      } catch {}
    });
    // The extension is told the window of Nea, or the pop-up window that
    // has the focus, once for each change (the engine says it for each tab).
    // Added after the listener above: that one reads the engine's id.
    let toldFocus = null;
    wrapEvent(c.windows.onFocusChanged, ([id]) => {
      const owner = [...tabWin].find(([, pid]) => wins[pid]?.engineWindow === id);
      const to = id === c.windows.WINDOW_ID_NONE ? id : owner ? owner[1] : WINDOW;
      if (to === toldFocus) return null;
      toldFocus = to;
      if (to !== c.windows.WINDOW_ID_NONE) focusedWin = to;
      return [to];
    });

    // ---------- the toolbar button ----------

    // Nea opens nea-action.html?url=... for a click on the extension's button
    // (it has no pop-up): the button's listeners get the tab of that page, as
    // on a click in Chrome.
    if (c.action?.onClicked && inWorker) {
      const fireClicked = wrapEvent(c.action.onClicked, ([tab]) => [fix(tab)]);
      const found = async (url) => {
        const all = await query({ windowType: 'normal' }).catch(() => []);
        const same = all.filter((t) => t.url === url);
        // Without the "tabs" permission (Screen Recorder) no tab has an
        // address, and without "scripting" none is known to be on screen:
        // the click still goes, with the tab on screen or the first one.
        return same.find((t) => t.active) ?? same[0] ?? all.find((t) => t.active) ?? all[0];
      };
      heard.neaAction = (url, _sender, reply) => {
        (async () => {
          const tab = await found(url);
          if (tab) fireClicked(tab);
          reply(!!tab);
        })().catch(() => reply(false));
        return true;
      };
      // A shortcut of the extension (`commands` of its manifest): Nea opens
      // the same page with ?command=name, and `commands.onCommand` gets the
      // name and the tab on screen, as on the key in Chrome.
      if (c.commands?.onCommand) {
        const fireCommand = wrapEvent(c.commands.onCommand, ([name, tab]) => [name, fix(tab)]);
        heard.neaCommand = (value, _sender, reply) => {
          (async () => {
            const tab = await found(value?.url);
            fireCommand(String(value?.name ?? ''), tab);
            reply(true);
          })().catch(() => reply(false));
          return true;
        };
      }
    }
  } catch (e) {
    try {
      console.warn('Nea: the shim stopped', e);
    } catch {}
  }
})();
