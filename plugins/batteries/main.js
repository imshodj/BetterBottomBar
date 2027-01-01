const ICONS = { mouse: 'mouse', keyboard: 'keyboard', headset: 'headset', gamepad: 'gamepad-variant', device: 'battery-bluetooth' };
const warned = new Set();

const own = b => b.charging ? 'battery-charging' : b.level > 0.95 ? 'battery' : `battery-${Math.max(1, Math.round(b.level * 10))}0`;

async function look() {
  const { asleep, low } = bar.settings;
  const all = (await bar.batteries()).filter(b => b.online || asleep);
  for (const b of all) {
    const is = b.level * 100 < low && !b.charging;
    if (is && !warned.has(b.name)) { warned.add(b.name); bar.notify(`${b.name} is running low`, `${Math.round(b.level * 100)}% left`); }
    if (!is && b.level * 100 > low + 5) warned.delete(b.name);
  }
  bar.show(all.length ? all.map((b, n) => ({
    id: n,
    icon: b.kind === 'system' ? own(b) : ICONS[b.kind] || ICONS.device,
    text: `${Math.round(b.level * 100)}%`,
    like: '88%',
    note: b.charging ? 'charging' : '',
    tone: b.level * 100 < low ? 'bad' : b.level * 100 < low + 10 ? 'warn' : b.online ? 'normal' : 'dim',
    title: b.name,
    menu: [{ label: `${Math.round(b.level * 100)}%${b.charging ? ', charging' : ''}${b.online ? '' : ', asleep (last known)'}` }],
  })) : [{ id: 'none', icon: 'battery-off-outline', tone: 'dim', title: 'Batteries', menu: [{ label: 'Nothing here reports a battery' }] }]);
}

bar.onSettings(look);
bar.every(60, look);
