const $ = (id) => document.getElementById(id);
const { ICON, tile, setHTML } = globalThis.KEPT_UI;
const send = (msg) => chrome.runtime.sendMessage(msg);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

let tab = null;
let web = false;
let folder = '';
let folders = [];
let tags = [];
let mode = 'page';
let settings = {};

for (const n of document.querySelectorAll('[data-icon]')) setHTML(n, ICON[n.dataset.icon] || '');
setHTML($('save-ic'), ICON.save);

// ---------- collection picker ----------
function renderSelect() {
  const i = folders.findIndex((f) => f.id === folder);
  setHTML(
    $('collection'),
    (i < 0 ? `<span class="inbox-tile">${ICON.inbox}</span><span class="name">Inbox</span>` : `${tile(folders[i], i)}<span class="name">${esc(folders[i].name)}</span>`) + ICON.chevron,
  );
}

function openSheet(title, body) {
  $('sheet-title').textContent = title;
  $('sheet-body').replaceChildren(...body);
  $('sheet').classList.add('open');
  $('sheet').setAttribute('aria-hidden', 'false');
}
function closeSheet() {
  $('sheet').classList.remove('open');
  $('sheet').setAttribute('aria-hidden', 'true');
}

function pickCollection() {
  const search = document.createElement('input');
  search.className = 'search';
  search.placeholder = 'Find a collection';
  search.spellcheck = false;
  const list = document.createElement('div');
  const row = (id, inner, depth = 0) => {
    const b = document.createElement('button');
    b.className = 'row' + (id === folder ? ' on' : '');
    setHTML(b, `${inner}${id === folder ? `<span class="tick">${ICON.check}</span>` : ''}`);
    if (depth) b.style.paddingLeft = `${8 + Math.min(depth, 4) * 16}px`;
    b.onclick = () => {
      folder = id;
      chrome.storage.local.set({ lastFolder: folder });
      if (settings.defaultFolder) chrome.storage.sync.set({ defaultFolder: folder });
      renderSelect();
      closeSheet();
    };
    return b;
  };
  const render = () => {
    const q = search.value.trim().toLowerCase();
    const rows = [];
    if (!q) rows.push(row('', `<span class="inbox-tile">${ICON.inbox}</span><span class="name">Inbox</span><span class="count">No collection</span>`));
    const hits = folders.map((f, i) => [f, i]).filter(([f]) => !q || (f.path || f.name).toLowerCase().includes(q));
    if (hits.length) {
      const g = document.createElement('div');
      g.className = 'group';
      g.textContent = 'Collections';
      rows.push(g);
    }
    for (const [f, i] of hits) rows.push(row(f.id, `${tile(f, i)}<span class="name">${esc(q ? f.path || f.name : f.name)}</span><span class="count">${f.count ?? ''}</span>`, q ? 0 : f.depth || 0));
    list.replaceChildren(...rows);
  };
  search.oninput = render;
  search.onkeydown = (e) => {
    if (e.key === 'Enter') {
      const first = list.querySelector('button');
      if (first) first.click();
    }
  };
  render();
  openSheet('Collection', [search, list]);
  setTimeout(() => search.focus(), 60);
}

// ---------- tags ----------
function renderTags() {
  const box = $('tokens');
  for (const t of box.querySelectorAll('.tok')) t.remove();
  for (const [i, t] of tags.entries()) {
    const chip = document.createElement('span');
    chip.className = 'tok';
    chip.title = t;
    setHTML(chip, `<span>${esc(t)}</span><button type="button" title="Remove">${ICON.close}</button>`);
    chip.querySelector('button').onclick = (e) => {
      e.preventDefault();
      tags.splice(i, 1);
      renderTags();
    };
    box.insertBefore(chip, $('tag-input'));
  }
  $('tag-input').placeholder = tags.length ? '' : 'Add tags';
}
function addTags(text) {
  for (const t of text.split(',').map((x) => x.trim().replace(/^#/, '')).filter(Boolean)) if (!tags.includes(t)) tags.push(t);
  $('tag-input').value = '';
  renderTags();
}
$('tag-input').addEventListener('keydown', (e) => {
  const v = e.target.value;
  if ((e.key === 'Enter' || e.key === ',' || (e.key === 'Tab' && v.trim())) && v.trim()) {
    e.preventDefault();
    addTags(v);
  } else if (e.key === 'Backspace' && !v && tags.length) {
    tags.pop();
    renderTags();
  }
});
$('tag-input').addEventListener('input', (e) => {
  if (e.inputType === 'insertReplacementText' || e.target.value.includes(',')) addTags(e.target.value);
});
$('tag-input').addEventListener('blur', (e) => e.target.value.trim() && addTags(e.target.value));

// ---------- options ----------
function openOptions() {
  const toggle = (key, title, sub, on, change) => {
    const l = document.createElement('label');
    l.className = 'toggle';
    setHTML(l, `<span class="tx"><span>${title}</span><small>${sub}</small></span><input type="checkbox"${on ? ' checked' : ''}><i></i>`);
    l.querySelector('input').onchange = (e) => change(e.target.checked);
    return l;
  };
  const set = (key) => (v) => {
    settings[key] = v;
    chrome.storage.sync.set({ [key]: v });
  };
  const keys = document.createElement('div');
  keys.className = 'keys';
  setHTML(keys, [
    ['Open Kept', 'Alt ⇧ K'],
    ['Save page', 'Alt ⇧ S'],
    ['Pick an element', 'Alt ⇧ E'],
    ['Capture area', 'Alt ⇧ A'],
    ['Save what’s under the pointer', 'Alt + right-click'],
  ]
    .map(([a, b]) => `<span>${a}</span><kbd>${b}</kbd>`)
    .join(''));
  const group = (t) => {
    const g = document.createElement('div');
    g.className = 'group';
    g.textContent = t;
    return g;
  };
  const link = document.createElement('a');
  link.className = 'link';
  link.href = '#';
  link.textContent = 'Change shortcuts';
  link.onclick = (e) => {
    e.preventDefault();
    chrome.tabs.create({ url: 'chrome://extensions/shortcuts' });
  };
  const current = folders.find((f) => f.id === folder);
  openSheet('Options', [
    group('On web pages'),
    toggle('hoverButton', 'Save button on images', 'Shows when you point at an image or video', settings.hoverButton !== false, set('hoverButton')),
    toggle('altClick', 'Alt + right-click to save', 'Saves the image or video straight away', settings.altClick !== false, set('altClick')),
    toggle('dragDock', 'Collections while dragging', 'Drop an image or link on one to save it there', settings.dragDock !== false, set('dragDock')),
    group('Quick saves'),
    toggle('defaultFolder', `Always save to ${current ? esc(current.name) : 'Inbox'}`, 'For the Save button, Alt + right-click and shortcuts', !!settings.defaultFolder, (v) => set('defaultFolder')(v ? folder : '')),
    group('Shortcuts'),
    keys,
    link,
  ]);
}

// ---------- connection ----------
async function connect() {
  $('status-text').textContent = 'Connecting…';
  $('status').className = 'status';
  const res = await send({ type: 'ping', url: web && tab ? tab.url : '' });
  const ok = res && res.ok && res.result && res.result.ok;
  $('online').hidden = !ok;
  $('offline').hidden = !!ok;
  if (!ok) {
    $('status-text').textContent = 'Not connected';
    $('status').className = 'status bad';
    return;
  }
  const { ping, tags: allTags, existing } = res.result;
  folders = res.result.folders || [];
  settings = res.result.settings || {};
  $('status-text').textContent = `${ping.library} · ${Number(ping.items).toLocaleString()}`;
  $('status').title = `Connected to ${ping.library}`;
  $('status').className = 'status ok';
  const banner = $('saved-banner');
  if (existing && existing.length) {
    const first = existing[0];
    const where = first.folders && first.folders.length ? first.folders[0] : 'Inbox';
    const more = existing.length > 1 ? ` (+${existing.length - 1} more)` : '';
    const tagHint = first.tags && first.tags.length ? ` · ${first.tags.slice(0, 3).map((t) => `#${t}`).join(' ')}` : '';
    setHTML(banner, `${ICON.check}<span>Already in Kept · ${esc(where)}${esc(more)}${esc(tagHint)}</span>`);
    banner.title = banner.textContent;
    banner.hidden = false;
  } else {
    banner.hidden = true;
  }
  const { lastFolder } = await chrome.storage.local.get('lastFolder');
  const want = settings.defaultFolder || lastFolder;
  folder = want && folders.some((f) => f.id === want) ? want : '';
  renderSelect();
  $('tag-list').replaceChildren(...(allTags || []).map((t) => new Option('', t.tag)));
}

// ---------- saving ----------
const LABELS = { page: ['Save page', 'Alt ⇧ S'], full: ['Save full page', 'Alt ⇧ F'], bookmark: ['Save link', ''] };
function setMode(m) {
  mode = m;
  for (const b of $('mode').querySelectorAll('button')) b.classList.toggle('on', b.dataset.mode === m);
  $('save-label').textContent = LABELS[m][0];
  $('save-kbd').textContent = LABELS[m][1];
}
function extra() {
  if ($('tag-input').value.trim()) addTags($('tag-input').value);
  return {
    title: $('title').value.trim() || undefined,
    description: $('desc').value.trim() || undefined,
    tags: [...tags],
    folders: folder ? [folder] : [],
  };
}
function setMsg(text) {
  $('msg').hidden = !text;
  $('msg').textContent = text || '';
}
const spinner =
  '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-opacity=".25" stroke-width="3"/><path d="M12 4a8 8 0 0 1 8 8" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"/></svg>';

let busy = false;
async function run(m) {
  if (busy) return;
  busy = true;
  setMsg('');
  await chrome.storage.local.set({ lastFolder: folder });
  // Picking, area, batch and full page carry on in the page; the popup gets out of the way.
  if (m === 'pick' || m === 'region' || m === 'batch' || m === 'full') {
    send({ type: 'popup-run', mode: m, tabId: tab.id, extra: extra() });
    setTimeout(() => window.close(), 60);
    return;
  }
  const btn = $('save');
  btn.classList.add('busy');
  setHTML($('save-ic'), spinner);
  $('save-label').textContent = 'Saving…';
  const res = await send({ type: 'popup-run', mode: m, tabId: tab.id, extra: extra() });
  btn.classList.remove('busy');
  if (res && res.ok) {
    const f = folders.find((x) => x.id === folder);
    btn.classList.add('done');
    setHTML($('save-ic'), ICON.check);
    $('save-label').textContent = `Saved to ${f ? f.name : 'Kept'}`;
    setTimeout(() => window.close(), 750);
  } else {
    setHTML($('save-ic'), ICON.save);
    setMode(mode);
    setMsg((res && res.error) || 'Something went wrong');
    busy = false;
  }
}

// ---------- start ----------
(async () => {
  // ?tab=<id> points the popup at a given tab (used when it's opened as a page for testing).
  const q = Number(new URLSearchParams(location.search).get('tab'));
  tab = q ? await chrome.tabs.get(q) : (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
  web = /^https?:/.test(tab.url || '');
  $('title').value = tab.title || '';
  try {
    const u = new URL(tab.url);
    $('host').textContent = web ? u.hostname.replace(/^www\./, '') : tab.url;
  } catch {
    $('host').textContent = tab.url || '';
  }
  const fav = tab.favIconUrl && /^https?:|^data:/.test(tab.favIconUrl) ? tab.favIconUrl : '';
  const favImg = () => {
    const i = new Image();
    i.src = fav;
    i.alt = '';
    return i;
  };
  if (fav) {
    $('fav-small').replaceChildren(favImg());
    $('fav-big').replaceChildren(favImg());
    for (const i of document.querySelectorAll('#fav-small img, #fav-big img')) i.onerror = () => (setHTML(i.parentNode, ICON.globe));
  } else {
    setHTML($('fav-small'), ICON.globe);
    setHTML($('fav-big'), ICON.globe);
  }
  if (!web) {
    for (const b of document.querySelectorAll('#mode button:not([data-mode="bookmark"]), .secondary button')) b.disabled = true;
    setMode('bookmark');
  }

  for (const b of $('mode').querySelectorAll('button')) b.onclick = () => !b.disabled && setMode(b.dataset.mode);
  for (const b of document.querySelectorAll('[data-act]')) b.onclick = () => run(b.dataset.act);
  $('save').onclick = () => run(mode);
  $('collection').onclick = pickCollection;
  $('open-settings').onclick = () => ($('sheet').classList.contains('open') ? closeSheet() : openOptions());
  $('sheet-back').onclick = closeSheet;
  $('retry').onclick = connect;
  $('title').addEventListener('keydown', (e) => e.key === 'Enter' && run(mode));
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && $('sheet').classList.contains('open')) {
      e.preventDefault();
      closeSheet();
    } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) run(mode);
  });

  await connect();
  if (web && !$('online').hidden) {
    const shot = await send({ type: 'preview', tabId: tab.id });
    if (shot && shot.ok && shot.result) {
      $('shot').onload = () => $('shot').classList.add('ready');
      $('shot').src = shot.result;
    }
  }
})();
