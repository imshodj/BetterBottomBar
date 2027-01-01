const SWITCHES = ['light', 'switch', 'fan', 'input_boolean', 'humidifier', 'automation'];
const RUNS = ['scene', 'script', 'button', 'input_button'];
const KINDS = {
  light: ['Lights', 'lightbulb'], switch: ['Switches', 'toggle-switch'], fan: ['Fans', 'fan'], input_boolean: ['Toggles', 'toggle-switch'],
  scene: ['Scenes', 'palette'], script: ['Scripts', 'script-text'], automation: ['Automations', 'robot'], button: ['Buttons', 'gesture-tap-button'], input_button: ['Buttons', 'gesture-tap-button'],
  cover: ['Covers', 'window-shutter'], lock: ['Locks', 'lock'], climate: ['Climate', 'thermostat'], media_player: ['Media players', 'speaker'], humidifier: ['Humidifiers', 'air-humidifier'],
  sensor: ['Sensors', 'gauge'], binary_sensor: ['Sensors', 'radiobox-marked'], person: ['People', 'account'], weather: ['Weather', 'weather-partly-cloudy'], vacuum: ['Vacuums', 'robot-vacuum'],
};
const CLASS_ICONS = { temperature: 'thermometer', humidity: 'water-percent', power: 'flash', energy: 'lightning-bolt', battery: 'battery', illuminance: 'brightness-5', door: 'door', window: 'window-closed', motion: 'motion-sensor' };

let chosen = bar.store.get('entities', []);
const states = new Map();
let known = false;

const domain = id => id.split('.')[0];
const name = s => s.attributes.friendly_name || s.entity_id;
const ready = () => bar.settings.url && bar.settings.token;

async function api(path, json) {
  const { url, token } = bar.settings;
  const r = await bar.fetch(url + path, { method: json ? 'POST' : 'GET', headers: { Authorization: `Bearer ${token}` }, json });
  if (r.status === 401) throw new Error('Home Assistant does not accept the access token');
  if (r.status === 404 && path.startsWith('/api/states/')) return null;
  if (!r.ok) throw new Error(`Home Assistant answered ${r.status}`);
  return r.json();
}

async function refresh() {
  if (!ready()) return draw();
  // All at once beyond a handful: one larger answer is then cheaper than many small ones.
  if (chosen.length > 8) {
    const all = await api('/api/states');
    states.clear();
    for (const s of all) if (chosen.includes(s.entity_id)) states.set(s.entity_id, s);
  } else {
    await Promise.all(chosen.map(async id => {
      const s = await api(`/api/states/${id}`);
      if (s) states.set(id, s); else states.delete(id);
    }));
  }
  known = true;
  draw();
}

let again = 0;
const soon = () => { bar.stop(again); again = bar.after(0.7, refresh); };

async function service(id, what, data = {}, guess, more = {}) {
  // Shown at once; the next look at Home Assistant puts it right if it did not work.
  const s = states.get(id);
  if (s && guess) { states.set(id, { ...s, state: guess, attributes: { ...s.attributes, ...more } }); draw(); }
  const [d, w] = what.includes('.') ? what.split('.') : [domain(id), what];
  try { await api(`/api/services/${d}/${w}`, { entity_id: id, ...data }); } finally { soon(); }
}

function icon(s, usual) {
  const own = (s.attributes.icon || '').replace('mdi:', '');
  if (own && bar.hasIcon(own)) return own;
  return CLASS_ICONS[s.attributes.device_class] || usual;
}

function part(id) {
  const s = states.get(id), d = domain(id);
  const usual = (KINDS[d] || ['', 'help-circle-outline'])[1];
  const menu = [];
  const rest = [
    { label: 'Remove from the bar', click() { chosen = chosen.filter(x => x !== id); bar.store.set('entities', chosen); draw(); } },
  ];
  if (!s || s.state === 'unavailable') return { id, icon: usual, tone: 'dim', title: s ? name(s) : id, text: bar.settings.names ? (s ? name(s) : id) : '', menu: [{ label: s ? 'Not available right now' : 'Home Assistant does not know it' }, ...rest] };
  const label = bar.settings.names ? name(s) : '';
  const p = { id, icon: icon(s, usual), title: name(s), text: label };
  const on = s.state === 'on';

  if (SWITCHES.includes(d)) {
    p.on = on;
    p.click = () => service(id, 'homeassistant.toggle', {}, on ? 'off' : 'on');
    if (d === 'light' && (s.attributes.supported_color_modes || []).some(m => m !== 'onoff')) {
      const now = on ? Math.round((s.attributes.brightness || 0) / 2.55) : 0;
      p.scroll = by => {
        const to = Math.max(0, Math.min(100, now + by * 10));
        service(id, to ? 'turn_on' : 'turn_off', to ? { brightness_pct: to } : {}, to ? 'on' : 'off', { brightness: to * 2.55 });
      };
      for (const n of [100, 50, 20]) menu.push({ label: `${n}% bright`, checked: on && Math.abs(now - n) < 6, click: () => service(id, 'turn_on', { brightness_pct: n }, 'on') });
    }
  } else if (RUNS.includes(d)) {
    p.click = () => service(id, { scene: 'turn_on', script: 'turn_on' }[d] || 'press');
  } else if (d === 'lock') {
    // A slip on the bar must not open the house: a click only ever locks.
    const locked = s.state === 'locked';
    p.icon = locked ? 'lock' : 'lock-open-variant';
    if (!locked) { p.tone = 'warn'; p.click = () => service(id, 'lock'); }
    menu.push(locked ? { label: 'Unlock', click: () => service(id, 'unlock') } : { label: 'Lock', click: () => service(id, 'lock') });
  } else if (d === 'cover') {
    p.on = s.state !== 'closed';
    if (!['garage', 'door', 'gate'].includes(s.attributes.device_class)) p.click = () => service(id, 'toggle');
    menu.push({ label: 'Open', click: () => service(id, 'open_cover') }, { label: 'Close', click: () => service(id, 'close_cover') }, { label: 'Stop', click: () => service(id, 'stop_cover') });
  } else if (d === 'climate') {
    const { current_temperature: now, temperature: want } = s.attributes;
    p.text = [label, now === undefined || now === null ? '' : `${now}°`].filter(Boolean).join(' ');
    if (want !== undefined && want !== null) {
      p.note = `→ ${want}°`;
      const step = s.attributes.target_temp_step || 0.5;
      p.scroll = by => service(id, 'set_temperature', { temperature: want + by * step }, s.state, { temperature: want + by * step });
    }
    for (const m of (s.attributes.hvac_modes || []).slice(0, 6)) menu.push({ label: m.replace('_', ' '), checked: s.state === m, click: () => service(id, 'set_hvac_mode', { hvac_mode: m }) });
  } else if (d === 'media_player') {
    p.on = s.state === 'playing';
    p.icon = p.on ? 'pause' : 'play';
    p.click = () => service(id, 'media_play_pause', {}, p.on ? 'paused' : 'playing');
    p.scroll = by => service(id, by > 0 ? 'volume_up' : 'volume_down');
    menu.push({ label: 'Next', click: () => service(id, 'media_next_track') }, { label: 'Previous', click: () => service(id, 'media_previous_track') });
  } else {
    let v = s.state;
    if (d === 'binary_sensor') { p.on = on; v = on ? 'on' : 'off'; }
    const n = Number(v);
    if (v !== '' && !Number.isNaN(n)) v = String(Math.round(n * 10) / 10);
    const unit = s.attributes.unit_of_measurement || '';
    p.text = label ? label : v + (unit && !unit.startsWith('°') ? ' ' : '') + unit;
    if (label) p.note = v + (unit && !unit.startsWith('°') ? ' ' : '') + unit;
  }
  p.menu = [...menu, ...rest];
  return p;
}

async function choose() {
  const all = (await api('/api/states')).filter(s => KINDS[domain(s.entity_id)]);
  const order = Object.keys(KINDS);
  all.sort((a, b) => order.indexOf(domain(a.entity_id)) - order.indexOf(domain(b.entity_id)) || name(a).localeCompare(name(b)));
  const got = await bar.pick({ title: 'What should the bar show?', many: true, options: all.map(s => ({ id: s.entity_id, label: `${KINDS[domain(s.entity_id)][0]}: ${name(s)}`, on: chosen.includes(s.entity_id) })) });
  if (!got) return;
  // Those that stay keep their place.
  chosen = [...chosen.filter(id => got.includes(id)), ...got.filter(id => !chosen.includes(id))];
  bar.store.set('entities', chosen);
  await refresh();
}

async function setUp() {
  if (!bar.settings.url && !await bar.setup('url')) return;
  if (!bar.settings.token) await bar.setup('token');
}

function draw() {
  bar.menu(ready() ? [
    { label: 'Choose what to show…', click: choose },
    { label: 'Open Home Assistant', click: () => bar.open(bar.settings.url) },
  ] : [{ label: 'Set up…', click: setUp }]);
  if (!ready()) return bar.show([{ id: 'setup', icon: 'home-assistant', text: 'Set up', click: setUp }]);
  if (!chosen.length) return bar.show([{ id: 'choose', icon: 'home-assistant', text: 'Choose devices', click: choose }]);
  bar.show(known ? chosen.map(part) : [{ id: 'wait', icon: 'home-assistant', tone: 'dim' }]);
}

bar.onSettings(() => { known = false; refresh(); });
draw();
bar.every(3, refresh);
