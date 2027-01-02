const SKY = [[0, 'Clear', 'weather-sunny'], [2, 'Partly cloudy', 'weather-partly-cloudy'], [3, 'Cloudy', 'weather-cloudy'], [48, 'Fog', 'weather-fog'], [67, 'Rain', 'weather-rainy'], [77, 'Snow', 'weather-snowy'], [82, 'Showers', 'weather-pouring'], [86, 'Snow showers', 'weather-snowy-heavy'], [99, 'Thunderstorm', 'weather-lightning']];
const sky = code => SKY.find(s => code <= s[0]) || SKY[3];

async function look() {
  const base = (bar.settings.url || '').replace(/\/$/, '');
  if (!base) return bar.show([{ id: 'setup', icon: 'weather-partly-cloudy', text: 'Set a weather address', click: () => bar.setup('url') }]);
  const town = (bar.settings.town || '').trim();
  const units = bar.settings.units || 'celsius';
  const q = `town=${encodeURIComponent(town)}&units=${encodeURIComponent(units)}`;
  const r = await bar.fetch(`${base}${base.includes('?') ? '&' : '?'}${q}`);
  if (!r.ok) throw new Error(`Weather answered ${r.status}`);
  const w = r.json();
  const code = w.current?.weather_code ?? 3;
  const [, words, icon] = sky(code);
  const temp = Math.round(w.current?.temperature_2m ?? 0);
  const name = w.name || town || 'Weather';
  bar.show([{
    id: 'now',
    icon: icon === 'weather-sunny' && w.current && !w.current.is_day ? 'weather-night' : icon,
    text: `${temp}°`,
    title: `${name}: ${words}`,
    menu: (w.daily?.time || []).map((t, n) => ({ label: `${n ? t : 'Today'}  ${Math.round(w.daily.temperature_2m_min[n])}° – ${Math.round(w.daily.temperature_2m_max[n])}°` })),
  }]);
}

bar.onSettings(look);
bar.every(900, look);
