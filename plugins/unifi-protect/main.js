let cameras = bar.store.get('cameras', []);
let trouble = null; // { text, fix }
let panel = null, big = null, wake = () => {};
const failed = new Set();

const host = () => (bar.settings.url.match(/^https:\/\/[^/?#]+/) || [''])[0];
const ready = () => host() && bar.settings.key;
const headers = () => ({ 'X-API-KEY': bar.settings.key });
const api = path => `${host()}/proxy/protect/integration/v1${path}`;
const online = c => c.state === 'CONNECTED';

function refused(status) {
  if (status === 401 || status === 403) return { text: 'API key refused', fix: async () => { if (await bar.setup('key')) await look(); } };
  if (status === 404) return { text: 'No Protect there', fix: async () => { if (await bar.setup('url')) await look(); } };
  return { text: `Protect answered ${status}`, fix: look };
}

// The cameras there are; their pictures are fetched only while the panel is open.
async function look() {
  if (!ready()) return draw();
  try {
    const r = await bar.fetch(api('/cameras'), { headers: headers() });
    if (r.ok) {
      const list = r.json().map(c => ({ id: c.id, name: c.name || 'Camera', state: c.state, sharp: (c.featureFlags || {}).supportFullHdSnapshot !== false, below: !!c.hasPackageCamera }));
      list.sort((a, b) => a.name.localeCompare(b.name));
      if (JSON.stringify(list) !== JSON.stringify(cameras)) bar.store.set('cameras', cameras = list);
      trouble = null;
    } else trouble = refused(r.status);
  } catch (e) {
    trouble = e.code === 'certificate'
      ? { text: 'Trust console…', fix: async () => { if (await bar.trust(host())) await look(); } }
      : { text: 'Protect not reached', fix: look };
    bar.log(e.message);
  }
  draw();
}

// Some doorbells have a second camera that looks down at parcels.
const views = () => cameras.flatMap(c => [{ ...c, key: c.id }, ...(c.below ? [{ ...c, key: `${c.id}/package`, name: `${c.name} (parcels)`, query: 'channel=package', sharp: false }] : [])]);

async function picture(v, large) {
  const ask = [v.query, large && v.sharp ? 'highQuality=true' : ''].filter(Boolean).join('&');
  let ok = false;
  try {
    ok = (await bar.picture(v.key, api(`/cameras/${v.id}/snapshot${ask ? `?${ask}` : ''}`), { headers: headers() })).ok;
  } catch (e) { bar.log(`${v.name}: ${e.message}`); }
  if (ok === failed.has(v.key)) { if (ok) failed.delete(v.key); else failed.add(v.key); spread(); }
}

function card(v) {
  const off = !online(v), bad = failed.has(v.key);
  return {
    id: v.key, label: v.name, picture: off || bad ? '' : v.key, icon: off || bad ? 'cctv-off' : 'cctv',
    note: off ? 'offline' : bad ? 'no picture' : '', tone: off || bad ? 'dim' : 'normal',
    click: big ? undefined : () => { big = v.key; spread(); wake(); },
  };
}

function content() {
  const all = views(), one = all.find(v => v.key === big);
  const away = { icon: 'open-in-new', label: 'Open Protect', click: () => { bar.open(`${host()}/protect`); panel.close(); } };
  if (one) return { title: one.name, back: () => { big = null; spread(); wake(); }, buttons: [away], cards: [card(one)] };
  return { title: 'Cameras', note: trouble ? trouble.text : all.length ? '' : 'Protect has no cameras', buttons: [away], cards: all.map(card) };
}
const spread = () => { if (panel && panel.open) panel.show(content()); };

const rest = s => new Promise(done => { const t = bar.after(s, done); wake = () => { bar.stop(t); done(); }; });

async function open() {
  big = null;
  failed.clear();
  const mine = panel = bar.panel(content());
  look().then(spread);
  while (mine.open) {
    const now = big, todo = views().filter(v => online(v) && (!now || v.key === now));
    // A few at a time, so a small console is not asked for all of them at once.
    await Promise.all([0, 1, 2, 3].map(async () => {
      while (mine.open && big === now && todo.length) await picture(todo.shift(), !!now);
    }));
    if (mine.open && big === now) await rest(now ? 0.7 : 2);
  }
}

async function setUp() {
  if (!host() && !await bar.setup('url')) return;
  if (!bar.settings.key) await bar.setup('key');
}

function draw() {
  const word = bar.settings.word;
  if (!ready()) {
    bar.menu([{ label: 'Set up…', click: setUp }]);
    return bar.show([{ id: 'protect', icon: 'cctv', text: 'Set up', title: 'UniFi Protect', click: setUp }]);
  }
  const off = cameras.filter(c => !online(c));
  bar.menu([
    ...(trouble ? [{ label: trouble.text, click: trouble.fix }] : off.slice(0, 6).map(c => ({ label: `${c.name} is offline` }))),
    { label: 'Open Protect in the browser', click: () => bar.open(`${host()}/protect`) },
  ]);
  if (trouble) return bar.show([{ id: 'protect', icon: 'cctv', text: trouble.text, tone: 'warn', title: 'UniFi Protect', click: trouble.fix }]);
  bar.show([{ id: 'protect', icon: 'cctv', text: word ? 'Protect' : '', note: off.length ? `${off.length} offline` : '', title: 'UniFi Protect', click: open }]);
}

bar.onSettings(() => { trouble = null; look(); });
draw();
bar.every(60, look);
