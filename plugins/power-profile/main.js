const KNOWN = { performance: ['Performance', 'speedometer'], balanced: ['Balanced', 'scale-balance'], 'power-saver': ['Power saver', 'leaf'] };
const word = p => (KNOWN[p] || [p])[0];
let last;

async function look() { last = await bar.power.get(); draw(); }
async function use(p) {
  last = { ...last, now: p };
  draw();
  try { await bar.power.set(p); } finally { await look(); }
}
function draw() {
  const { now, profiles } = last;
  bar.show([{
    id: 'profile',
    icon: (KNOWN[now] || ['', 'speedometer-medium'])[1],
    text: bar.settings.names ? word(now) : '',
    title: 'Power profile',
    tone: now === 'performance' ? 'accent' : now === 'power-saver' ? 'good' : 'normal',
    click: () => use(profiles[(profiles.indexOf(now) + 1) % profiles.length]),
    menu: profiles.map(p => ({ label: word(p), checked: p === now, click: () => use(p) })),
  }]);
}

bar.onSettings(() => last && draw());
bar.every(10, look);
