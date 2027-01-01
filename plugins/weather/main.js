const SKY = [[0, 'Clear', 'weather-sunny'], [2, 'Partly cloudy', 'weather-partly-cloudy'], [3, 'Cloudy', 'weather-cloudy'], [48, 'Fog', 'weather-fog'], [67, 'Rain', 'weather-rainy'], [77, 'Snow', 'weather-snowy'], [82, 'Showers', 'weather-pouring'], [86, 'Snow showers', 'weather-snowy-heavy'], [99, 'Thunderstorm', 'weather-lightning']];
const sky = code => SKY.find(s => code <= s[0]) || SKY[3];
let place = null;

async function get(url) {
  const r = await bar.fetch(url);
  if (!r.ok) throw new Error(`Open-Meteo answered ${r.status}`);
  return r.json();
}

async function look() {
  const { town, units } = bar.settings;
  if (!town.trim()) return bar.show([{ id: 'setup', icon: 'weather-partly-cloudy', text: 'Choose a town', click: () => bar.setup('town') }]);
  if (!place || place.asked !== town) {
    const f = await get(`https://geocoding-api.open-meteo.com/v1/search?count=1&name=${encodeURIComponent(town.trim())}`);
    if (!f.results) return bar.show([{ id: 'setup', icon: 'map-marker-question', text: `${town}?`, click: () => bar.setup('town') }]);
    place = { ...f.results[0], asked: town };
  }
  const w = await get(`https://api.open-meteo.com/v1/forecast?latitude=${place.latitude}&longitude=${place.longitude}&current=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5&temperature_unit=${units}`);
  const [, words, icon] = sky(w.current.weather_code);
  const day = t => new Date(`${t}T12:00:00Z`).toUTCString().slice(0, 3);
  bar.show([{
    id: 'now',
    icon: icon === 'weather-sunny' && !w.current.is_day ? 'weather-night' : icon,
    text: `${Math.round(w.current.temperature_2m)}°`,
    title: `${place.name}: ${words}`,
    menu: w.daily.time.map((t, n) => ({ label: `${n ? day(t) : 'Today'}  ${Math.round(w.daily.temperature_2m_min[n])}° – ${Math.round(w.daily.temperature_2m_max[n])}°  ${sky(w.daily.weather_code[n])[1]}` })),
  }]);
}

bar.onSettings(look);
bar.every(900, look);
