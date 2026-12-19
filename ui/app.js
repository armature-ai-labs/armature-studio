// Armature Studio: one app for every robot and arm. Preact + htm, no build step.
// The page is served by the local service (service/armature_service) on 127.0.0.1. In the desktop app the
// Tauri shell adds window.__TAURI__: duck pages open in their own window, and each open duck can be stopped from here.
import { html, render, useState, useEffect, useRef, useCallback } from './vendor/preact-htm.module.js';

const tauri = window.__TAURI__?.core;
const inApp = !!tauri;

async function api(path, body, method) {
  const opts = { method: method || (body === undefined ? 'GET' : 'POST'), headers: { Accept: 'application/json' } };
  if (body !== undefined) { opts.headers['Content-Type'] = 'application/json'; opts.body = JSON.stringify(body); }
  try {
    const r = await fetch(path, opts);
    const data = await r.json().catch(() => ({}));
    return r.ok ? data : { ok: false, error: data.error || `HTTP ${r.status}` };
  } catch (e) {
    return { ok: false, error: 'Studio service is not answering' };
  }
}

const useRoute = () => {
  const get = () => (location.hash || '#/').slice(1) || '/';
  const [route, set] = useState(get());
  useEffect(() => { const on = () => set(get()); addEventListener('hashchange', on); return () => removeEventListener('hashchange', on); }, []);
  return route;
};

const Logo = ({ size = 28 }) => html`<img src="icon.svg" width=${size} height=${size} alt="" />`;

const time = (t) => new Date(t * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

// ---------- Stopping ----------
// Each device has its own Stop on its card and page. Stopping everything at once (Esc, the small "Stop all" in the top
// bar, the app menu) is there for when several devices are connected; with nothing connected there is nothing to stop.
async function stopAll(source) {
  if (tauri) {
    try { return await tauri.invoke('stop_all', { source }); } catch (e) { /* fall through to the service */ }
  }
  return api('/api/estop', { source });
}

// Ducks whose Studio is open in a window of this app: the ones the app can stop. Always none in a browser.
function useOpenDucks() {
  const [ids, setIds] = useState([]);
  const refresh = useCallback(async () => {
    if (!tauri) return;
    try {
      const next = (await tauri.invoke('open_ducks')).slice().sort();
      setIds((cur) => (cur.join() === next.join() ? cur : next));
    } catch { /* not in the app */ }
  }, []);
  useEffect(() => { refresh(); const t = setInterval(refresh, 1500); return () => clearInterval(t); }, [refresh]);
  return [ids, refresh];
}

async function stopDuck(duck) {
  let r;
  try { r = await tauri.invoke('stop_duck', { id: duck.id }); } catch (e) { r = { ok: false, result: String(e) }; }
  await api('/api/logs', { message: `E-STOP for ${duck.nickname}: ${r.result}`, level: r.ok ? 'warn' : 'error', device: duck.nickname, source: 'stop' });
  return r;
}

// ---------- Versions and updates ----------
const CHANNEL = { release: 'Release', 'pre-release': 'Pre-release', development: 'Development build' };

function openRelease(update, releasesUrl) {
  const tag = update?.tag || null;
  if (tauri) return tauri.invoke('open_releases', { tag }).catch(() => {});
  window.open(update?.url || releasesUrl || 'https://github.com/armature-ai-labs/armature-studio/releases', '_blank', 'noopener');
  return undefined;
}

function shortDate(iso) {
  if (!iso) return '';
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
}

// Release notes are CHANGELOG markdown: ### headings, "- " bullets (wrapped lines continue them), `code`.
function Notes({ text }) {
  if (!text) return null;
  const inline = (t) => t.replace(/\*\*/g, '').split(/(`[^`]+`)/).map((p) => (p.startsWith('`') && p.endsWith('`') ? html`<code>${p.slice(1, -1)}</code>` : p));
  const blocks = [];
  for (const raw of text.split('\n')) {
    const line = raw.trimEnd();
    if (!line.trim()) { blocks.push({ kind: 'gap' }); continue; }
    if (line.startsWith('### ')) blocks.push({ kind: 'h', text: line.slice(4) });
    else if (/^\s*[-*] /.test(line)) blocks.push({ kind: 'li', text: line.replace(/^\s*[-*] /, '') });
    else if (/^\s+/.test(line) && blocks.length && blocks[blocks.length - 1].kind === 'li') blocks[blocks.length - 1].text += ` ${line.trim()}`;
    else blocks.push({ kind: 'p', text: line });
  }
  const out = [];
  let list = null;
  for (const b of blocks) {
    if (b.kind === 'li') { (list ||= []).push(html`<li>${inline(b.text)}</li>`); continue; }
    if (list) { out.push(html`<ul>${list}</ul>`); list = null; }
    if (b.kind === 'h') out.push(html`<h3>${b.text}</h3>`);
    if (b.kind === 'p') out.push(html`<p>${inline(b.text)}</p>`);
  }
  if (list) out.push(html`<ul>${list}</ul>`);
  return html`<div class="notes">${out}</div>`;
}

function UpdateBanner({ update, about }) {
  if (!update?.available) return null;
  const l = update.latest;
  return html`<section class="panel update" role="status">
    <div class="row"><div class="grow"><h2>Armature Studio ${l.version} is available</h2>
      <p class="muted" style="margin:0">You have ${about?.version || update.current}. ${l.prerelease ? 'It is a pre-release. ' : ''}Released ${shortDate(l.published)}.</p></div>
      <a class="btn" href="#/settings">What's new</a>
      <button type="button" class="btn primary" onClick=${() => openRelease(l, about?.releases_url)}>Download</button></div></section>`;
}

function useEvents(onEvent) {
  const ref = useRef(onEvent);
  ref.current = onEvent;
  useEffect(() => {
    let ws, timer, dead = false;
    const open = () => {
      ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws/events`);
      ws.onmessage = (m) => { try { ref.current(JSON.parse(m.data)); } catch { /* ignore */ } };
      ws.onclose = () => { if (!dead) timer = setTimeout(open, 1500); ref.current({ type: 'down' }); };
    };
    open();
    return () => { dead = true; clearTimeout(timer); ws && ws.close(); };
  }, []);
}

function TopBar({ crumb, estop, live, connected }) {
  const press = () => stopAll('button');
  return html`<header class="top">
    <a class="brand" href="#/"><${Logo} /><b>Armature Studio</b></a>
    <span class="crumb">/ ${crumb}</span>
    <span class="grow"></span>
    <span class="mono muted">${live ? 'Service connected' : 'Service not answering'}</span>
    ${connected >= 2 || estop?.latched ? html`<button type="button" class="stopall" aria-pressed=${estop?.latched ? 'true' : 'false'} onClick=${press}
      aria-label=${`Stop all ${connected} connected devices (Esc)`} data-armature-id="studio.stop_all"><i></i>Stop all<small>Esc</small></button>` : null}
  </header>`;
}

function Latched({ estop }) {
  if (!estop?.latched) return null;
  const reset = () => api('/api/estop/reset', {});
  const res = estop.results || [];
  return html`<div class="latched" role="alert">
    <b>All hardware is stopped.</b>
    <span>${res.map((r) => `${r.name}: ${r.result}`).join(' · ')}</span>
    <span class="grow"></span>
    <button type="button" class="btn" onClick=${reset} data-armature-id="studio.stop_all.reset">Reset when safe</button>
  </div>`;
}

function Rail({ route, devices, about, update }) {
  const cur = (p) => (route === p ? 'page' : undefined);
  const ducks = devices?.ducks || [];
  return html`<nav class="rail" aria-label="Hardware">
    <a href="#/" aria-current=${cur('/')}>Home</a>
    <div class="h">Hardware</div>
    ${ducks.length ? html`<div class="grp">microDuck</div>` : null}
    ${ducks.map((d) => html`<a href=${`#/duck/${d.id}`} aria-current=${cur(`/duck/${d.id}`)}>
      <span class="dot ${d._ok === true ? 'ok' : d._ok === false ? 'bad' : ''}"></span>
      <span class="two"><span>${d.nickname}</span><small>Network · ${d.host}</small></span></a>`)}
    <a class="add" href="#/add" aria-current=${cur('/add')}>+ Add hardware</a>
    <span class="grow" style="min-height:24px"></span>
    <a href="#/logs" aria-current=${cur('/logs')}>Logs & debug</a>
    <a href="#/settings" aria-current=${cur('/settings')}>Settings</a>
    <a class="ver" href="#/settings" title="About this version" aria-label=${`Version ${about?.version || ''}${update?.available ? `, ${update.latest.version} is available` : ''}`}>
      <span>v${about?.version || '…'}${about && about.channel !== 'release' ? html` <small>${about.channel === 'development' ? 'dev' : 'pre'}</small>` : null}</span>
      ${update?.available ? html`<span class="upd">${update.latest.version} available</span>` : null}</a>
  </nav>`;
}

// ---------- Pages ----------
function Home({ devices, openIds, about, update }) {
  const ducks = devices?.ducks || [];
  return html`<main>
    <${UpdateBanner} update=${update} about=${about} />
    <div class="row" style="align-items:flex-end">
      <div class="grow"><h1>Your hardware</h1>
        <p class="lede">Every robot and arm this computer can reach, and where each one is in its setup.</p></div>
      <a class="btn" href="#/add">+ Add hardware</a>
    </div>
    ${ducks.length === 0 ? html`<section class="panel"><h2>Nothing added yet</h2>
      <p class="muted" style="margin:0">Start with Add hardware. Studio finds it, checks it, and walks you through setup. Nothing moves until you press a button that says so.</p>
      <div><a class="btn primary" href="#/add">Add hardware</a></div></section>` : null}
    <div class="grid">
      ${ducks.map((d) => html`<${DuckCard} duck=${d} open=${openIds.includes(d.id)} />`)}
      <section class="panel"><h2>Arms</h2>
        <p class="muted" style="margin:0">SO-101 pairs, Piper + 7-DOF and Hiwonder SO-101 arrive in the next build, with a nickname for every arm.</p></section>
    </div>
  </main>`;
}

function useDuckStatus(duck) {
  const [st, setSt] = useState(null);
  useEffect(() => {
    if (!duck) return undefined;
    let stop = false;
    const tick = async () => {
      const r = await api(`/api/ducks/${duck.id}/status`);
      if (!stop) { setSt(r.probe || { ok: false, why: r.error }); duck._ok = !!r.probe?.ok; }
    };
    tick();
    const t = setInterval(tick, 10000);
    return () => { stop = true; clearInterval(t); };
  }, [duck?.id]);
  return st;
}

async function openDuck(duck) {
  const url = `http://${duck.host}:8000/`;
  if (tauri) {
    try { await tauri.invoke('open_duck', { id: duck.id, host: duck.host, name: duck.nickname }); return; } catch (e) { /* fall back */ }
  }
  window.open(url, '_blank', 'noopener');
}

function StopDuck({ duck, open }) {
  const [msg, setMsg] = useState(null);
  if (!inApp || !open) return null;
  const press = async () => { const r = await stopDuck(duck); setMsg(r.ok ? 'E-STOP sent' : r.result); };
  return html`<span class="row" style="gap:8px">${msg ? html`<span class="mono muted" role="status">${msg}</span>` : null}
    <button type="button" class="btn estop" onClick=${press} aria-label=${`E-STOP ${duck.nickname}`}
      data-armature-id=${`duck.${duck.id}.estop`}><i></i>E-STOP</button></span>`;
}

function DuckCard({ duck, open }) {
  const st = useDuckStatus(duck);
  return html`<article class="panel">
    <div class="row"><div class="grow"><h2>${duck.nickname}</h2><div class="muted">microDuck · Studio runs on the duck</div></div>
      <span class="chip ${st ? (st.ok ? 'ok' : 'bad') : ''}">${st ? (st.ok ? 'Answering' : 'Not answering') : 'Checking…'}</span></div>
    <div class="row"><span class="chip">${duck.host}</span>${st?.version ? html`<span class="chip" title="The duck's Studio version">Studio ${st.version}</span>` : null}${open ? html`<span class="chip ok">Studio open</span>` : null}</div>
    <div class="row"><span class="grow muted">${st && !st.ok ? st.why : 'Setup, calibration, chat and logs are in the duck\'s own Studio.'}</span>
      <${StopDuck} duck=${duck} open=${open} /><a class="btn primary" href=${`#/duck/${duck.id}`}>Open</a></div>
  </article>`;
}

function DuckPage({ id, devices, openIds, refreshOpen }) {
  const duck = (devices?.ducks || []).find((d) => d.id === id);
  const st = useDuckStatus(duck);
  const [name, setName] = useState('');
  const [msg, setMsg] = useState(null);
  const confirmRemove = useRef(false);
  useEffect(() => { setName(duck?.nickname || ''); confirmRemove.current = false; setMsg(null); }, [duck?.id, duck?.nickname]);
  if (!devices) return html`<main><p class="muted">Loading…</p></main>`;
  if (!duck) return html`<main><h1>Not found</h1><a href="#/">Back to Home</a></main>`;
  const rename = async (e) => {
    e.preventDefault();
    const r = await api(`/api/ducks/${duck.id}`, { nickname: name }, 'PATCH');
    setMsg(r.ok ? { ok: true, t: 'Saved' } : { ok: false, t: r.error });
  };
  const remove = async () => {
    if (!confirmRemove.current) { confirmRemove.current = true; setMsg({ ok: false, t: 'Press Remove again to forget this duck on this computer. The duck itself is not changed.' }); return; }
    await api(`/api/ducks/${duck.id}`, undefined, 'DELETE');
    location.hash = '#/';
  };
  return html`<main>
    <div class="row"><div class="grow"><h1>${duck.nickname}</h1>
      <p class="lede">microDuck at ${duck.host}${st?.version ? `, running Studio ${st.version}` : ''}. Its Studio runs on the duck: servos, IMU setup, gamepad, actions, models, logs and the chat. It works the same in a browser.</p></div>
      <span class="chip ${st ? (st.ok ? 'ok' : 'bad') : ''}">${st ? (st.ok ? 'Answering' : 'Not answering') : 'Checking…'}</span></div>
    ${st && !st.ok ? html`<div class="msg bad">${st.why}. Check the duck is on and on the same network, then try again.</div>` : null}
    <section class="panel"><h2>Open the duck's Studio</h2>
      <p class="muted" style="margin:0">${inApp ? 'Opens in its own window, with the duck\'s own E-STOP in its top bar. While it is open, the E-STOP here works too.' : 'Opens in a new browser tab. Its E-STOP is in its top bar.'}</p>
      <div class="row"><button type="button" class="btn primary" onClick=${async () => { await openDuck(duck); refreshOpen(); }} data-armature-id="duck.open">${openIds.includes(duck.id) ? 'Show' : 'Open'} ${duck.nickname}'s Studio</button>
        <${StopDuck} duck=${duck} open=${openIds.includes(duck.id)} /></div></section>
    <section class="panel"><h2>Nickname</h2>
      <form class="row" onSubmit=${rename}><div class="field"><label for="nick">Shown everywhere in Studio</label>
        <input id="nick" type="text" value=${name} maxlength="40" onInput=${(e) => setName(e.target.value)} /></div>
        <button class="btn" type="submit">Save</button><button class="btn" type="button" onClick=${remove}>Remove</button></form>
      ${msg ? html`<div class="msg ${msg.ok ? 'ok' : 'bad'}" role="status">${msg.t}</div>` : null}</section>
  </main>`;
}

function AddHardware({ catalog }) {
  const [pick, setPick] = useState('microduck');
  const [host, setHost] = useState('duck-c4ef.local');
  const [nick, setNick] = useState('');
  const [state, setState] = useState(null);
  const kinds = catalog || [];
  const check = async (e) => {
    e.preventDefault();
    setState({ busy: true, t: `Checking ${host}…` });
    const r = await api('/api/ducks/probe', { host });
    setState(r.ok ? { ok: true, t: `${host} answers as Armature Studio.` } : { ok: false, t: r.why || r.error });
  };
  const add = async () => {
    const r = await api('/api/ducks', { host, nickname: nick || undefined });
    if (r.ok) location.hash = `#/duck/${r.duck.id}`;
    else setState({ ok: false, t: r.error });
  };
  return html`<main>
    <div><h1>Add hardware</h1><p class="lede">Pick what you have. Studio finds it and checks it before anything else. Nothing moves until you press a button that says so.</p></div>
    <section class="panel"><h2>What is it?</h2>
      <div class="tiles">${kinds.map((k) => html`<button type="button" class="tile" aria-pressed=${pick === k.id ? 'true' : 'false'}
        disabled=${!k.ready} onClick=${() => setPick(k.id)}><span class="two"><b>${k.name}</b><small>${k.detail}</small>
        ${!k.ready ? html`<small>${k.later ? 'Planned' : 'Next build'}</small>` : null}</span></button>`)}</div></section>
    ${pick === 'microduck' ? html`<section class="panel"><h2>Connect to the microDuck</h2>
      <p class="muted" style="margin:0">Put this computer on the same Wi-Fi as the duck, or join the duck's hotspot (then the address is 10.42.0.1).</p>
      <form class="row" onSubmit=${check}>
        <div class="field"><label for="host">Duck address</label><input id="host" type="text" value=${host} onInput=${(e) => setHost(e.target.value.trim())} spellcheck="false" /></div>
        <div class="field"><label for="nick2">Nickname (optional)</label><input id="nick2" type="text" value=${nick} maxlength="40" placeholder="microDuck" onInput=${(e) => setNick(e.target.value)} /></div>
        <button class="btn" type="submit" disabled=${state?.busy}>Check</button>
        <button class="btn primary" type="button" disabled=${!state?.ok} onClick=${add}>Add</button></form>
      ${state ? html`<div class="msg ${state.ok ? 'ok' : state.busy ? '' : 'bad'}" role="status">${state.t}</div>` : null}
      <p class="muted mono" style="margin:0">The check only reads: it never signs in to the duck or changes anything.</p></section>` : null}
  </main>`;
}

function Logs() {
  const [items, setItems] = useState([]);
  const [lvl, setLvl] = useState('all');
  const load = useCallback(async () => { const r = await api('/api/logs'); if (r.ok) setItems(r.items); }, []);
  useEffect(() => { load(); }, [load]);
  useEvents((m) => { if (m.type === 'log') setItems((xs) => [...xs.slice(-999), m.item]); });
  const shown = items.filter((i) => lvl === 'all' || i.level === lvl).slice().reverse();
  return html`<main>
    <div><h1>Logs & debug</h1><p class="lede">One timeline for Studio and every device on this computer. Each microDuck keeps its own robot logs in its Studio (Logs page).</p></div>
    <div class="row" role="group" aria-label="Filter by level">${['all', 'error', 'warn', 'info'].map((l) => html`<button type="button" class="btn" aria-pressed=${lvl === l ? 'true' : 'false'}
      style=${lvl === l ? 'background: var(--panel-2)' : ''} onClick=${() => setLvl(l)}>${l === 'all' ? 'Everything' : l === 'warn' ? 'Warnings' : l === 'error' ? 'Errors' : 'Info'}</button>`)}</div>
    <section class="panel scroll"><table class="log"><thead><tr><th>Time</th><th>Device</th><th>Source</th><th>Level</th><th>Message</th></tr></thead>
      <tbody>${shown.map((i) => html`<tr class=${i.level}><td>${time(i.t)}</td><td>${i.device}</td><td>${i.source}</td><td>${i.level}</td><td>${i.message}</td></tr>`)}</tbody></table>
      ${shown.length ? null : html`<p class="muted">Nothing yet.</p>`}</section>
  </main>`;
}

function About({ about, update, setUpdate, setAbout }) {
  const [shell, setShell] = useState(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (tauri) tauri.invoke('app_info').then(setShell).catch(() => {}); }, []);
  if (!about) return html`<section class="panel"><h2>About</h2><p class="muted">Loading…</p></section>`;
  const check = async () => {
    setBusy(true);
    const r = await api('/api/updates/check', {});
    setBusy(false);
    if (r.ok) setUpdate(r.update);
  };
  const toggle = async (e) => {
    const r = await api('/api/settings', { check_updates: e.target.checked }, 'PATCH');
    if (r.ok) setAbout({ ...about, settings: { check_updates: r.check_updates } });
  };
  const mismatch = shell && shell.version !== about.version;
  const l = update?.latest;
  return html`<section class="panel"><h2>About</h2>
      <div class="row"><span class="chip big">Armature Studio ${about.version}</span>
        <span class="chip ${about.channel === 'release' ? 'ok' : ''}">${CHANNEL[about.channel] || about.channel}</span>
        <span class="chip">${inApp ? 'Desktop app' : 'Browser'}</span></div>
      <dl class="facts">
        ${about.tag ? html`<dt>Release</dt><dd><a href=${`${about.releases_url}/tag/${about.tag}`} onClick=${(e) => { e.preventDefault(); openRelease({ tag: about.tag, url: `${about.releases_url}/tag/${about.tag}` }, about.releases_url); }}>${about.tag}</a></dd>` : null}
        <dt>Build</dt><dd class="mono">${about.commit ? `commit ${about.commit}` : 'commit unknown'}${about.built ? ` · built ${shortDate(about.built)}` : ''}</dd>
        ${shell ? html`<dt>Desktop app</dt><dd class="mono">${shell.version}${shell.commit ? ` · commit ${shell.commit}` : ''}</dd>` : null}
      </dl>
      ${mismatch ? html`<div class="msg bad">The desktop app (${shell.version}) and its service (${about.version}) are different versions. Reinstall Armature Studio from the releases page.</div>` : null}
      <h3>Updates</h3>
      <div class="row">
        <span class="grow ${update?.error ? 'bad' : 'muted'}" role="status">${busy ? 'Checking GitHub…' : update?.error ? update.error
          : update?.available ? `Armature Studio ${l.version} is available${l.prerelease ? ' (pre-release)' : ''}, released ${shortDate(l.published)}.`
          : update ? `You have the latest version. Checked ${new Date(update.checked_at * 1000).toLocaleTimeString()}.` : 'Not checked yet.'}</span>
        <button type="button" class="btn" disabled=${busy} onClick=${check}>Check for updates</button>
        ${update?.available ? html`<button type="button" class="btn primary" onClick=${() => openRelease(l, about.releases_url)}>Download ${l.version}</button>` : null}
        <button type="button" class="btn" onClick=${() => openRelease(null, about.releases_url)}>All releases</button></div>
      <label class="check"><input type="checkbox" checked=${about.settings?.check_updates} onChange=${toggle} />
        Check for a new version when Studio starts. It asks GitHub for the list of releases; nothing else is sent.</label>
      ${update?.available && l.notes ? html`<h3>What's new in ${l.version}</h3><${Notes} text=${l.notes} />` : null}
      ${about.unreleased ? html`<h3>Not released yet (in this development build)</h3><${Notes} text=${about.unreleased} />` : null}
      <h3>${about.whats_new ? `What's in ${about.version}` : 'Release notes'}</h3>
      ${about.whats_new ? html`<${Notes} text=${about.whats_new} />` : html`<p class="muted">No notes for this version.</p>`}
    </section>`;
}

function Settings({ about, update, setUpdate, setAbout }) {
  return html`<main>
    <div><h1>Settings</h1></div>
    <${About} about=${about} update=${update} setUpdate=${setUpdate} setAbout=${setAbout} />
    <section class="panel"><h2>Safety</h2>
      <p style="margin:0">Each device has its own stop on its card and page: E-STOP for a duck (while its Studio is open here), and torque off for an arm, so it falls under its own weight, the Piper too.</p>
      <p style="margin:0">To stop everything at once, press Esc (unless a dialog is open) or ⌘. (Ctrl+. on Windows and Linux). With two or more devices connected, a small Stop all also shows in the top bar. Stop all stays on until you reset it, and nothing can move while it is on. With nothing connected, there is nothing to stop.</p>
      <p style="margin:0" class="muted">Other computers on your network can watch Studio but never control it.</p></section>
  </main>`;
}

// ---------- App ----------
function App() {
  const route = useRoute();
  const [devices, setDevices] = useState(null);
  const [catalog, setCatalog] = useState(null);
  const [about, setAbout] = useState(null);
  const [update, setUpdate] = useState(null);
  const [estop, setEstop] = useState(null);
  const [live, setLive] = useState(true);
  const [openIds, refreshOpen] = useOpenDucks();
  const connected = openIds.length + (estop?.devices || 0);   // open duck windows + arms with a live driver
  const connectedRef = useRef(0);
  connectedRef.current = connected;
  const loadDevices = useCallback(async () => { const r = await api('/api/devices'); if (r.ok) { setDevices(r); setEstop(r.estop); } }, []);
  useEffect(() => {
    loadDevices();
    api('/api/catalog').then((r) => r.ok && setCatalog(r.kinds));
    api('/api/about').then((r) => r.ok && setAbout(r));
    api('/api/updates').then((r) => r.ok && r.update && setUpdate(r.update));
  }, [loadDevices]);
  useEvents((m) => {
    if (m.type === 'hello') { setLive(true); setEstop(m.estop); loadDevices(); }
    if (m.type === 'down') setLive(false);
    if (m.type === 'estop') setEstop(m.estop);
    if (m.type === 'devices') loadDevices();
    if (m.type === 'update') setUpdate(m.update);
  });
  useEffect(() => {
    const key = (e) => {
      if (e.key !== 'Escape' || e.repeat) return;
      if (document.querySelector('dialog[open]') || connectedRef.current === 0) return;
      e.preventDefault();
      stopAll('Esc');
    };
    addEventListener('keydown', key, true);
    return () => removeEventListener('keydown', key, true);
  }, []);
  const duckId = route.startsWith('/duck/') ? route.slice(6) : null;
  const duck = duckId && (devices?.ducks || []).find((d) => d.id === duckId);
  const crumb = route === '/' ? 'Home' : route === '/add' ? 'Add hardware' : route === '/logs' ? 'Logs & debug'
    : route === '/settings' ? 'Settings' : duck ? `microDuck › ${duck.nickname}` : '';
  let page;
  if (route === '/add') page = html`<${AddHardware} catalog=${catalog} />`;
  else if (route === '/logs') page = html`<${Logs} />`;
  else if (route === '/settings') page = html`<${Settings} about=${about} update=${update} setUpdate=${setUpdate} setAbout=${setAbout} />`;
  else if (duckId) page = html`<${DuckPage} id=${duckId} devices=${devices} openIds=${openIds} refreshOpen=${refreshOpen} />`;
  else page = html`<${Home} devices=${devices} openIds=${openIds} about=${about} update=${update} />`;
  return html`<div class="shell"><${TopBar} crumb=${crumb} estop=${estop} live=${live} connected=${connected} /><${Latched} estop=${estop} />
    <div class="body"><${Rail} route=${route} devices=${devices} about=${about} update=${update} />${page}</div></div>`;
}

render(html`<${App} />`, document.getElementById('app'));
