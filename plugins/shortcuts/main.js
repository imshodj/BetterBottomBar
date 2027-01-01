// Each button: { kind: 'app' | 'web' | 'command', value, label, icon }
let buttons = bar.store.get('buttons', []);
const keep = () => { bar.store.set('buttons', buttons); draw(); };

function press(b) {
  if (b.kind === 'app') bar.launch(b.value);
  else if (b.kind === 'web') bar.open(b.value);
  else bar.start('sh', ['-c', b.value]);
}

async function add(kind) {
  if (kind === 'app') {
    const apps = await bar.apps();
    const id = await bar.pick({ title: 'Which app?', options: apps });
    if (!id) return;
    buttons.push({ kind, value: id, label: apps.find(a => a.id === id).label, icon: '' });
    return keep();
  }
  let value = await bar.ask({ title: kind === 'web' ? 'Which web page?' : 'Which command?' });
  if (!value || !(value = value.trim())) return;
  if (kind === 'web' && !/^https?:\/\//.test(value)) value = `https://${value}`;
  const label = await bar.ask({ title: 'What should the button be called?', value: kind === 'web' ? value.replace(/^https?:\/\/(www\.)?/, '').split('/')[0] : value.split(' ')[0] });
  if (label === null) return;
  buttons.push({ kind, value, label: label.trim() || value, icon: kind === 'web' ? 'web' : 'console' });
  keep();
}

async function icon(b) {
  const name = await bar.ask({ title: 'Icon name, from pictogrammers.com/library/mdi (such as rocket-launch)', value: b.icon });
  if (name === null) return;
  const n = name.trim().replace('mdi:', '');
  if (n && !bar.hasIcon(n)) throw new Error(`there is no icon called ${n}`);
  b.icon = n;
  keep();
}

function move(b, by) {
  const i = buttons.indexOf(b), to = i + by;
  if (to < 0 || to >= buttons.length) return;
  buttons.splice(i, 1);
  buttons.splice(to, 0, b);
  keep();
}

function draw() {
  bar.menu([
    { label: 'Add an app…', click: () => add('app') },
    { label: 'Add a web page…', click: () => add('web') },
    { label: 'Add a command…', click: () => add('command') },
  ]);
  if (!buttons.length) return bar.show([{ id: 'add', icon: 'plus', text: 'Add a shortcut', click: () => add('app') }]);
  bar.show(buttons.map((b, n) => ({
    id: n,
    app: b.kind === 'app' && !b.icon ? b.value : '',
    icon: b.icon || 'application',
    text: bar.settings.names ? b.label : '',
    title: b.label,
    click: () => press(b),
    menu: [
      { label: 'Rename…', async click() { const l = await bar.ask({ title: 'What should the button be called?', value: b.label }); if (l && l.trim()) { b.label = l.trim(); keep(); } } },
      { label: 'Change the icon…', click: () => icon(b) },
      ...(b.kind === 'app' ? [] : [{ label: b.kind === 'web' ? 'Change the address…' : 'Change the command…', async click() { const v = await bar.ask({ title: b.kind === 'web' ? 'Which web page?' : 'Which command?', value: b.value }); if (v && v.trim()) { b.value = v.trim(); keep(); } } }]),
      { label: 'Move left', click: () => move(b, -1) },
      { label: 'Move right', click: () => move(b, 1) },
      { label: 'Remove', click() { buttons = buttons.filter(x => x !== b); keep(); } },
    ],
  })));
}

bar.onSettings(draw);
draw();
