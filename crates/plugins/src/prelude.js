// What plugins see as `bar`. It turns functions and promises into messages for the program outside;
// permissions are checked there, not here.
(() => {
  'use strict';
  const host = globalThis.__host;
  delete globalThis.__host;
  const { parse, stringify } = JSON;
  let next = 1;
  const waiting = new Map(), timers = new Map(), channels = new Map();
  let handlers = new Map();
  let settings = {}, onSettings = [];

  const call = (op, args = {}) => {
    const r = parse(host(op, stringify(args)));
    if ('error' in r) throw new Error(r.error);
    return r.ok;
  };
  const later = (op, args = {}) => new Promise((yes, no) => {
    const id = next++;
    waiting.set(id, { yes, no });
    try { call(op, { ...args, id }); } catch (e) { waiting.delete(id); no(e); }
  });
  const words = e => (e && e.stack && e.message !== undefined) ? `${e.name}: ${e.message}\n${e.stack}` : String(e);
  const failed = e => call('error', { text: words(e) });
  const run = (f, ...a) => {
    try { const r = f(...a); if (r && typeof r.then === 'function') r.then(undefined, failed); } catch (e) { failed(e); }
  };
  const seconds = s => { s = Number(s); if (!(s >= 0)) throw new TypeError('the time must be a number of seconds'); return s; };
  const func = (f, what) => { if (typeof f !== 'function') throw new TypeError(`${what} must be a function`); return f; };

  const entries = (list, prefix, seen) => (list || []).filter(Boolean).map((m, n) => {
    const { label, checked, click, ...rest } = m;
    const odd = Object.keys(rest)[0];
    if (odd) throw new TypeError(`a menu line has label, checked and click, not ${odd}`);
    const id = `${prefix}#${n}`;
    if (click) seen.set(id, func(click, 'click of a menu line'));
    return { id, label: String(label), clicks: !!click, ...(checked === undefined ? {} : { checked: !!checked }) };
  });
  let shown = null, common = [];
  const push = () => {
    const seen = new Map();
    const parts = (shown || []).map((p, n) => {
      const { click, scroll, menu, ...rest } = p;
      const id = String(p.id === undefined ? n : p.id);
      if (seen.has(`${id}/click`) || seen.has(`${id}/`)) throw new TypeError(`two parts have the id ${id}`);
      seen.set(`${id}/`, null);
      if (click) seen.set(`${id}/click`, func(click, 'click'));
      if (scroll) seen.set(`${id}/scroll`, func(scroll, 'scroll'));
      const out = { ...rest, id, clicks: !!click, scrolls: !!scroll, menu: entries(menu, `${id}/menu`, seen) };
      for (const k of ['text', 'like', 'note', 'title', 'icon', 'app']) if (out[k] !== undefined) out[k] = out[k] === null ? '' : String(out[k]);
      if (out.ring === null) delete out.ring;
      if (out.on !== undefined) out.on = !!out.on;
      return out;
    });
    const menu = entries(common, 'menu', seen);
    call('show', { parts, menu });
    handlers = seen;
  };

  // What is open out of the bar: its functions, by the number of the panel.
  const panels = new Map();
  const spread = (n, o, first) => {
    const { title = '', note = '', back, buttons = [], cards = [], closed, ...rest } = o;
    const odd = Object.keys(rest)[0];
    if (odd) throw new TypeError(`a panel has title, note, back, buttons, cards and closed, not ${odd}`);
    const seen = new Map();
    if (back) seen.set('back', func(back, 'back'));
    if (closed) seen.set('closed', func(closed, 'closed'));
    const text = (x, keys) => { for (const k of keys) if (x[k] !== undefined) x[k] = x[k] === null ? '' : String(x[k]); return x; };
    const panel = {
      title: String(title), note: String(note ?? ''), back: !!back,
      buttons: buttons.filter(Boolean).map(({ click, ...b }, i) => { seen.set(`button:${i}`, func(click, 'click of a button')); return text(b, ['icon', 'label']); }),
      cards: cards.filter(Boolean).map(({ click, ...c }, i) => {
        const id = String(c.id === undefined ? i : c.id);
        if (click) seen.set(`card:${id}`, func(click, 'click of a card'));
        return text({ ...c, id, clicks: !!click }, ['label', 'note', 'picture', 'icon']);
      }),
    };
    call('panel', { id: n, first, panel });
    panels.set(n, seen);
  };

  const bar = {
    show(parts) { shown = [].concat(parts).filter(Boolean); push(); },
    menu(lines) { common = lines || []; if (shown) push(); },
    get settings() { return { ...settings }; },
    // The user is asked for one of the settings; gives whether they answered. The new value comes with onSettings.
    setup(key) { return later('setup', { key: String(key) }); },
    onSettings(f) { onSettings.push(func(f, 'onSettings')); },
    // Runs at once, then again and again; never twice at the same time.
    every(s, f) {
      s = Math.max(0.2, seconds(s)); func(f, 'every');
      const id = next++;
      const go = async () => { try { await f(); } catch (e) { failed(e); } if (timers.has(id)) call('timer', { id, seconds: s }); };
      timers.set(id, go);
      call('timer', { id, seconds: 0 });
      return id;
    },
    after(s, f) {
      s = seconds(s); func(f, 'after');
      const id = next++;
      timers.set(id, () => { timers.delete(id); return f(); });
      call('timer', { id, seconds: s });
      return id;
    },
    stop(id) { timers.delete(id); },
    async fetch(url, o = {}) {
      const headers = { ...(o.headers || {}) };
      let body = o.body;
      if (o.json !== undefined) { body = stringify(o.json); headers['Content-Type'] ??= 'application/json'; }
      if (o.form !== undefined) {
        body = Object.entries(o.form).map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join('&');
        headers['Content-Type'] ??= 'application/x-www-form-urlencoded';
      }
      const r = await later('fetch', { url: String(url), method: String(o.method || 'GET').toUpperCase(), headers, body: body === undefined ? null : String(body) });
      return { status: r.status, ok: r.status >= 200 && r.status < 300, headers: r.headers, text: () => r.body, json: () => parse(r.body) };
    },
    // A picture for a panel, kept by the bar under a name; the plugin never holds it.
    async picture(name, url, o = {}) {
      const r = await later('picture', { name: String(name), url: String(url), method: 'GET', headers: { ...(o.headers || {}) }, body: null });
      return { status: r.status, ok: r.status === 200 };
    },
    // Asks the user about the certificate a device made for itself; gives whether it is trusted now.
    trust(url) { return later('trust', { url: String(url) }); },
    // Opens out of the bar, after a click only.
    panel(o) {
      const n = next++;
      spread(n, o, true);
      return {
        get open() { return panels.has(n); },
        show(o) { if (panels.has(n)) spread(n, o, false); },
        close() { if (panels.delete(n)) call('panel', { id: n, first: false, panel: null }); },
      };
    },
    open(url) { call('open', { url: String(url) }); },
    apps() { return later('apps'); },
    launch(id) { call('launch', { app: String(id) }); },
    run(program, args = []) { return later('run', { program: String(program), args: args.map(String) }); },
    start(program, args = []) { call('start', { program: String(program), args: args.map(String) }); },
    notify(title, text = '') { call('notify', { title: String(title), text: String(text) }); },
    // Both give null when the user thinks better of it.
    ask(o) { return later('ask', { title: String(o.title || ''), value: String(o.value ?? ''), secret: !!o.secret }); },
    async pick(o) {
      const options = (o.options || []).map(x => typeof x === 'object' ? { id: String(x.id), label: String(x.label ?? x.id), on: !!x.on } : { id: String(x), label: String(x), on: false });
      const r = await later('pick', { title: String(o.title || ''), options, many: !!o.many });
      return r === null ? null : o.many ? r : r[0] ?? null;
    },
    hasIcon(name) { return call('icon', { name: String(name) }); },
    store: {
      get(key, or = null) { const v = call('get', { key: String(key) }); return v === null ? or : v; },
      set(key, value) { call('set', { key: String(key), value: value === undefined ? null : value }); },
    },
    batteries() { return later('batteries'); },
    power: {
      get() { return later('power'); },
      set(profile) { return later('setPower', { profile: String(profile) }); },
    },
    // A program on this computer: bar.channel('discord', { hello, message, closed }).
    channel(name, o = {}) {
      const id = next++;
      channels.set(id, o);
      try { call('connect', { id, channel: String(name), hello: o.hello ?? null }); } catch (e) { channels.delete(id); throw e; }
      return {
        send(message) { call('send', { id, message }); },
        close() { channels.delete(id); call('disconnect', { id }); },
      };
    },
    log(...a) { call('log', { text: a.map(x => typeof x === 'string' ? x : stringify(x)).join(' ') }); },
  };
  Object.freeze(bar.store); Object.freeze(bar.power);
  Object.defineProperty(globalThis, 'bar', { value: Object.freeze(bar) });
  Object.defineProperty(globalThis, 'console', { value: Object.freeze({ log: bar.log, info: bar.log, warn: bar.log, error: bar.log }) });

  return text => {
    const e = parse(text);
    switch (e.type) {
      case 'settings': {
        const first = e.first;
        settings = e.settings;
        if (!first) for (const f of onSettings) run(f);
        break;
      }
      case 'timer': { const f = timers.get(e.id); if (f) run(f); break; }
      case 'done': {
        const w = waiting.get(e.id);
        waiting.delete(e.id);
        if (w) 'error' in e ? w.no(Object.assign(new Error(e.error), e.code ? { code: e.code } : {})) : w.yes(e.value);
        break;
      }
      case 'click': case 'menu': case 'scroll': {
        const f = handlers.get(e.type === 'menu' ? e.id : `${e.id}/${e.type}`);
        if (f) run(f, e.by);
        break;
      }
      case 'panel': {
        const p = panels.get(e.id);
        if (e.what === 'closed') panels.delete(e.id);
        const f = p && p.get(e.what);
        if (f) run(f);
        break;
      }
      case 'message': { const c = channels.get(e.id); if (c && c.message) run(c.message, e.message); break; }
      case 'closed': { const c = channels.get(e.id); channels.delete(e.id); if (c && c.closed) run(c.closed, e.why); break; }
    }
  };
})()
