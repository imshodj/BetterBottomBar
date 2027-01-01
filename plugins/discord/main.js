// Discord's desktop app answers on a local socket. Which commands there are:
// https://docs.discord.com/developers/topics/rpc
const SCOPES = ['rpc', 'rpc.voice.read', 'rpc.voice.write', 'identify'];
let link = null, state = 'off', voice = {}, channel = null, people = new Set();
let favourites = bar.store.get('favourites', []);
let nonce = 0;
const waiting = new Map();

const ready = () => bar.settings.client_id.trim() && bar.settings.client_secret;

function ask(cmd, args = {}, evt) {
  return new Promise((yes, no) => {
    if (!link) return no(new Error('Discord is not connected'));
    const n = String(++nonce);
    waiting.set(n, { yes, no });
    link.send({ cmd, args, nonce: n, ...(evt ? { evt } : {}) });
  });
}

function connect() {
  if (link || !ready()) return draw();
  try {
    link = bar.channel('discord', { hello: { v: 1, client_id: bar.settings.client_id.trim() }, message: heard, closed });
    state = 'connecting';
  } catch (e) {
    state = 'off'; // Discord is not running; the next try may find it.
  }
  draw();
}

function closed(why) {
  link = null;
  for (const w of waiting.values()) w.no(new Error(why));
  waiting.clear();
  channel = null; voice = {}; people = new Set();
  state = 'off';
  draw();
  if (/client/i.test(why)) throw new Error(`Discord: ${why}`);
}

async function heard(m) {
  if (m.nonce && waiting.has(m.nonce)) {
    const w = waiting.get(m.nonce);
    waiting.delete(m.nonce);
    return m.evt === 'ERROR' ? w.no(Object.assign(new Error(`Discord: ${m.data.message}`), { code: m.data.code })) : w.yes(m.data);
  }
  const id = m.data && m.data.user && m.data.user.id;
  switch (m.evt) {
    case 'READY': return enter();
    case 'VOICE_SETTINGS_UPDATE': voice = m.data; return draw();
    case 'VOICE_CHANNEL_SELECT': return follow(m.data.channel_id ? await ask('GET_CHANNEL', { channel_id: m.data.channel_id }) : null);
    case 'VOICE_STATE_CREATE': people.add(id); return draw();
    case 'VOICE_STATE_DELETE': people.delete(id); return draw();
  }
}

async function token(form) {
  const r = await bar.fetch('https://discord.com/api/oauth2/token', { method: 'POST', form: { client_id: bar.settings.client_id.trim(), client_secret: bar.settings.client_secret, ...form } });
  if (!r.ok) throw new Error(`Discord did not accept the app (${r.status}); check the client secret and that http://localhost is under Redirects`);
  const t = r.json();
  bar.store.set('tokens', { access: t.access_token, refresh: t.refresh_token });
  return t.access_token;
}

async function enter() {
  const kept = bar.store.get('tokens');
  if (!kept) { state = 'stranger'; return draw(); }
  try {
    await ask('AUTHENTICATE', { access_token: kept.access });
  } catch (e) {
    try {
      await ask('AUTHENTICATE', { access_token: await token({ grant_type: 'refresh_token', refresh_token: kept.refresh }) });
    } catch (e) {
      bar.store.set('tokens', null);
      state = 'stranger';
      return draw();
    }
  }
  await settle();
}

// Discord itself asks the user whether that is all right.
async function authorize() {
  const { code } = await ask('AUTHORIZE', { client_id: bar.settings.client_id.trim(), scopes: SCOPES });
  await ask('AUTHENTICATE', { access_token: await token({ grant_type: 'authorization_code', code, redirect_uri: 'http://localhost' }) });
  await settle();
}

async function settle() {
  state = 'on';
  voice = await ask('GET_VOICE_SETTINGS');
  await ask('SUBSCRIBE', {}, 'VOICE_SETTINGS_UPDATE');
  await ask('SUBSCRIBE', {}, 'VOICE_CHANNEL_SELECT');
  await follow(await ask('GET_SELECTED_VOICE_CHANNEL'));
}

async function follow(c) {
  const before = channel;
  channel = c;
  people = new Set(((c && c.voice_states) || []).map(v => v.user.id));
  draw();
  for (const [ch, cmd] of [[before, 'UNSUBSCRIBE'], [c, 'SUBSCRIBE']]) {
    if (!ch || (before && c && before.id === c.id)) continue;
    for (const e of ['VOICE_STATE_CREATE', 'VOICE_STATE_DELETE']) await ask(cmd, { channel_id: ch.id }, e);
  }
}

const mute = async () => { voice = { ...voice, ...await ask('SET_VOICE_SETTINGS', { mute: !(voice.mute || voice.deaf), ...(voice.deaf ? { deaf: false } : {}) }) }; draw(); };
const deafen = async () => { voice = { ...voice, ...await ask('SET_VOICE_SETTINGS', { deaf: !voice.deaf }) }; draw(); };
// `force` moves out of the channel one is in, which is what clicking another one means.
const join = async id => { await ask('SELECT_VOICE_CHANNEL', { channel_id: id, force: true }); };
const leave = async () => { await ask('SELECT_VOICE_CHANNEL', { channel_id: null }); };

async function choose() {
  const { guilds } = await ask('GET_GUILDS');
  const options = [];
  for (const g of guilds) {
    const { channels } = await ask('GET_CHANNELS', { guild_id: g.id });
    // 2 is a voice channel, 13 a stage.
    for (const c of channels) if (c.type === 2 || c.type === 13) options.push({ id: c.id, label: `${g.name}: ${c.name}`, name: c.name, on: favourites.some(f => f.id === c.id) });
  }
  const got = await bar.pick({ title: 'Which voice channels should have a button?', many: true, options });
  if (!got) return;
  favourites = got.map(id => { const o = options.find(o => o.id === id); return { id, name: o.name, label: o.label }; });
  bar.store.set('favourites', favourites);
  draw();
}

async function setUp() {
  if (!bar.settings.client_id.trim()) {
    bar.open('https://discord.com/developers/applications');
    if (!await bar.setup('client_id')) return;
  }
  if (!bar.settings.client_secret) await bar.setup('client_secret');
}

function draw() {
  const names = bar.settings.names;
  if (!ready()) {
    bar.menu([
      { label: '1. Make an app (opens Discord’s site)', click: () => bar.open('https://discord.com/developers/applications') },
      { label: '2. OAuth2, Redirects: add http://localhost' },
      { label: '3. Enter the client ID and secret…', click: setUp },
    ]);
    return bar.show([{ id: 'setup', icon: 'microphone-settings', text: 'Set up Discord', click: setUp }]);
  }
  if (state === 'stranger') { bar.menu([]); return bar.show([{ id: 'connect', icon: 'link-variant', text: 'Connect Discord', click: authorize }]); }
  if (state !== 'on') { bar.menu([]); return bar.show([{ id: 'off', icon: 'microphone-off', tone: 'dim', title: 'Discord', menu: [{ label: state === 'off' ? 'Discord is not running' : 'Connecting…' }] }]); }

  const silent = voice.mute || voice.deaf;
  const parts = [
    { id: 'mute', icon: silent ? 'microphone-off' : 'microphone', tone: silent ? 'bad' : 'normal', title: silent ? 'Muted' : 'Microphone on', click: mute },
    { id: 'deafen', icon: voice.deaf ? 'headphones-off' : 'headphones', tone: voice.deaf ? 'bad' : 'normal', title: voice.deaf ? 'Deafened' : 'Sound on', click: deafen },
  ];
  for (const f of favourites) if (!channel || channel.id !== f.id) parts.push({ id: f.id, icon: 'volume-high', tone: 'dim', text: names ? f.name : '', title: `Join ${f.label}`, click: () => join(f.id) });
  if (channel) parts.push({ id: 'leave', icon: 'phone-hangup', tone: 'accent', text: names ? channel.name || 'Call' : '', note: people.size > 1 ? String(people.size) : '', title: `Leave ${channel.name || 'the call'}`, click: leave });
  bar.menu([
    ...favourites.slice(0, 10).map(f => ({ label: `Join ${f.label}`, checked: !!channel && channel.id === f.id, click: () => join(f.id) })),
    ...(channel ? [{ label: 'Leave voice', click: leave }] : []),
    { label: 'Choose channels…', click: choose },
  ]);
  bar.show(parts);
}

bar.onSettings(() => { if (link) { link.close(); closed('settings changed'); } connect(); });
connect();
bar.every(8, connect);
