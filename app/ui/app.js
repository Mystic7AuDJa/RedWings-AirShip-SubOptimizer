'use strict';
// Red Wings: Enterprise v2 front end. All game math runs in Rust; this file renders and
// keeps the fleet (builds, unlocked sectors, inventory) in the app data folder.

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke('call', { cmd, args: args || {} });

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const gil = (n) => (n == null || isNaN(n) ? '–' : Math.round(n).toLocaleString());
const num = (n, d = 0) => (n == null || isNaN(n) ? '–' : Number(n).toLocaleString(undefined, { maximumFractionDigits: d, minimumFractionDigits: d }));
function dur(s) {
  if (!s) return '–';
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  return d ? `${d}d ${h}h ${String(m).padStart(2, '0')}m` : `${h}h ${String(m).padStart(2, '0')}m`;
}
function ago(ts) {
  if (!ts) return 'never';
  const s = Date.now() / 1000 - ts;
  if (s < 90) return 'just now';
  if (s < 5400) return `${Math.round(s / 60)} min ago`;
  if (s < 172800) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} days ago`;
}
function toast(msg, isErr) {
  const t = $('#toast');
  t.textContent = msg;
  t.className = 'toast show' + (isErr ? ' err' : '');
  clearTimeout(toast._t);
  toast._t = setTimeout(() => (t.className = 'toast'), isErr ? 7000 : 3500);
}
async function busy(btn, fn) {
  if (btn) btn.disabled = true;
  try {
    return await fn();
  } catch (e) {
    toast(String(e), true);
  } finally {
    if (btn) btn.disabled = false;
  }
}

const SLOTS = ['Hull', 'Stern', 'Bow', 'Bridge'];
const SUB_COLORS = ['#ff6b6b', '#ffb454', '#5ee08a', '#5aa9ff', '#b18cff', '#ff5fa2', '#2ee6c5', '#e5b94e'];
const THEMES = [
  ['enterprise', 'Enterprise', 'linear-gradient(135deg,#1c2447,#e5b94e)'],
  ['sky', 'Sky Voyage', 'linear-gradient(135deg,#eaf4ff,#ff7a59)'],
  ['abyssal', 'Abyssal', 'linear-gradient(135deg,#04141c,#2ee6c5)'],
  ['moogle', 'Moogle Pop', 'linear-gradient(135deg,#fff3f9,#ff5fa2)'],
  ['saucer', 'Gold Saucer', 'linear-gradient(135deg,#24123f,#ffcc33)'],
];
const store = {
  get(k, d) { try { return localStorage.getItem(k) ?? d; } catch (e) { return d; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch (e) { /* ignore */ } },
};
function applyTheme(name, save) {
  if (!THEMES.some((t) => t[0] === name)) name = 'enterprise';
  document.documentElement.dataset.theme = name;
  store.set('rw-theme', name);
  $$('#themePicker button').forEach((b) => b.classList.toggle('on', b.dataset.theme === name));
  if (save && OV && OV.settings.theme !== name) {
    OV.settings.theme = name;
    invoke('set_settings', { settings: OV.settings }).catch(() => {});
  }
}
applyTheme(store.get('rw-theme', 'enterprise'), false);
if (store.get('rw-density', 'comfy') === 'compact') document.body.classList.add('compact');

// Little celebration for good results.
function confetti() {
  if (window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const c = $('#confetti');
  if (!c) return;
  const ctx = c.getContext('2d');
  c.width = innerWidth;
  c.height = innerHeight;
  const cs = getComputedStyle(document.documentElement);
  const cols = ['--accent', '--accent2', '--good', '--surv', '--fav'].map((v) => cs.getPropertyValue(v).trim() || '#fc0');
  const bits = Array.from({ length: 110 }, () => ({ x: innerWidth * (0.3 + Math.random() * 0.4), y: innerHeight * 0.35, vx: (Math.random() - 0.5) * 12, vy: -Math.random() * 12 - 4, r: Math.random() * 6 + 3, c: cols[(Math.random() * cols.length) | 0], a: Math.random() * 6 }));
  let t = 0;
  (function frame() {
    ctx.clearRect(0, 0, c.width, c.height);
    for (const b of bits) {
      b.x += b.vx; b.y += b.vy; b.vy += 0.35; b.a += 0.2;
      ctx.save(); ctx.translate(b.x, b.y); ctx.rotate(b.a); ctx.fillStyle = b.c; ctx.fillRect(-b.r / 2, -b.r / 2, b.r, b.r * 0.6); ctx.restore();
    }
    if (++t < 90) requestAnimationFrame(frame);
    else ctx.clearRect(0, 0, c.width, c.height);
  })();
}
function copyText(text, what) {
  (navigator.clipboard ? navigator.clipboard.writeText(text) : Promise.reject())
    .then(() => toast(`Copied ${what} 📋`))
    .catch(() => prompt('Copy:', text));
}
const AIR_SLOTS = ['Hull', 'Rigging', 'Forecastle', 'Aftcastle'];
const STATS = [['surveillance', 'Surv', 'surv'], ['retrieval', 'Ret', 'ret'], ['speed', 'Speed', 'spd'], ['range', 'Range', 'rng'], ['favor', 'Favor', 'fav']];
const LETTERS = ['S', 'U', 'W', 'C', 'Y', 'S+', 'U+', 'W+', 'C+', 'Y+'];

let GD = null;
let OV = null;
let FLEET = null;
let PRICES = [];
let CUSTOM = null; // build loaded from optimizer results

// ---------------------------------------------------------------- data helpers
const sector = (id) => GD.sub_sectors.find((s) => s.id === id);
const part = (row) => GD.sub_parts.find((p) => p.row === row);
const rankRow = (r) => GD.sub_ranks.find((x) => x.rank === r);
const lastRank = () => Math.max(...GD.sub_ranks.filter((r) => r.capacity > 0).map((r) => r.rank));
const mapName = (id) => (GD.sub_maps.find((m) => m.id === id) || {}).name || `Map ${id}`;
const mapSectors = (m) => GD.sub_sectors.filter((s) => s.map === m && !s.starting_point);
const itemName = (id) => (GD.items[id] || {}).name || `Item ${id}`;

function buildOf(sub) {
  return { rank: +sub.rank, hull: +sub.hull, stern: +sub.stern, bow: +sub.bow, bridge: +sub.bridge };
}
function codeOf(b) {
  return [b.hull, b.stern, b.bow, b.bridge].map((r) => (part(r) ? LETTERS[part(r).class_index] : '?')).join('');
}
function statsOf(b) {
  const rr = rankRow(b.rank) || { bonus: {} };
  const st = {};
  for (const [k] of STATS) st[k] = rr.bonus[k] || 0;
  let comps = 0, repair = 0, hi = 0;
  const probs = [];
  [b.hull, b.stern, b.bow, b.bridge].forEach((r, i) => {
    const p = part(r);
    if (!p) return probs.push(`${SLOTS[i]} missing`);
    for (const [k] of STATS) st[k] += p.stats[k];
    comps += p.components;
    repair += p.repair_materials;
    hi = Math.max(hi, p.rank);
  });
  const cap = rr.capacity || 0;
  if (comps > cap) probs.push(`components ${comps} > capacity ${cap}`);
  if (hi > b.rank) probs.push(`a part needs rank ${hi}`);
  return { st, comps, cap, repair, hi, probs };
}
function statBlock(st) {
  return STATS.map(([k, l, c]) => `<div class="stat ${c}"><div class="l">${l}</div><div class="v">${st[k]}</div></div>`).join('');
}
function unlockedList() {
  return FLEET.unlocked === null ? [] : FLEET.unlocked;
}
function isUnlocked(id) {
  return FLEET.unlocked === null || FLEET.unlocked.includes(id);
}
function ownedItems() {
  const ids = new Set(Object.entries(FLEET.inventory).filter(([, q]) => q > 0).map(([k]) => +k));
  for (const s of FLEET.subs) for (const r of [s.hull, s.stern, s.bow, s.bridge]) if (part(+r)) ids.add(part(+r).item_id);
  return [...ids];
}
function econ(windowH, maxH) {
  return {
    tank_value: OV.settings.tank_value,
    kit_value: OV.kit_value,
    second_reward_factor: OV.settings.second_reward_factor,
    window_hours: +windowH,
    max_hours: +maxH || 0,
    exp_mode: 'Guaranteed',
  };
}

let saveTimer = null;
function saveFleet() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => invoke('save_json', { name: 'fleet', value: FLEET }).catch((e) => toast(String(e), true)), 300);
}

function defaultSub(i) {
  return { name: `Submarine ${i + 1}`, rank: 1, exp: 0, hull: 3, stern: 4, bow: 1, bridge: 2 };
}

// ---------------------------------------------------------------- status/header
function renderStatus() {
  const pr = OV.priced_items ? `${OV.priced_items} items, ${ago(OV.newest_price)}` : 'not loaded';
  $('#status').innerHTML = `Game data <b>${esc(OV.version_name)}</b> · loot ${num(OV.loot_records)} voyages<br>Prices: <b>${esc(OV.price_source)}</b> (${pr})`;
}
async function refreshOverview() {
  OV = await invoke('overview');
  renderStatus();
}

// ---------------------------------------------------------------- part pickers
function partOptions(slot, rank, selected) {
  return GD.sub_parts
    .filter((p) => p.slot === slot)
    .sort((a, b) => a.rank - b.rank || a.row - b.row)
    .map((p) => `<option value="${p.row}" ${p.row === +selected ? 'selected' : ''} ${p.rank > rank ? 'class="locked"' : ''}>${esc(p.name)} (${LETTERS[p.class_index]}, r${p.rank})</option>`)
    .join('');
}
function pickersHtml(b, prefix) {
  return SLOTS.map((s) => `<label>${s}<select data-slot="${s.toLowerCase()}" data-prefix="${prefix}">${partOptions(s, b.rank, b[s.toLowerCase()])}</select></label>`).join('');
}

// ---------------------------------------------------------------- FLEET tab
// Re-render after the current event finishes; replacing nodes inside a blur/change
// handler throws in Chromium.
let fleetQueued = false;
function queueFleet(extra) {
  if (fleetQueued) return;
  fleetQueued = true;
  setTimeout(() => {
    fleetQueued = false;
    renderFleet();
    if (extra) extra();
  }, 0);
}
function renderFleet() {
  const wrap = $('#fleetCards');
  wrap.innerHTML = FLEET.subs
    .map((s, i) => {
      const b = buildOf(s);
      const x = statsOf(b);
      const rr = rankRow(b.rank) || {};
      return `<div class="card ${x.probs.length ? 'invalid' : ''}" data-i="${i}" style="--subcolor:${s.color || SUB_COLORS[i % SUB_COLORS.length]}">
        <header><span class="subdot" data-act="color" title="Change colour" style="background:${s.color || SUB_COLORS[i % SUB_COLORS.length]}"></span><input class="name" value="${esc(s.name)}" data-f="name"><span class="code">${codeOf(b)}</span><button class="btn small danger" data-act="del">✕</button></header>
        <div class="row"><label>Rank<input type="number" min="1" max="${lastRank()}" value="${s.rank}" data-f="rank"></label>
        <label>EXP into rank<input type="number" min="0" value="${s.exp || 0}" data-f="exp"></label>
        <label>Next rank needs<input disabled value="${num(rr.exp_to_next)}"></label></div>
        <div class="pickers">${pickersHtml(b, 'f' + i)}</div>
        <div class="stats">${statBlock(x.st)}</div>
        <div class="meta"><span>Components ${x.comps}/${x.cap}</span><span>Repair kits ${x.repair}</span>${x.probs.map((p) => `<span class="bad">${esc(p)}</span>`).join('')}</div>
        <div class="toolbar"><button class="btn small" data-act="voyage">Plan voyage</button><button class="btn small ghost" data-act="opt">Best gil routes</button><button class="btn small ghost" data-act="level">Level plan</button></div>
      </div>`;
    })
    .join('');
  $$('.card', wrap).forEach((card) => {
    const i = +card.dataset.i;
    const sub = FLEET.subs[i];
    $$('[data-f]', card).forEach((inp) =>
      inp.addEventListener('change', () => {
        sub[inp.dataset.f] = inp.dataset.f === 'name' ? inp.value : Math.max(0, +inp.value || 0);
        if (inp.dataset.f === 'rank') sub.rank = Math.min(lastRank(), Math.max(1, sub.rank));
        saveFleet();
        queueFleet(() => {
          refreshSubSelects();
          if ($('#oSub').value === String(i)) syncOptSub();
          if ($('#lSub').value === String(i)) syncLevelSub();
        });
      })
    );
    $$('select[data-slot]', card).forEach((sel) =>
      sel.addEventListener('change', () => {
        sub[sel.dataset.slot] = +sel.value;
        saveFleet();
        queueFleet(() => {
          renderInventory();
          refreshSubSelects();
        });
      })
    );
    $('[data-act=color]', card).onclick = () => {
      const cur = sub.color || SUB_COLORS[i % SUB_COLORS.length];
      sub.color = SUB_COLORS[(SUB_COLORS.indexOf(cur) + 1) % SUB_COLORS.length];
      saveFleet();
      queueFleet();
    };
    $('[data-act=del]', card).onclick = () => {
      if (!confirm(`Remove ${sub.name}?`)) return;
      FLEET.subs.splice(i, 1);
      saveFleet();
      renderFleet();
      refreshSubSelects();
    };
    $('[data-act=voyage]', card).onclick = () => {
      $('#vSub').value = String(i);
      loadVoyageSub();
      showTab('voyage');
    };
    $('[data-act=opt]', card).onclick = () => {
      $('#oSub').value = String(i);
      syncOptSub();
      showTab('optimizer');
    };
    $('[data-act=level]', card).onclick = () => {
      $('#lSub').value = String(i);
      syncLevelSub();
      showTab('leveling');
    };
  });
  $('#addSub').disabled = FLEET.subs.length >= 4;
}

function refreshSubSelects() {
  const opts = FLEET.subs.map((s, i) => `<option value="${i}">${esc(s.name)} (r${s.rank} ${codeOf(buildOf(s))})</option>`).join('');
  for (const id of ['#vSub', '#oSub', '#lSub', '#slSub']) {
    const el = $(id);
    const prev = el.value;
    el.innerHTML = opts + (id === '#vSub' ? '<option value="custom">Custom build</option>' : '');
    if ([...el.options].some((o) => o.value === prev)) el.value = prev;
  }
}

// Unlocked sectors
function renderUnlocks() {
  const all = GD.sub_sectors.filter((s) => !s.starting_point);
  const n = FLEET.unlocked === null ? all.length : FLEET.unlocked.length;
  $('#unlockBadge').textContent = FLEET.unlocked === null ? 'all treated as unlocked' : `${n} / ${all.length}`;
  $('#unlockMaps').innerHTML = GD.sub_maps
    .map(
      (m) => `<h3>${esc(m.name)}</h3><div class="mapgrid">${mapSectors(m.id)
        .map(
          (s) => `<label class="check"><input type="checkbox" data-sec="${s.id}" ${isUnlocked(s.id) ? 'checked' : ''}> ${esc(s.letter)} · ${esc(s.name)} <span class="hint">r${s.rank_req}</span>${s.unlocks_slot ? '<span class="tag slot">sub slot</span>' : ''}${s.unlocks_map ? '<span class="tag map">next map</span>' : ''}</label>`
        )
        .join('')}</div>`
    )
    .join('');
  $$('#unlockMaps input[data-sec]').forEach((cb) =>
    cb.addEventListener('change', () => {
      if (FLEET.unlocked === null) FLEET.unlocked = all.map((s) => s.id);
      const id = +cb.dataset.sec;
      FLEET.unlocked = FLEET.unlocked.filter((x) => x !== id);
      if (cb.checked) FLEET.unlocked.push(id);
      saveFleet();
      $('#unlockBadge').textContent = `${FLEET.unlocked.length} / ${all.length}`;
    })
  );
}
function unlockToRank(r) {
  const out = new Set();
  const secs = GD.sub_sectors.filter((s) => !s.starting_point).sort((a, b) => a.id - b.id);
  let changed = true;
  while (changed) {
    changed = false;
    for (const s of secs) {
      if (out.has(s.id)) continue;
      const p = s.unlocked_from == null ? null : sector(s.unlocked_from);
      if (s.unlocked_from == null || (p && out.has(p.id) && p.rank_req <= r)) {
        out.add(s.id);
        changed = true;
      }
    }
  }
  return [...out];
}

// Inventory
let invVehicle = 'sub';
function renderInventory() {
  const auto = new Set();
  for (const s of FLEET.subs) for (const r of [s.hull, s.stern, s.bow, s.bridge]) if (part(+r)) auto.add(part(+r).item_id);
  const parts = invVehicle === 'sub' ? GD.sub_parts : GD.air_parts;
  const total = Object.values(FLEET.inventory).reduce((a, b) => a + (+b || 0), 0);
  $('#invBadge').textContent = `${total + [...auto].filter((i) => !(FLEET.inventory[i] > 0)).length} owned`;
  $('#invTable').innerHTML = `<table><tr><th>Part</th><th>Slot</th><th class="num">Rank</th><th class="num">Comp.</th><th class="num">Owned</th><th></th></tr>${parts
    .slice()
    .sort((a, b) => a.rank - b.rank || String(a.slot).localeCompare(String(b.slot)))
    .map((p) => {
      const q = FLEET.inventory[p.item_id] || 0;
      return `<tr><td>${esc(p.name)}</td><td>${esc(p.slot)}</td><td class="num">${p.rank}</td><td class="num">${p.components}</td><td class="num"><input type="number" min="0" max="99" value="${q}" data-item="${p.item_id}" style="width:70px"></td><td class="hint">${auto.has(p.item_id) ? 'in a build' : ''}</td></tr>`;
    })
    .join('')}</table>`;
  $$('#invTable input[data-item]').forEach((inp) =>
    inp.addEventListener('change', () => {
      const v = Math.max(0, +inp.value || 0);
      if (v) FLEET.inventory[inp.dataset.item] = v;
      else delete FLEET.inventory[inp.dataset.item];
      saveFleet();
      renderInventory();
    })
  );
}

async function importTracker() {
  const path = await T.dialog.open({ title: 'SubmarineTracker database (submarine-sqlite.db)', filters: [{ name: 'SQLite', extensions: ['db', 'sqlite'] }] });
  if (!path) return;
  const fcs = await invoke('import_tracker', { path });
  if (!fcs.length) return toast('No free companies found in that file', true);
  let fc = fcs[0];
  if (fcs.length > 1) {
    const pick = prompt(fcs.map((f, i) => `${i + 1}: «${f.tag}» ${f.world} (${f.character}), ${f.subs.length} subs`).join('\n') + '\n\nImport which?', '1');
    fc = fcs[(+pick || 1) - 1] || fcs[0];
  }
  FLEET.subs = fc.subs.slice(0, 4).map((s) => ({ name: s.name, rank: s.rank, exp: s.exp, hull: s.hull, stern: s.stern, bow: s.bow, bridge: s.bridge }));
  if (fc.unlocked.length) FLEET.unlocked = fc.unlocked.filter((id) => sector(id));
  saveFleet();
  renderFleet();
  renderUnlocks();
  renderInventory();
  refreshSubSelects();
  toast(`Imported «${fc.tag}»: ${FLEET.subs.length} subs, ${fc.unlocked.length} unlocked sectors`);
}

// ---------------------------------------------------------------- VOYAGE tab
let vRoute = [];
let vBuild = null;
function loadVoyageSub() {
  const v = $('#vSub').value;
  if (v === 'custom') vBuild = CUSTOM ? { ...CUSTOM } : buildOf(defaultSub(0));
  else if (FLEET.subs[+v]) vBuild = buildOf(FLEET.subs[+v]);
  else vBuild = buildOf(defaultSub(0));
  $('#vRank').value = vBuild.rank;
  renderVoyageBuild();
  renderVoyage();
}
function renderVoyageBuild() {
  $('#vBuildPickers').innerHTML = pickersHtml(vBuild, 'v');
  $$('#vBuildPickers select').forEach((sel) =>
    sel.addEventListener('change', () => {
      vBuild[sel.dataset.slot] = +sel.value;
      $('#vSub').value = 'custom';
      CUSTOM = { ...vBuild };
      renderVoyageStats();
      renderVoyage();
    })
  );
  renderVoyageStats();
}
function renderVoyageStats() {
  const x = statsOf(vBuild);
  $('#vStats').innerHTML = statBlock(x.st);
}
function renderChart() {
  const m = +$('#vMap').value;
  const secs = GD.sub_sectors.filter((s) => s.map === m);
  if (!secs.length) return;
  const xs = secs.map((s) => s.x), ys = secs.map((s) => s.y);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const sc = 860 / Math.max(1, x1 - x0, y1 - y0);
  const P = (s) => [70 + (s.x - x0) * sc, 70 + (s.y - y0) * sc];
  const start = secs.find((s) => s.starting_point);
  const st = statsOf(vBuild).st;
  let path = '';
  if (vRoute.length && start) {
    const pts = [start, ...vRoute.map(sector)].map(P);
    path = `<polyline points="${pts.map((p) => p.join(',')).join(' ')}" fill="none" stroke="#c9a84c" stroke-width="5" stroke-dasharray="14 8"/>`;
  }
  const unl = new Set(unlockedList());
  $('#vChart').innerHTML =
    path +
    secs
      .map((s) => {
        const [x, y] = P(s);
        if (s.starting_point) return `<g><rect x="${x - 14}" y="${y - 14}" width="28" height="28" fill="#3ab5a0"/><text x="${x + 20}" y="${y + 8}">Start</text></g>`;
        const inRoute = vRoute.indexOf(s.id);
        const ok = s.rank_req <= vBuild.rank;
        const locked = FLEET.unlocked !== null && !unl.has(s.id);
        const fill = inRoute >= 0 ? '#f0d060' : locked ? '#3a3f55' : ok ? '#8a7033' : '#7a2e2e';
        return `<g class="pt" data-id="${s.id}"><circle cx="${x}" cy="${y}" r="${inRoute >= 0 ? 20 : 15}" fill="${fill}" stroke="#fff8e8" stroke-width="${inRoute >= 0 ? 3 : 1}"><title>${esc(s.name)} · rank ${s.rank_req} · ${s.exp.toLocaleString()} EXP${locked ? ' · locked' : ''}</title></circle><text x="${x + 22}" y="${y + 8}">${esc(s.letter)}${inRoute >= 0 ? ' ' + (inRoute + 1) : ''}</text></g>`;
      })
      .join('');
  $$('#vChart .pt').forEach((g) => g.addEventListener('click', () => toggleRoute(+g.dataset.id)));
  void st;
}
function toggleRoute(id) {
  const i = vRoute.indexOf(id);
  if (i >= 0) vRoute.splice(i, 1);
  else if (vRoute.length < 5) vRoute.push(id);
  else return toast('A voyage can visit at most 5 sectors');
  renderVoyage();
}
function renderSectorList() {
  const m = +$('#vMap').value;
  $('#vSectorList').innerHTML = `<table><tr><th>#</th><th>Sector</th><th class="num">Rank</th><th class="num">EXP</th><th class="num">Survey</th><th class="num">Tanks</th><th>Breakpoints T2/T3 · Normal/Optimal · Favor</th><th>Unlocked from</th></tr>${mapSectors(m)
    .map((s) => {
      const bp = s.breakpoint;
      const p = s.unlocked_from ? sector(s.unlocked_from) : null;
      return `<tr class="click" data-id="${s.id}"><td>${esc(s.letter)}</td><td>${esc(s.name)} ${s.unlocks_slot ? '<span class="tag slot">sub slot</span>' : ''}${s.unlocks_map ? '<span class="tag map">next map</span>' : ''}${isUnlocked(s.id) ? '' : ' <span class="tag low">locked</span>'}</td><td class="num">${s.rank_req}</td><td class="num">${num(s.exp)}</td><td class="num">${s.survey_min} min</td><td class="num">${s.tanks}</td><td>${bp ? `${bp.t2}/${bp.t3} · ${bp.normal}/${bp.optimal} · ${bp.favor}` : '–'}</td><td>${p ? esc(p.letter + ' ' + p.name) : 'start'}</td></tr>`;
    })
    .join('')}</table>`;
  $$('#vSectorList tr.click').forEach((tr) => tr.addEventListener('click', () => toggleRoute(+tr.dataset.id)));
}
async function renderVoyage() {
  vBuild.rank = Math.min(lastRank(), Math.max(1, +$('#vRank').value || 1));
  renderVoyageStats();
  $('#vRoute').innerHTML = vRoute.length ? vRoute.map((id, i) => `<span class="chip" data-id="${id}">${i + 1}. <b>${esc(sector(id).letter)}</b> ${esc(sector(id).name)} ✕</span>`).join('') : '<span class="hint">No sectors selected</span>';
  $$('#vRoute .chip').forEach((c) => c.addEventListener('click', () => toggleRoute(+c.dataset.id)));
  renderChart();
  const out = $('#vResult');
  if (!vRoute.length) {
    out.innerHTML = '<div class="empty"><b>🧭 Where to, captain?</b>Click sectors on the map or the list below to chart a voyage.</div>';
    return;
  }
  try {
    const sub = $('#vSub').value === 'custom' ? null : FLEET.subs[+$('#vSub').value];
    const r = await invoke('eval_route', { build: vBuild, sectors: vRoute, exp: sub ? +sub.exp || 0 : 0 });
    const ret = new Date(Date.now() + r.duration_s * 1000);
    window.__lastVoyage = `${r.build.code} r${vBuild.rank} · ${mapName(sector(vRoute[0]).map)} ${r.sectors.map((x) => x.letter).join('→')} · ${dur(r.duration_s)} · ${num(r.exp_guaranteed)} EXP · ~${gil(r.ev_primary)} gil`;
    out.innerHTML = `<h3>Voyage · <span class="code">${esc(r.build.code)}</span> rank ${vBuild.rank} <button class="btn small ghost" id="vCopy" title="Copy a one-line summary for your FC chat">📋 Copy</button></h3>
      <div class="meta">${r.build.problems.map((p) => `<span class="bad">${esc(p)}</span>`).join('')}</div>
      <div class="stats">
        <div class="stat"><div class="l">Duration</div><div class="v">${dur(r.duration_s)}</div></div>
        <div class="stat"><div class="l">Distance / Range</div><div class="v" style="color:${r.in_range ? 'var(--green)' : 'var(--red)'}">${r.distance} / ${r.build.stats.range}</div></div>
        <div class="stat"><div class="l">EXP (guar. / avg)</div><div class="v">${num(r.exp_guaranteed)}</div><div class="hint">${num(r.exp_average)}</div></div>
        <div class="stat"><div class="l">Loot value</div><div class="v">${gil(r.ev_primary)}</div><div class="hint">+${gil(r.ev_second)} favor est.</div></div>
        <div class="stat"><div class="l">Net / voyage</div><div class="v">${gil(r.net)}</div><div class="hint">${gil(r.net / r.cycle_h)} gil/h at ${r.cycle_h}h</div></div>
      </div>
      <div class="meta"><span>Returns about ${ret.toLocaleString()}</span><span>Fuel ${r.tanks} tanks (${gil(r.fuel_cost)} gil)</span><span>Damage ${num(r.damage)}/voyage, repair every ${r.voyages_per_repair ?? '∞'} voyages (${gil(r.repair_cost)} gil/voyage)</span><span>After voyage: rank ${r.rank_after[0]} (+${num(r.rank_after[1])} EXP)</span></div>
      <table><tr><th>#</th><th>Sector</th><th class="num">Range used</th><th class="num">Travel</th><th class="num">Survey</th><th class="num">EXP</th><th>Loot tier odds T1/T2/T3</th><th>Retrieval</th><th>Favor</th><th class="num">Value</th><th>Top items</th></tr>
      ${r.sectors
        .map((s, i) => {
          const e = s.ev;
          return `<tr><td>${i + 1}</td><td>${esc(s.letter)} ${esc(s.name)}</td><td class="num">${s.leg_distance}</td><td class="num">${dur(s.travel_s)}</td><td class="num">${dur(s.survey_s)}</td><td class="num">${num(s.exp)}</td>
          <td>${e ? e.tier_p.map((p, t) => `<span class="pill t${t + 1}">${(p * 100).toFixed(1)}%</span>`).join(' ') : '–'}</td><td>${e ? e.ret_tier : '–'}</td><td>${e ? (e.favor_met ? 'yes' : 'no') : '–'}</td>
          <td class="num">${e ? gil(e.primary) : '–'}${e && e.second ? `<div class="hint">+${gil(e.second)}</div>` : ''}</td>
          <td class="hint">${e ? e.items.slice(0, 3).map((it) => `${esc(itemName(it.item))} ×${it.units.toFixed(2)} @ ${gil(it.unit_value)}`).join('<br>') : ''}${e ? `<br>sample ${num(e.records)} voyages` : ''}</td></tr>`;
        })
        .join('')}</table>`;
    const cp = $('#vCopy');
    if (cp) cp.onclick = () => copyText(window.__lastVoyage, 'voyage summary');
  } catch (e) {
    out.innerHTML = `<h3>Voyage</h3><p class="bad">${esc(e)}</p>`;
  }
}
async function fastestOrder(btn) {
  if (vRoute.length < 2) return toast('Pick at least two sectors');
  await busy(btn, async () => {
    const res = await invoke('optimize', {
      req: { rank: vBuild.rank, maps: [sector(vRoute[0]).map], unlocked: [], build: vBuild, allow_modified: true, owned_items: [], must_include: vRoute, max_sectors: vRoute.length, objective: 'GilPerVoyage', econ: econ(OV.settings.window_hours, 0), top: 1, distinct_routes: false },
    });
    if (!res.length) return toast('No order of these sectors fits the build’s range', true);
    vRoute = res[0].sectors;
    renderVoyage();
    toast(`Fastest order within range: ${res[0].letters} (${dur(res[0].duration_s)})`);
  });
}

// ---------------------------------------------------------------- OPTIMIZER tab
function renderMapChecks(el, checked) {
  el.innerHTML = GD.sub_maps.map((m) => `<label class="check"><input type="checkbox" value="${m.id}" ${checked(m.id) ? 'checked' : ''}> ${esc(m.name)}</label>`).join('');
}
function syncOptSub() {
  const s = FLEET.subs[+$('#oSub').value];
  if (s) $('#oRank').value = s.rank;
}
async function runOptimizer(btn) {
  const sub = FLEET.subs[+$('#oSub').value];
  const rank = Math.min(lastRank(), Math.max(1, +$('#oRank').value || 1));
  const mode = $('#oBuildMode').value;
  if (mode === 'fixed' && !sub) return toast('Add a submarine first', true);
  if (mode === 'fixed') {
    const x = statsOf({ ...buildOf(sub), rank });
    if (x.probs.length) return toast(`${sub.name}'s build doesn't work at rank ${rank}: ${x.probs.join('; ')}`, true);
  }
  const maps = $$('#oMaps input:checked').map((c) => +c.value);
  const req = {
    rank,
    maps,
    unlocked: $('#oUnlocked').checked ? unlockedList() : [],
    build: mode === 'fixed' ? { ...buildOf(sub), rank } : null,
    allow_modified: $('#oModified').checked,
    owned_items: mode === 'owned' ? ownedItems() : [],
    must_include: [],
    max_sectors: 5,
    objective: $('#oObjective').value,
    econ: econ($('#oWindow').value, $('#oMaxH').value),
    top: Math.min(100, Math.max(1, +$('#oTop').value || 15)),
    distinct_routes: $('#oDistinct').checked,
  };
  await busy(btn, async () => {
    $('#oInfo').textContent = 'Searching…';
    const t0 = performance.now();
    const res = await invoke('optimize', { req });
    $('#oInfo').textContent = `${res.length} results in ${((performance.now() - t0) / 1000).toFixed(1)} s · prices: ${OV.price_source}`;
    const gilObj = req.objective.startsWith('Gil');
    if (res.length) confetti();
    $('#oResults').innerHTML = res.length
      ? `<table><tr><th class="num">${gilObj ? (req.objective === 'GilPerHour' ? 'Gil/h' : 'Gil/voyage') : req.objective === 'ExpPerHour' ? 'EXP/h' : 'EXP'}</th><th>Map</th><th>Route</th><th>Build</th><th class="num">Duration</th><th class="num">Range</th><th class="num">EXP</th><th class="num">Loot value</th><th class="num">Fuel</th><th class="num">Repair/voy</th><th class="num">Net/voyage</th><th class="num">Sample</th></tr>
      ${res
        .map(
          (r, i) => `<tr class="click ${i === 0 ? 'rank1' : ''}" data-i="${i}"><td class="num">${i < 3 ? `<span class="medal">${['🥇', '🥈', '🥉'][i]}</span>` : ''}<b>${gil(r.score)}</b></td><td>${esc(mapName(r.map))}</td><td class="code">${esc(r.letters)}</td><td class="code">${esc(r.build_code)}</td><td class="num">${dur(r.duration_s)}</td><td class="num">${r.distance}/${r.stats.range}</td><td class="num">${num(r.exp)}</td><td class="num">${gil(r.ev_primary)}<div class="hint">+${gil(r.ev_second)}</div></td><td class="num">${r.fuel_tanks}</td><td class="num">${gil(r.repair_cost_per_voyage)}</td><td class="num">${gil(r.net_gil)}</td><td class="num ${r.min_records < 50000 ? 'bad' : ''}">${num(r.min_records)}</td></tr>`
        )
        .join('')}</table><p class="hint">Click a row to open it in the Voyage Planner. Loot value = primary reward; "+" is the favor second reward estimate (weighted by your setting). Small samples (red) are less reliable.</p>`
      : `<p class="hint">No route fits rank ${rank}${mode === 'fixed' ? ` with ${esc(codeOf(buildOf(sub)))}` : ''}. Check the rank, unlocked sectors and selected maps.</p>`;
    $$('#oResults tr.click').forEach((tr) =>
      tr.addEventListener('click', () => {
        const r = res[+tr.dataset.i];
        CUSTOM = { ...r.build };
        $('#vSub').value = 'custom';
        loadVoyageSub();
        $('#vMap').value = r.map;
        vRoute = r.sectors.slice();
        renderSectorList();
        renderVoyage();
        showTab('voyage');
      })
    );
  });
}

// ---------------------------------------------------------------- LEVELING tab
function syncLevelSub() {
  const s = FLEET.subs[+$('#lSub').value];
  if (s) {
    $('#lFrom').value = s.rank;
    $('#lExp').value = s.exp || 0;
  }
}
async function runLeveling(btn) {
  const req = {
    start_rank: Math.max(1, +$('#lFrom').value || 1),
    start_exp: Math.max(0, +$('#lExp').value || 0),
    target_rank: Math.min(lastRank(), Math.max(2, +$('#lTo').value || 90)),
    unlocked: $('#lFromFleet').checked ? unlockedList() : [],
    allow_modified: $('#lModified').checked,
    owned_items: $('#lOwned').checked ? ownedItems() : [],
    assume_unlocks: true,
    prioritize_unlocks: $('#lUnlockFirst').checked,
    swap_threshold: (+$('#lSwap').value || 0) / 100,
    econ: econ($('#lWindow').value, 0),
    max_voyages: 800,
  };
  await busy(btn, async () => {
    $('#lInfo').textContent = 'Planning…';
    const t0 = performance.now();
    const steps = await invoke('leveling', { req });
    const hours = steps.reduce((a, s) => a + s.result.cycle_h, 0);
    const swaps = steps.filter((s) => s.build_changed);
    if (steps.length && steps[steps.length - 1].rank_after >= req.target_rank) confetti();
    $('#lInfo').textContent = `${steps.length} voyages ≈ ${num(hours / 24, 1)} days per sub · ${swaps.length} build changes · ${((performance.now() - t0) / 1000).toFixed(1)} s`;
    $('#lResults').innerHTML = `<table><tr><th>#</th><th>Rank</th><th>Build</th><th>Map</th><th>Route</th><th class="num">Duration</th><th class="num">EXP</th><th>Unlocks</th></tr>${steps
      .map(
        (s) => `<tr class="${s.build_changed ? 'swap' : ''}"><td>${s.voyage}</td><td>${s.rank_before} → ${s.rank_after}</td><td class="code">${s.build_changed ? '★ ' : ''}${esc(s.result.build_code)}</td><td>${esc(mapName(s.result.map))}</td><td class="code">${esc(s.result.letters)}</td><td class="num">${dur(s.result.duration_s)}</td><td class="num">${num(s.result.exp)}</td><td class="hint">${s.newly_unlocked.map((id) => esc(sector(id).letter + ' ' + sector(id).name) + (sector(id).unlocks_slot ? ' (sub slot)' : '') + (sector(id).unlocks_map ? ' (next map)' : '')).join(', ')}</td></tr>`
      )
      .join('')}</table>${steps.length >= 800 ? '<p class="hint">Stopped at 800 voyages.</p>' : ''}`;
  });
}

// ---------------------------------------------------------------- LOOT & PRICES
async function loadPrices() {
  PRICES = await invoke('price_table');
  renderPrices();
}
function renderPrices() {
  const f = $('#pFilter').value.toLowerCase();
  const t = Date.now() / 1000;
  $('#pTable').innerHTML = `<table><tr><th>Item</th><th class="num">Vendor</th><th class="num">Cheapest (${esc(OV.settings.world)})</th><th class="num">Cheapest (DC)</th><th class="num">Recent sale</th><th class="num">Sold/day</th><th>Updated</th><th class="num">Value used</th></tr>${PRICES.filter((r) => !f || r.name.toLowerCase().includes(f))
    .map((r) => {
      const p = r.price;
      const stale = p && p.marketable && t - p.updated_at > 86400;
      return `<tr><td>${esc(r.name)} <span class="hint">${r.item}</span></td><td class="num">${gil(r.vendor)}</td><td class="num">${p && p.marketable ? gil(p.min_listing) : p ? '<span class="hint">not on MB</span>' : '–'}</td><td class="num">${p ? gil(p.dc_min_listing) : '–'}</td><td class="num">${p ? gil(p.recent_sale) : '–'}</td><td class="num">${p ? num(p.velocity, 1) : '–'}</td><td class="${stale ? 'bad' : 'hint'}">${p ? ago(p.updated_at) : ''}</td><td class="num"><b>${gil(r.value)}</b></td></tr>`;
    })
    .join('')}</table>`;
}
async function refreshPrices(btn, force) {
  await busy(btn, async () => {
    $('#pInfo').textContent = 'Loading prices…';
    const s = await invoke('refresh_prices', { force });
    $('#pInfo').textContent = `${s.source}: ${s.marketable}/${s.items} items on the marketboard${s.stale ? `, ${s.stale} older than 24 h (ignored)` : ''}`;
    await refreshOverview();
    await loadPrices();
  });
}
function fillSectorSelect() {
  const m = +$('#slMap').value;
  $('#slSector').innerHTML = mapSectors(m).map((s) => `<option value="${s.id}">${esc(s.letter)} · ${esc(s.name)}</option>`).join('');
}
async function renderSectorLoot() {
  const id = +$('#slSector').value;
  const sl = await invoke('sector_loot', { sector: id });
  const sub = FLEET.subs[+$('#slSub').value];
  let ev = null;
  if (sub) {
    try {
      ev = (await invoke('eval_route', { build: buildOf(sub), sectors: [id], exp: 0 })).sectors[0].ev;
    } catch (e) {
      ev = null;
    }
  }
  if (!sl) return ($('#slResult').innerHTML = '<p class="hint">No loot data for this sector.</p>');
  const val = new Map(PRICES.map((r) => [r.item, r.value]));
  const s = sector(id);
  $('#slResult').innerHTML = `<div class="meta"><span>${num(sl.records)} voyages recorded</span>${s.breakpoint ? `<span>T2 ${s.breakpoint.t2} · T3 ${s.breakpoint.t3} · Normal ${s.breakpoint.normal} · Optimal ${s.breakpoint.optimal} · Favor ${s.breakpoint.favor}</span>` : ''}${ev ? `<span class="good">${esc(sub.name)}: odds ${ev.tier_p.map((p) => (p * 100).toFixed(1) + '%').join(' / ')}, retrieval ${ev.ret_tier}, favor ${ev.favor_met ? 'met' : 'not met'}, value ${gil(ev.primary)} (+${gil(ev.second)})</span>` : ''}</div>
    ${sl.pools
      .map(
        (p, t) => `<h3>Tier ${t + 1} pool <span class="badge">${num(p.records)} records · second reward ${p.records ? ((p.stats.double_dips / p.records) * 100).toFixed(1) : 0}%</span></h3>
      <table><tr><th>Item</th><th class="num">Share</th><th class="num">Poor</th><th class="num">Normal</th><th class="num">Optimal</th><th class="num">Value/unit</th></tr>${p.rewards
        .map((r) => `<tr><td>${esc(itemName(r.item))}</td><td class="num">${((r.amount / Math.max(1, p.records)) * 100).toFixed(1)}%</td>${r.minmax.map((mm) => `<td class="num">${mm[1] ? `${mm[0]}–${mm[1]}` : '–'}</td>`).join('')}<td class="num">${gil(val.get(r.item) ?? (GD.items[r.item] || {}).vendor_price)}</td></tr>`)
        .join('')}</table>`
      )
      .join('')}`;
}

// ---------------------------------------------------------------- AIRSHIPS
let AIR = null;
let aRoute = [];
const AIR_HOME = [483, 927];
const airSec = (id) => GD.air_sectors.find((s) => s.id === id);
const airRoutable = () => GD.air_sectors.filter((s) => !s.passengers);
const airShort = (s) => s.short_name.replace('Sea of Clouds ', 'SoC ');
function airUnlocked(id) {
  return FLEET.air_unlocked == null || FLEET.air_unlocked.includes(id);
}
function airBuild() {
  return { rank: AIR.rank, hull: +AIR.hull, rigging: +AIR.rigging, forecastle: +AIR.forecastle, aftcastle: +AIR.aftcastle };
}
function renderAirships() {
  if (!AIR) {
    AIR = FLEET.airship || { rank: 50 };
    // Default: the community "Monster Hunter" build (Invincible / Viltgance / Odyssey / Bronco),
    // which fits rank-50 capacity (61) and reaches every sector.
    const byItem = (id) => (GD.air_parts.find((p) => p.item_id === id) || {}).row;
    const def = { hull: byItem(10157), rigging: byItem(14004), forecastle: byItem(10172), aftcastle: byItem(10174) };
    for (const s of AIR_SLOTS) {
      if (!AIR[s.toLowerCase()]) AIR[s.toLowerCase()] = def[s.toLowerCase()] || 0;
    }
  }
  $('#aRank').value = AIR.rank;
  $('#aPickers').innerHTML = AIR_SLOTS.map(
    (s) => `<label>${s}<select data-aslot="${s.toLowerCase()}">${GD.air_parts
      .filter((p) => p.slot === s)
      .sort((a, b) => a.rank - b.rank)
      .map((p) => `<option value="${p.row}" ${p.row === +AIR[s.toLowerCase()] ? 'selected' : ''}>${esc(p.name)} (r${p.rank})</option>`)
      .join('')}</select></label>`
  ).join('');
  $$('#aPickers select').forEach((sel) =>
    sel.addEventListener('change', () => {
      AIR[sel.dataset.aslot] = +sel.value;
      FLEET.airship = AIR;
      saveFleet();
      renderAirStats();
      renderAirRoute();
    })
  );
  renderAirStats();
  renderAirSectors();
  renderAirRoute();
}
function airStats() {
  const st = { surveillance: 0, retrieval: 0, speed: 0, range: 0, favor: 0 };
  let comps = 0, hi = 0, rep = 0;
  for (const s of AIR_SLOTS) {
    const p = GD.air_parts.find((x) => x.row === +AIR[s.toLowerCase()]);
    if (!p) continue;
    for (const [k] of STATS) st[k] += p.stats[k];
    comps += p.components;
    rep += p.repair_materials;
    hi = Math.max(hi, p.rank);
  }
  return { st, comps, rep, hi };
}
function renderAirStats() {
  AIR.rank = Math.min(50, Math.max(1, +$('#aRank').value || 1));
  const { st, comps, rep, hi } = airStats();
  const lv = GD.air_levels.find((l) => l.rank === AIR.rank) || {};
  $('#aStats').innerHTML = statBlock(st);
  $('#aMeta').innerHTML = `<span>Components ${comps}/${lv.capacity ?? '?'}</span><span>Repair kits ${rep}</span><span>Next rank ${num(lv.exp_to_next)} EXP</span>${hi > AIR.rank ? `<span class="bad">a part needs rank ${hi}</span>` : ''}${comps > (lv.capacity || 0) ? '<span class="bad">over capacity</span>' : ''}<span>Sectors open to this build: ${airRoutable().filter((s) => s.rank_req <= AIR.rank && st.surveillance >= s.surveillance_req).length}/${airRoutable().length}</span>`;
}
function renderAirSectors() {
  const n = airRoutable().filter((s) => airUnlocked(s.id)).length;
  $('#aUnlockBadge').textContent = FLEET.air_unlocked == null ? 'all treated as unlocked' : `${n}/${airRoutable().length} unlocked`;
  $('#aSectors').innerHTML = `<table><tr><th>Unl.</th><th>Sector</th><th class="num">Rank</th><th class="num">Surv. req</th><th class="num">EXP</th><th class="num">Survey</th><th class="num">Tanks</th><th>Discovered from</th><th>Items seen (Teamcraft)</th></tr>${GD.air_sectors
    .map((s) => s.passengers
      ? `<tr><td></td><td>${esc(s.name)} <span class="tag map">passengers</span></td><td class="num">${s.rank_req}</td><td class="num">${s.surveillance_req || '–'}</td><td class="num">–</td> <td class="num">${s.survey_min} min</td><td class="num">${s.tanks}</td><td></td><td></td></tr>`
      : `<tr class="click" data-id="${s.id}"><td><input type="checkbox" data-aunl="${s.id}" ${airUnlocked(s.id) ? 'checked' : ''}></td><td>${esc(s.name)}</td><td class="num">${s.rank_req}</td><td class="num">${s.surveillance_req || '–'}</td><td class="num">${s.exp ? num(s.exp) : '–'}</td><td class="num">${s.survey_min} min</td><td class="num">${s.tanks}</td><td>${s.unlocked_from == null ? 'start' : esc(airShort(airSec(s.unlocked_from)))}</td><td class="hint">${airItems(s.id)}</td></tr>`)
    .join('')}</table>`;
  $$('#aSectors input[data-aunl]').forEach((cb) => {
    cb.addEventListener('click', (e) => e.stopPropagation());
    cb.addEventListener('change', () => {
      if (FLEET.air_unlocked == null) FLEET.air_unlocked = airRoutable().map((s) => s.id);
      const id = +cb.dataset.aunl;
      FLEET.air_unlocked = FLEET.air_unlocked.filter((x) => x !== id);
      if (cb.checked) FLEET.air_unlocked.push(id);
      saveFleet();
      renderAirSectors();
      renderAirChart();
    });
  });
  $$('#aSectors tr.click').forEach((tr) => tr.addEventListener('click', () => toggleAir(+tr.dataset.id)));
}
function itemValue(id) {
  const r = PRICES.find((p) => p.item === id);
  return r ? r.value : (GD.items[id] || {}).vendor_price || 0;
}
function airItems(id) {
  const list = (GD.air_loot || {})[id] || [];
  return list
    .map((i) => [i, itemValue(i)])
    .sort((a, b) => b[1] - a[1])
    .map(([i, v]) => `${esc(itemName(i))}${v ? ` <span class="pill">${gil(v)}</span>` : ''}`)
    .join(', ');
}
function toggleAir(id) {
  const i = aRoute.indexOf(id);
  if (i >= 0) aRoute.splice(i, 1);
  else if (aRoute.length < 5) aRoute.push(id);
  else return toast('A voyage can visit at most 5 sectors');
  renderAirRoute();
}
function renderAirChart() {
  const secs = airRoutable();
  const xs = secs.map((s) => s.x).concat(AIR_HOME[0]), ys = secs.map((s) => s.y).concat(AIR_HOME[1]);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const sc = 860 / Math.max(1, x1 - x0, y1 - y0);
  const P = (x, y) => [70 + (x - x0) * sc, 70 + (y - y0) * sc];
  const { st } = airStats();
  let path = '';
  if (aRoute.length) {
    const pts = [P(...AIR_HOME), ...aRoute.map((id) => P(airSec(id).x, airSec(id).y))];
    path = `<polyline points="${pts.map((p) => p.join(',')).join(' ')}" fill="none" stroke="#c9a84c" stroke-width="5" stroke-dasharray="14 8"/>`;
  }
  const tree = secs.filter((s) => s.unlocked_from != null && airSec(s.unlocked_from)).map((s) => {
    const a = P(airSec(s.unlocked_from).x, airSec(s.unlocked_from).y), b = P(s.x, s.y);
    return `<line x1="${a[0]}" y1="${a[1]}" x2="${b[0]}" y2="${b[1]}" stroke="#2a3a5e" stroke-width="3"/>`;
  }).join('');
  path = tree + path;
  const [hx, hy] = P(...AIR_HOME);
  $('#aChart').innerHTML = path + `<rect x="${hx - 14}" y="${hy - 14}" width="28" height="28" fill="#3ab5a0"/><text x="${hx + 20}" y="${hy + 8}">Workshop</text>` +
    secs.map((s) => {
      const [x, y] = P(s.x, s.y);
      const k = aRoute.indexOf(s.id);
      const ok = s.rank_req <= AIR.rank && st.surveillance >= s.surveillance_req;
      const fill = k >= 0 ? '#f0d060' : !airUnlocked(s.id) ? '#3a3f55' : ok ? '#8a7033' : '#7a2e2e';
      return `<g class="pt" data-id="${s.id}"><circle cx="${x}" cy="${y}" r="${k >= 0 ? 20 : 15}" fill="${fill}" stroke="#fff8e8" stroke-width="${k >= 0 ? 3 : 1}"><title>${esc(s.name)} · rank ${s.rank_req}${s.surveillance_req ? ' · Surv ' + s.surveillance_req : ''}</title></circle><text x="${x + 22}" y="${y + 8}">${esc(s.short_name.slice(-2))}${k >= 0 ? ' (' + (k + 1) + ')' : ''}</text></g>`;
    }).join('');
  $$('#aChart .pt').forEach((g) => g.addEventListener('click', () => toggleAir(+g.dataset.id)));
}
async function renderAirRoute() {
  renderAirChart();
  $('#aRoute').innerHTML = aRoute.length ? aRoute.map((id, i) => `<span class="chip" data-id="${id}">${i + 1}. <b>${esc(airShort(airSec(id)))}</b> ✕</span>`).join('') : '<span class="hint">No sectors selected</span>';
  $$('#aRoute .chip').forEach((c) => c.addEventListener('click', () => toggleAir(+c.dataset.id)));
  if (!aRoute.length) return ($('#aResult').innerHTML = '');
  try {
    const r = await invoke('air_eval', { build: airBuild(), sectors: aRoute });
    $('#aResult').innerHTML = `<div class="stats">
        <div class="stat"><div class="l">Duration</div><div class="v">${dur(r.duration_s)}</div></div>
        <div class="stat"><div class="l">Distance / Range</div><div class="v" style="color:${r.in_range ? 'var(--green)' : 'var(--red)'}">${r.distance} / ${r.build.stats.range}</div></div>
        <div class="stat"><div class="l">Base EXP</div><div class="v">${num(r.exp)}</div></div>
        <div class="stat"><div class="l">Tanks</div><div class="v">${r.tanks}</div></div>
        <div class="stat"><div class="l">Status</div><div class="v" style="color:${r.reachable ? 'var(--green)' : 'var(--red)'}">${r.reachable ? 'OK' : 'Blocked'}</div></div></div>
      <div class="meta">${r.build.problems.map((p) => `<span class="bad">${esc(p)}</span>`).join('')}<span>Returns about ${new Date(Date.now() + r.duration_s * 1000).toLocaleString()}</span></div>
      <table><tr><th>#</th><th>Sector</th><th class="num">Range used</th><th class="num">Travel</th><th class="num">Survey</th><th class="num">EXP</th><th>Items seen</th><th></th></tr>${r.legs.map((l, i) => `<tr><td>${i + 1}</td><td>${esc(l.name)}</td><td class="num">${l.distance}</td><td class="num">${dur(l.travel_s)}</td><td class="num">${dur(l.survey_s)}</td><td class="num">${num(l.exp)}</td><td class="hint">${airItems(l.id)}</td><td>${l.rank_ok ? '' : '<span class="bad">rank too low</span> '}${l.surveillance_ok ? '' : '<span class="bad">needs Surveillance 90</span>'}</td></tr>`).join('')}</table>`;
  } catch (e) {
    $('#aResult').innerHTML = `<p class="bad">${esc(e)}</p>`;
  }
}
function airUnlockToRank(r) {
  const out = new Set();
  let changed = true;
  while (changed) {
    changed = false;
    for (const s of airRoutable()) {
      if (out.has(s.id)) continue;
      const p = s.unlocked_from == null ? null : airSec(s.unlocked_from);
      if (s.unlocked_from == null || (p && out.has(p.id) && p.rank_req <= r)) {
        out.add(s.id);
        changed = true;
      }
    }
  }
  return [...out];
}
async function runAirLevel(btn) {
  const req = {
    start_rank: Math.max(1, +$('#alFrom').value || 1),
    start_exp: Math.max(0, +$('#alExp').value || 0),
    target_rank: Math.min(50, Math.max(2, +$('#alTo').value || 50)),
    unlocked: $('#alFromMine').checked && FLEET.air_unlocked != null ? FLEET.air_unlocked : $('#alFromMine').checked ? airRoutable().map((s) => s.id) : [],
    window_hours: +$('#alWindow').value || 0,
    prioritize_unlocks: $('#alUnlockFirst').checked,
    swap_threshold: (+$('#alSwap').value || 0) / 100,
    max_voyages: 500,
  };
  await busy(btn, async () => {
    const steps = await invoke('air_level', { req });
    const hours = steps.reduce((a, s) => a + (req.window_hours > 0 ? Math.max(1, Math.ceil(s.result.duration_s / 3600 / req.window_hours)) * req.window_hours : s.result.duration_s / 3600), 0);
    $('#alInfo').textContent = `${steps.length} voyages ≈ ${num(hours / 24, 1)} days · ${steps.filter((s) => s.build_changed).length} build changes`;
    const pn = (row) => ((GD.air_parts.find((p) => p.row === row) || {}).name || '?').split('-type')[0];
    $('#alResults').innerHTML = `<table><tr><th>#</th><th>Rank</th><th>Build (hull/rigging/fore/aft)</th><th>Route</th><th class="num">Duration</th><th class="num">EXP</th><th>Discovers</th></tr>${steps
      .map((s) => `<tr class="${s.build_changed ? 'swap' : ''}"><td>${s.voyage}</td><td>${s.rank_before} → ${s.rank_after}</td><td>${s.build_changed ? '★ ' : ''}${[s.result.build.hull, s.result.build.rigging, s.result.build.forecastle, s.result.build.aftcastle].map(pn).join(' / ')}</td><td class="code">${esc(s.result.names)}</td><td class="num">${dur(s.result.duration_s)}</td><td class="num">${num(s.result.exp)}</td><td class="hint">${s.newly_unlocked.map((id) => esc(airShort(airSec(id)))).join(', ')}</td></tr>`)
      .join('')}</table>`;
  });
}
async function runAirSearch(btn, objective, fixed, must) {
  const req = {
    rank: AIR.rank,
    build: fixed ? airBuild() : null,
    unlocked: $('#aUnlockedOnly').checked && FLEET.air_unlocked != null ? FLEET.air_unlocked : [],
    window_hours: +$('#aWindow').value || 0,
    max_hours: +$('#aMaxH').value || 0,
    top: must ? 2000 : 20,
    objective,
  };
  return busy(btn, async () => {
    const res = await invoke('air_search', { req });
    if (must) {
      const key = [...must].sort((a, b) => a - b).join(',');
      const hit = res.find((r) => [...r.sectors].sort((a, b) => a - b).join(',') === key);
      if (!hit) return toast('No order of these sectors fits the build’s range', true);
      aRoute = hit.sectors.slice();
      renderAirRoute();
      return;
    }
    $('#aInfo').textContent = `${res.length} results`;
    $('#aResults').innerHTML = res.length ? `<table><tr><th class="num">${objective === 'exp_per_hour' ? 'EXP/h' : objective === 'fastest' ? 'Time' : 'EXP'}</th><th>Route</th><th>Build (hull/rigging/fore/aft)</th><th class="num">Duration</th><th class="num">Range</th><th class="num">Base EXP</th><th class="num">Tanks</th></tr>${res
      .map((r, i) => {
        const nm = [r.build.hull, r.build.rigging, r.build.forecastle, r.build.aftcastle].map((row) => (GD.air_parts.find((p) => p.row === row) || {}).name || '?').map((n) => n.split('-type')[0]).join(' / ');
        return `<tr class="click" data-i="${i}"><td class="num"><b>${objective === 'fastest' ? dur(r.duration_s) : num(r.score)}</b></td><td class="code">${esc(r.names)}</td><td>${esc(nm)}</td><td class="num">${dur(r.duration_s)}</td><td class="num">${r.distance}/${r.stats.range}</td><td class="num">${num(r.exp)}</td><td class="num">${r.tanks}</td></tr>`;
      })
      .join('')}</table><p class="hint">Click a row to load its build and route above.</p>` : '<p class="hint">No route fits.</p>';
    $$('#aResults tr.click').forEach((tr) => tr.addEventListener('click', () => {
      const r = res[+tr.dataset.i];
      Object.assign(AIR, { hull: r.build.hull, rigging: r.build.rigging, forecastle: r.build.forecastle, aftcastle: r.build.aftcastle });
      FLEET.airship = AIR;
      saveFleet();
      aRoute = r.sectors.slice();
      renderAirships();
      window.scrollTo(0, 0);
    }));
  });
}

// ---------------------------------------------------------------- SETTINGS
function renderSettings() {
  const s = OV.settings;
  $('#sSource').value = s.price_source;
  $('#sAscianPath').value = s.ascian_path;
  $('#sWorld').value = s.world;
  $('#sWorldId').value = s.world_id;
  $('#sSql').value = (s.ascian_mapping && s.ascian_mapping.custom_sql) || '';
  $('#sStat').value = s.valuation.stat;
  $('#sUseMarket').checked = s.valuation.use_market;
  $('#sTax').value = s.valuation.tax_pct;
  $('#sMinVel').value = s.valuation.min_velocity;
  $('#sHaircut').value = s.valuation.thin_market_haircut;
  $('#sSecond').value = s.second_reward_factor;
  $('#sTank').value = s.tank_value;
  $('#sKit').value = s.kit_value ?? '';
  $('#sWindow').value = s.window_hours;
  $('#dInfo').innerHTML = `<div class="meta"><span>Game data <b>${esc(OV.version_name)}</b> (${esc(OV.version_key)}), fetched ${ago(OV.data_fetched_at)}</span><span>Loot dataset: ${num(OV.loot_records)} voyages, fetched ${ago(OV.loot_fetched_at)} (sha ${esc(OV.loot_sha)})</span><span>Repair kit value in use: ${gil(OV.kit_value)} gil</span><span>Data folder: ${esc(OV.data_dir)}</span></div>`;
  $('#dSources').innerHTML = OV.sources.map((x) => `<li>${esc(x)}</li>`).join('');
}
async function saveSettings() {
  const s = OV.settings;
  s.price_source = $('#sSource').value;
  s.ascian_path = $('#sAscianPath').value.trim();
  s.world = $('#sWorld').value.trim() || 'Cactuar';
  s.world_id = +$('#sWorldId').value || 79;
  const sql = $('#sSql').value.trim();
  s.ascian_mapping = sql ? { ...(s.ascian_mapping || {}), custom_sql: sql } : s.ascian_mapping && s.ascian_mapping.custom_sql ? null : s.ascian_mapping;
  s.valuation.stat = $('#sStat').value;
  s.valuation.use_market = $('#sUseMarket').checked;
  s.valuation.tax_pct = +$('#sTax').value || 0;
  s.valuation.min_velocity = +$('#sMinVel').value || 0;
  s.valuation.thin_market_haircut = Math.min(1, Math.max(0, +$('#sHaircut').value || 0));
  s.second_reward_factor = Math.min(1, Math.max(0, +$('#sSecond').value || 0));
  s.tank_value = +$('#sTank').value || 0;
  s.kit_value = $('#sKit').value === '' ? null : +$('#sKit').value;
  s.window_hours = +$('#sWindow').value || 0;
  await invoke('set_settings', { settings: s });
  await refreshOverview();
  $('#sSaved').textContent = 'Saved';
  setTimeout(() => ($('#sSaved').textContent = ''), 2000);
}
async function inspectAscian() {
  let path = $('#sAscianPath').value.trim();
  if (!path) {
    const c = await invoke('ascian_candidates');
    if (!c.length) return ($('#sInspectOut').textContent = 'No Ascian database found automatically. Use Browse to pick it.');
    path = c[0];
    $('#sAscianPath').value = path;
  }
  const r = await invoke('ascian_inspect', { path });
  const d = r.detected;
  $('#sInspectOut').innerHTML = `Tables: ${r.tables.map(([t, cols]) => `<b>${esc(t)}</b> (${cols.map(esc).join(', ')})`).join('; ')}<br>Listings: ${d.listings ? esc(`${d.listings.table}.${d.listings.price} by ${d.listings.item}${d.listings.world ? ', world ' + d.listings.world : ''}`) : 'not found'} · Sales: ${d.sales ? esc(`${d.sales.table}.${d.sales.price} by ${d.sales.item}, time ${d.sales.time || '?'}`) : 'not found'}${r.notes.length ? '<br>' + r.notes.map(esc).join('; ') : ''}`;
}


// ---------------------------------------------------------------- how-to: quick tour + help panel
const TOUR = [
  { title: 'Welcome to Red Wings: Enterprise', tab: null,
    body: 'Red Wings plans Free Company submarine and airship voyages: builds, routes, leveling and loot value, using SubmarineTracker\'s formulas and live marketboard prices. This short tour covers the basics. You can reopen it any time from <b>❓ HELP</b> at the top right.' },
  { title: '1 · Set up your fleet', tab: 'fleet',
    body: 'Add up to four submarines with <b>Add submarine</b>. Set each one\'s rank and parts; the card shows the build code (like <b>WSUC</b>) and its stats. Open <b>Unlocked sectors</b> to mark what you have, or <b>Import from SubmarineTracker…</b> to bring in an existing fleet.' },
  { title: '2 · Plan a voyage', tab: 'voyage',
    body: 'Pick a map and click sectors to add stops. You get voyage time, distance against range, EXP, loot odds and the best items per stop. <b>Fastest order within range</b> reorders the stops for you.' },
  { title: '3 · Find the best routes', tab: 'optimizer',
    body: 'The optimizer searches every route, and every build if you want, for <b>Gil per hour</b>, <b>Gil per voyage</b> or EXP. Set the <b>Check-in window</b> to how often you log in. Click a result to open it in the planner.' },
  { title: '4 · Level up and cash in', tab: 'leveling',
    body: '<b>Leveling</b> builds a step-by-step plan from your rank to a target, unlocking sectors as it goes. <b>Loot</b> shows each sector\'s drop pools and what they sell for. Pick Ascian Marketboard, Universalis or vendor prices in <b>Settings</b>.' },
  { title: '5 · Airships and making it yours', tab: 'airships',
    body: '<b>Airships</b> has its own builds, routes, leveling plan and discovery tree. The theme dots at the top switch the look, <b>↕</b> toggles compact layout, keys <b>1–7</b> jump between tabs and <b>Ctrl+Enter</b> runs the current tab. Happy voyaging.' },
];
let tourStep = 0;
let tourReturnTab = null;
const TOUR_SEEN = 'rw-howto-seen';

function renderTour() {
  const st = TOUR[tourStep];
  const last = tourStep === TOUR.length - 1;
  $('#tourTitle').textContent = st.title;
  $('#tourBody').innerHTML = st.body;
  $('#tourDots').innerHTML = TOUR.map((_, i) => `<button data-i="${i}" class="${i === tourStep ? 'on' : ''}" title="Step ${i + 1}" aria-label="Step ${i + 1}"></button>`).join('');
  $$('#tourDots button').forEach((b) => (b.onclick = () => { tourStep = +b.dataset.i; renderTour(); }));
  $('#tourPrev').hidden = tourStep === 0;
  $('#tourSkip').hidden = last;
  $('#tourNext').textContent = last ? 'Done' : 'Next';
  $$('#tabBar button').forEach((b) => b.classList.toggle('tour-spot', !!st.tab && b.dataset.tab === st.tab));
  if (st.tab) showTab(st.tab, true);
  $('#tourNext').focus();
}
function openTour() {
  closeHelp();
  tourReturnTab = ($('#tabBar button.active') || {}).dataset?.tab || 'fleet';
  tourStep = 0;
  $('#tourBack').hidden = false;
  renderTour();
}
function closeTour(finished) {
  if ($('#tourBack').hidden) return;
  $('#tourBack').hidden = true;
  $$('#tabBar button').forEach((b) => b.classList.remove('tour-spot'));
  store.set(TOUR_SEEN, '1');
  if (tourReturnTab) showTab(tourReturnTab);
  if (finished) { confetti(); toast('All set. ❓ Help is at the top right whenever you need it.'); }
}
function openHelp() {
  closeTour(false);
  $('#helpBack').hidden = false;
  $('.help-body').scrollTop = 0;
  $('#helpOk').focus();
}
function closeHelp() { $('#helpBack').hidden = true; }

function initHowTo() {
  $('#helpBtn').onclick = openHelp;
  $('#helpX').onclick = closeHelp;
  $('#helpOk').onclick = closeHelp;
  $('#helpTour').onclick = (e) => { e.preventDefault(); openTour(); };
  $('#tourX').onclick = () => closeTour(false);
  $('#tourSkip').onclick = () => closeTour(false);
  $('#tourPrev').onclick = () => { if (tourStep > 0) { tourStep--; renderTour(); } };
  $('#tourNext').onclick = () => {
    if (tourStep < TOUR.length - 1) { tourStep++; renderTour(); } else closeTour(true);
  };
  // Click outside the dialog closes it.
  $('#helpBack').addEventListener('click', (e) => { if (e.target.id === 'helpBack') closeHelp(); });
  $('#tourBack').addEventListener('click', (e) => { if (e.target.id === 'tourBack') closeTour(false); });
}
function howToOpen() { return !$('#tourBack').hidden || !$('#helpBack').hidden; }

// ---------------------------------------------------------------- tabs & boot
function showTab(name, preview) {
  if (!preview) store.set('rw-tab', name);
  $$('#tabBar button').forEach((b) => b.classList.toggle('active', b.dataset.tab === name));
  $$('.tab-content').forEach((c) => c.classList.toggle('active', c.id === 'tab-' + name));
  if (name === 'loot' && !PRICES.length) loadPrices().then(renderSectorLoot);
  if (name === 'airships') (PRICES.length ? Promise.resolve() : loadPrices()).then(renderAirships);
  if (name === 'settings') renderSettings();
}

async function boot() {
  [GD, OV] = await Promise.all([invoke('game_data'), invoke('overview')]);
  renderStatus();
  // Theme picker, density, keyboard shortcuts.
  $('#themePicker').innerHTML = THEMES.map(([id, name, bg]) => `<button data-theme="${id}" title="${name}" style="background:${bg}"></button>`).join('');
  $$('#themePicker button').forEach((b) => b.addEventListener('click', () => {
    applyTheme(b.dataset.theme, true);
    toast(`Theme: ${b.title} 🎨`);
  }));
  applyTheme(OV.settings.theme && OV.settings.theme !== 'enterprise' ? OV.settings.theme : store.get('rw-theme', 'enterprise'), false);
  $('#densityBtn').onclick = () => {
    const c = document.body.classList.toggle('compact');
    store.set('rw-density', c ? 'compact' : 'comfy');
  };
  const TAB_KEYS = ['fleet', 'voyage', 'optimizer', 'leveling', 'loot', 'airships', 'settings'];
  const RUN = { optimizer: '#oRun', leveling: '#lRun', airships: '#aRun', loot: '#pRefresh', voyage: '#vFastest' };
  initHowTo();
  document.addEventListener('keydown', (e) => {
    if (e.key === 'F1') { e.preventDefault(); openHelp(); return; }
    if (howToOpen()) {
      if (e.key === 'Escape') { closeHelp(); closeTour(false); }
      else if (!$('#tourBack').hidden && e.key === 'ArrowRight') $('#tourNext').click();
      else if (!$('#tourBack').hidden && e.key === 'ArrowLeft' && tourStep > 0) $('#tourPrev').click();
      return;
    }
    const typing = /INPUT|SELECT|TEXTAREA/.test(document.activeElement && document.activeElement.tagName);
    if (e.ctrlKey && e.key === 'Enter') {
      const tab = ($('#tabBar button.active') || {}).dataset;
      const b = tab && RUN[tab.tab] && $(RUN[tab.tab]);
      if (b && !b.disabled) { e.preventDefault(); b.click(); }
      return;
    }
    if (!typing && !e.ctrlKey && !e.altKey && !e.metaKey && /^[1-7]$/.test(e.key)) showTab(TAB_KEYS[+e.key - 1]);
  });
  FLEET = (await invoke('load_json', { name: 'fleet' })) || null;
  if (!FLEET || !Array.isArray(FLEET.subs)) FLEET = { subs: [defaultSub(0)], unlocked: null, inventory: {}, airship: null };
  if (FLEET.unlocked === undefined) FLEET.unlocked = null;
  FLEET.inventory = FLEET.inventory || {};

  $$('#tabBar button').forEach((b) => b.addEventListener('click', () => showTab(b.dataset.tab)));
  $('#addSub').onclick = () => {
    if (FLEET.subs.length >= 4) return;
    FLEET.subs.push(defaultSub(FLEET.subs.length));
    saveFleet();
    renderFleet();
    refreshSubSelects();
  };
  $('#importTracker').onclick = () => importTracker().catch((e) => toast(String(e), true));
  $('#unlockToRank').onclick = () => {
    FLEET.unlocked = unlockToRank(+$('#unlockRank').value || 1);
    saveFleet();
    renderUnlocks();
  };
  $('#unlockAll').onclick = () => {
    FLEET.unlocked = null;
    saveFleet();
    renderUnlocks();
  };
  $('#unlockReset').onclick = () => {
    FLEET.unlocked = GD.sub_sectors.filter((s) => !s.starting_point && s.unlocked_from == null).map((s) => s.id);
    saveFleet();
    renderUnlocks();
  };
  $$('#invVehicle button').forEach((b) =>
    b.addEventListener('click', () => {
      invVehicle = b.dataset.v;
      $$('#invVehicle button').forEach((x) => x.classList.toggle('active', x === b));
      renderInventory();
    })
  );

  const mapOpts = GD.sub_maps.map((m) => `<option value="${m.id}">${esc(m.name)}</option>`).join('');
  $('#vMap').innerHTML = mapOpts;
  $('#slMap').innerHTML = mapOpts;
  refreshSubSelects();
  $('#vSub').addEventListener('change', () => {
    vRoute = [];
    loadVoyageSub();
  });
  $('#vRank').addEventListener('change', renderVoyage);
  $('#vMap').addEventListener('change', () => {
    vRoute = [];
    renderSectorList();
    renderVoyage();
  });
  $('#vClear').onclick = () => {
    vRoute = [];
    renderVoyage();
  };
  $('#vFastest').onclick = (e) => fastestOrder(e.target);
  $('#vSend').onclick = () => {
    if ($('#vSub').value !== 'custom') $('#oSub').value = $('#vSub').value;
    $('#oRank').value = vBuild.rank;
    showTab('optimizer');
  };

  renderMapChecks($('#oMaps'), () => true);
  $('#oSub').addEventListener('change', syncOptSub);
  $('#oWindow').value = OV.settings.window_hours;
  $('#oRun').onclick = (e) => runOptimizer(e.target);
  $('#lSub').addEventListener('change', syncLevelSub);
  $('#lWindow').value = OV.settings.window_hours;
  $('#lRun').onclick = (e) => runLeveling(e.target);

  $('#pRefresh').onclick = (e) => refreshPrices(e.target, false);
  $('#pForce').onclick = (e) => refreshPrices(e.target, true);
  $('#pFilter').addEventListener('input', renderPrices);
  $('#slMap').addEventListener('change', () => {
    fillSectorSelect();
    renderSectorLoot();
  });
  $('#slSector').addEventListener('change', renderSectorLoot);
  $('#slSub').addEventListener('change', renderSectorLoot);
  fillSectorSelect();
  $('#aRank').addEventListener('change', () => {
    FLEET.airship = AIR;
    saveFleet();
    renderAirStats();
    renderAirRoute();
  });
  $('#aClear').onclick = () => {
    aRoute = [];
    renderAirRoute();
  };
  $('#aFastest').onclick = (e) => (aRoute.length < 2 ? toast('Pick at least two sectors') : runAirSearch(e.target, 'fastest', true, aRoute.slice()));
  $('#aRun').onclick = (e) => runAirSearch(e.target, $('#aObjective').value, $('#aBuildMode').value === 'fixed', null);
  $('#alRun').onclick = (e) => runAirLevel(e.target);
  $('#aUnlockToRank').onclick = () => {
    FLEET.air_unlocked = airUnlockToRank(+$('#aUnlockRank').value || 1);
    saveFleet();
    renderAirSectors();
    renderAirChart();
  };
  $('#aUnlockReset').onclick = () => {
    FLEET.air_unlocked = airRoutable().filter((s) => s.unlocked_from == null).map((s) => s.id);
    saveFleet();
    renderAirSectors();
    renderAirChart();
  };
  $('#aUnlockAll').onclick = () => {
    FLEET.air_unlocked = null;
    saveFleet();
    renderAirSectors();
    renderAirChart();
  };

  $('#sSave').onclick = () => saveSettings().catch((e) => toast(String(e), true));
  $('#sBrowse').onclick = async () => {
    const p = await T.dialog.open({ title: 'Ascian Marketboard database', filters: [{ name: 'SQLite', extensions: ['db', 'sqlite', 'sqlite3'] }] });
    if (p) $('#sAscianPath').value = p;
  };
  $('#sInspect').onclick = () => inspectAscian().catch((e) => ($('#sInspectOut').textContent = String(e)));
  $('#dCheck').onclick = (e) =>
    busy(e.target, async () => {
      const key = await invoke('check_data_version');
      toast(key === OV.version_key ? 'Game data is current.' : `New game data on XIVAPI (${key}). Use “Refresh data now”.`);
    });
  $('#dRefresh').onclick = (e) =>
    busy(e.target, async () => {
      const w = await invoke('refresh_data');
      GD = await invoke('game_data');
      await refreshOverview();
      renderSettings();
      $('#dWarnings').innerHTML = w.length ? w.slice(0, 30).map(esc).join('<br>') : 'Data refreshed, no warnings.';
      renderFleet();
      renderUnlocks();
    });

  renderFleet();
  renderUnlocks();
  renderInventory();
  loadVoyageSub();
  renderSectorList();
  syncOptSub();
  syncLevelSub();

  const lastTab = store.get('rw-tab', 'fleet');
  if (lastTab !== 'fleet' && $(`#tab-${lastTab}`)) showTab(lastTab);
  // Load prices in the background so loot values use the marketboard.
  if (OV.settings.price_source !== 'none') refreshPrices(null, false).catch(() => {});
  // First open: walk through the basics once.
  if (store.get(TOUR_SEEN, '') !== '1') openTour();
}

boot().catch((e) => {
  document.body.insertAdjacentHTML('afterbegin', `<div class="panel warn">Startup failed: ${esc(e)}</div>`);
});
