# Writing a BetterBottomBar plugin

A plugin is a folder with two files: `plugin.toml` says what it is and what it may do, `main.js` does it.
It shows a short row of **parts** (an icon, some text, a ring, a small chart) in a bubble on the bar, and reacts to
clicks, scrolling and its right-click menu. This page is the complete interface; there is nothing else.

## A whole plugin

`plugin.toml`
```toml
id = "bitcoin"                  # the folder's name: small letters, digits, dashes
name = "Bitcoin"
version = "1.0.0"               # numbers and dots
api = 1
author = "You"
description = "The price of a Bitcoin."
icon = "bitcoin"

[permissions]
network = ["api.coinbase.com"]

[[settings]]
key = "currency"
label = "Currency"
type = "choice"
options = ["USD", "EUR"]
```

`main.js`
```js
async function look() {
  const { currency } = bar.settings;
  const r = await bar.fetch(`https://api.coinbase.com/v2/prices/BTC-${currency}/spot`);
  if (!r.ok) throw new Error(`Coinbase answered ${r.status}`);
  const price = Number(r.json().data.amount);
  bar.show([{ id: 'price', icon: 'bitcoin', text: Math.round(price).toLocaleString(), note: currency, like: '888,888', click: look }]);
}
bar.onSettings(look);
bar.every(60, look);
```

## Trying it

```
betterbottombar plugin check .                              # runs it for 3 seconds without a bar, clicks every part
betterbottombar plugin check . --set currency=EUR --seconds 6
betterbottombar plugin icons bitcoin                        # which icons there are
```
`check` prints what the plugin shows, asks for and logs, and ends with `no problems` (exit code 0) or the last
problem (1). Requests over the network are real; programs, dialogs and power changes are only written down.
On the bar, a plugin starts again by itself whenever its files change. If `[permissions]` changed it waits until the
user agrees again.

## The language

Modern JavaScript (ES2023) in strict mode. `await` works at the top level. There is **no** `import`, `require`, `fetch`,
`setTimeout`, `window`, `document`, `process` or file access: only the language and `bar`. `console.log` works.
A plugin has 64 MB of memory and may work for 1.5 seconds without a pause before it is stopped; waiting for an `await`
does not count. Anything thrown is shown to the user as what is wrong, so throw errors with words that help them.
A problem goes away with the next `bar.show`.

## Showing

`bar.show(parts)` replaces everything the plugin shows. Call it whenever something changes. An empty list hides it.

| Part | |
|---|---|
| `id` | its name, needed once there are several or they move about |
| `icon` | a [Material Design icon](https://pictogrammers.com/library/mdi/) by name, `lightbulb` or `mdi:lightbulb` |
| `app` | an installed app's id, to show its icon instead |
| `text` | about 25 letters fit |
| `note` | smaller, dimmer words after it |
| `like` | the widest `text` to expect, so the bubble keeps its width: `'88%'` |
| `tone` | `normal`, `dim`, `accent`, `good`, `warn` or `bad`; there are no colours, so that it suits every theme |
| `on` | `true` lights it like a switch that is on |
| `ring` | 0 to 1: a ring around the icon |
| `chart` | up to 120 numbers from 0 to 1: a small line chart |
| `title` | its name at the top of its menu |
| `click` | a function |
| `scroll` | a function, called with 1 or more for up, -1 or less for down |
| `menu` | lines of its right-click menu |

A menu line is `{ label, checked, click }`. With `checked` it has a check mark or room for one; without `click` it is only
to read. `bar.menu(lines)` sets lines for the whole plugin, shown below those of the part. Up to 24 parts and 14 lines.

Keep it small: a bar is glanced at. One to four parts, words only where an icon does not do.

## A panel

`bar.panel({...})` unfolds a board of cards out of the part that was clicked. It opens only within ten seconds of a click
on the plugin, one at a time, and folds when the user clicks elsewhere, on the part again, or presses Escape.

```js
async function open() {
  const p = bar.panel({ title: 'Cameras', cards: [{ id: 'door', label: 'Front door', icon: 'cctv', picture: 'door', click: () => bar.log('door') }] });
  while (p.open) {
    await bar.picture('door', `${bar.settings.url}/door.jpg`, { headers: { 'X-API-KEY': bar.settings.key } });
    await new Promise(done => bar.after(2, done));
  }
}
```

It takes `title`, `note` (a few words after it), `back` (a function: shows an arrow), up to 3 `buttons`
(`{ icon, label, click }`), up to 30 `cards` and `closed` (a function). A card has `id`, `label`, `note`, `picture` (a name),
`icon` (while there is no picture), `tone` and `click`. One card gets all the room. `p.show({...})` changes the panel,
`p.close()` folds it, `p.open` tells whether it is still there.

`await bar.picture(name, url, { headers })` fetches a JPEG, PNG or WebP for the cards that name it, with the permissions of
`bar.fetch`, and gives `{ status, ok }`. Fetch only while the panel is open.

## Settings

Each `[[settings]]` has `key`, `label`, `type` and perhaps `default`, `help` (a sentence shown where it is typed),
`options` (for `choice`) and `https = true` (for a `url` that is only ever reached over https). Types: `text`, `secret` (tokens and passwords, never shown again), `url`, `number`, `switch`,
`choice`. The user finds them in the plugin's menu.

- `bar.settings` has all of them now, always of the right type. Text, secret and url are `''` until they are set.
- `bar.onSettings(f)` calls `f` after a change.
- `await bar.setup('key')` asks the user for one. It gives `true` if they answered; the value comes with `onSettings`.

If something has to be set first, show a part that says so and calls `bar.setup` on a click. Never ask before a click.

## Time

- `bar.every(seconds, f)` calls `f` at once and then again each time that long after it finished, 0.2 at the least.
- `bar.after(seconds, f)` calls it once. Both give a number that `bar.stop(number)` takes.

Look no more often than needed: a price once a minute, the weather four times an hour.

## Reaching out

Each needs a line under `[permissions]`, which the user reads before turning the plugin on. Ask for as little as possible.

| Permission | allows |
|---|---|
| `network = ["api.example.com"]` | `await bar.fetch(url, { method, headers, body, json, form })` over https to exactly these hosts |
| `network = ["setting:url"]` | the address the user typed into the setting `url` (of type `url`), http too |
| `network = ["*"]` | any host; the user is warned |
| `open = true` | `bar.open(url)` opens a web page |
| `apps = true` | `await bar.apps()` gives `[{ id, label }]`; `bar.launch(id)` starts one or brings it up |
| `run = ["git"]` | `await bar.run('git', ['status'])` gives `{ code, out, err }`, within 20 seconds; `bar.start(program, args)` is for programs that stay. `["*"]` allows any; the user is warned |
| `notify = true` | `bar.notify(title, text)` |
| `battery = true` | `await bar.batteries()` gives `[{ name, level, charging, kind, online }]`, level 0 to 1, kind `system`, `mouse`, `keyboard`, `headset`, `gamepad` or `device` |
| `power = true` | `await bar.power.get()` gives `{ now, profiles }`; `await bar.power.set(profile)` |
| `channels = ["discord"]` | `bar.channel('discord', { hello, message, closed })` talks to Discord's desktop app over its local RPC socket; gives `{ send(object), close() }` |

`bar.fetch` gives `{ status, ok, headers, text(), json() }`; `text()` and `json()` are not promises. `json:` sends an object
as JSON, `form:` as a form. It throws only if there was no answer. Redirects are not followed: they come back as 3xx with
`headers.location`. Answers are cut off at 8 MB.

`await bar.trust(url)` is for devices at home that made their own certificate. A request to one throws an error whose
`code` is `'certificate'`; `bar.trust` then shows the user the certificate and gives `true` if they trust it. Call it on
a click. It works for addresses the user typed (`setting:`) only, and only that certificate is accepted there from then on.

These need no permission:

- `bar.store.get(key, otherwise)` and `bar.store.set(key, value)` keep anything JSON can hold, 1 MB in all.
- `await bar.ask({ title, value, secret })` gives what the user typed, or `null`.
- `await bar.pick({ title, options: [{ id, label, on }], many: true })` gives the chosen ids, or `null`; without `many`, one id.
- `bar.hasIcon(name)` tells whether there is such an icon.
- `bar.log(...)` writes to the bar's log and to `plugin check`.

## Good manners

- Something that could do harm by a slip (unlocking a door, deleting) belongs in the menu, not on a click.
- Show the effect of a click at once, then correct it when the real answer comes.
- Keep tokens in a `secret` setting or in `bar.store`, and never put them in `text`, `title` or `bar.log`.

## Publishing

The marketplace reads lists. A list is a folder of plugins on any https site or in a GitHub repository, with the
`index.json` that `betterbottombar plugin index FOLDER > FOLDER/index.json` writes. Others add its address under `[plugins]` in
their `config.toml`: `lists = ["https://example.com/plugins/index.json"]`. Every file is checked against the list when it is
installed, so write the index again after each change, and raise `version`.
