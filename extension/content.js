// Kept content script: the hover Save button (with a collection menu), Alt+right-click
// instant save, the drag-to-save dock, area capture, full-page scrolling, the batch image
// picker and toasts. All of Kept's UI lives in one shadow root so pages can't restyle it.
(() => {
  if (window.__keptLoaded) return;
  window.__keptLoaded = true;
  const { ICON, tile } = globalThis.KEPT_UI;

  const send = (msg) => chrome.runtime.sendMessage(msg).catch((e) => ({ ok: false, error: String(e.message || e) }));
  const h = (tag, cls, html) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (html != null) e.innerHTML = html;
    return e;
  };
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

  const opts = { hoverButton: true, altClick: true, dragDock: true, minBatchSize: 160 };
  chrome.storage.sync.get(opts, (v) => Object.assign(opts, v));
  chrome.storage.onChanged.addListener((c) => {
    for (const k of Object.keys(c)) if (k in opts) opts[k] = c[k].newValue;
  });

  // ---------- the shadow root ----------
  let host = null;
  let layer = null;
  function ui() {
    if (!host) {
      fonts();
      host = document.createElement('kept-ui');
      host.style.cssText = 'all:initial;position:fixed;top:0;left:0;width:0;height:0;z-index:2147483647;display:block;';
      const root = host.attachShadow({ mode: 'open' });
      const css = document.createElement('link');
      css.rel = 'stylesheet';
      css.href = chrome.runtime.getURL('ui.css');
      layer = h('div', 'ui');
      root.append(css, layer);
    }
    if (!host.isConnected) document.documentElement.appendChild(host);
    return layer;
  }
  // Inter, the app's typeface, registered with the page so the shadow root can use it.
  function fonts() {
    try {
      for (const [file, weight] of [['Inter-Regular', '400'], ['Inter-Medium', '500'], ['Inter-SemiBold', '600 700']]) {
        document.fonts.add(new FontFace('Kept Inter', `url(${chrome.runtime.getURL(`fonts/${file}.ttf`)})`, { weight }));
      }
    } catch {
      // A page's CSP can refuse extension fonts; the system font takes over.
    }
  }
  // Shadow root and fonts are created lazily on first hover/toast/menu/batch so tabs where
  // Kept isn't used incur zero DOM or font memory overhead.

  // ---------- collections ----------
  let folderCache = null;
  let folderAt = 0;
  async function folders() {
    if (folderCache && Date.now() - folderAt < 20000) return folderCache;
    const res = await send({ type: 'folders' });
    if (res && res.ok) {
      folderCache = res.result || [];
      folderAt = Date.now();
    }
    return folderCache || [];
  }
  const inboxRow = () => h('button', 'row', `<span class="inbox-tile">${ICON.inbox}</span><span class="name">Inbox</span>`);
  function folderRow(f, i) {
    const r = h('button', 'row', `${tile(f, i)}<span class="name">${esc(f.name)}</span><span class="count">${f.count ?? ''}</span>`);
    r.style.paddingLeft = `${7 + Math.min(f.depth || 0, 4) * 16}px`;
    r.title = f.path || f.name;
    return r;
  }

  // ---------- toasts ----------
  let toast = null;
  let toastTimer = 0;
  function showToast({ title, sub = '', thumb = '', state = 'ok' }) {
    const L = ui();
    if (!toast) {
      toast = h('div', 'toast', `<div class="thumb"></div><div class="text"><div class="title"></div><div class="sub"></div></div><div class="check">${ICON.check}</div>`);
      L.appendChild(toast);
    }
    const t = toast.querySelector('.thumb');
    t.className = 'thumb';
    t.style.backgroundImage = '';
    t.innerHTML = '';
    if (thumb && state === 'ok') t.style.backgroundImage = `url("${thumb.replace(/"/g, '%22')}")`;
    else {
      t.classList.add(state);
      if (state === 'ok') t.innerHTML = ICON.check;
      if (state === 'err') t.innerHTML = ICON.alert;
    }
    toast.querySelector('.check').hidden = !(thumb && state === 'ok');
    toast.querySelector('.title').textContent = title;
    toast.querySelector('.sub').textContent = sub;
    requestAnimationFrame(() => toast.classList.add('show'));
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove('show'), state === 'busy' ? 20000 : state === 'err' ? 4200 : 2600);
  }
  // Older messages carry one line such as "Saved page: Name"; split it into title and subtitle.
  function toastFrom(msg) {
    let title = msg.text || '';
    let sub = msg.sub || '';
    if (!sub) {
      const i = title.indexOf(': ');
      if (i > 0) {
        sub = title.slice(i + 2);
        title = title.slice(0, i);
      }
    }
    const state = msg.ok === false ? 'err' : msg.busy || /…$/.test(title) ? 'busy' : 'ok';
    showToast({ title, sub, thumb: msg.thumb || '', state });
  }

  // ---------- media helpers ----------
  // Pick the highest-resolution candidate from a srcset string (e.g. Dribbble/Awwwards/Framer
  // 2x or 1600w assets) instead of saving a small fallback thumbnail.
  function bestFromSrcset(srcset) {
    if (!srcset) return '';
    let bestUrl = '';
    let bestScore = -1;
    // Split candidates while tolerating commas inside URLs (e.g. Cloudinary / Imgix transforms).
    for (const part of srcset.trim().split(/,(?=\s*(?:https?:|\/|\.|data:))/)) {
      const tokens = part.trim().split(/\s+/);
      if (!tokens[0]) continue;
      const desc = tokens[1] || '1x';
      let score = 1;
      if (desc.endsWith('w')) score = parseFloat(desc) || 1;
      else if (desc.endsWith('x')) score = (parseFloat(desc) || 1) * 1000;
      if (score > bestScore) {
        bestScore = score;
        bestUrl = tokens[0];
      }
    }
    if (!bestUrl) return '';
    try {
      return new URL(bestUrl, location.href).href;
    } catch {
      return bestUrl;
    }
  }
  function bestImgSrc(img) {
    // Check <picture><source srcset> first (skipping AVIF/unsupported only if browser didn't pick it?
    // Kept decodes WebP/AVIF/JPEG/PNG natively via WIC, so highest resolution wins).
    const pic = img.parentElement && img.parentElement.tagName === 'PICTURE' ? img.parentElement : null;
    if (pic) {
      for (const s of pic.querySelectorAll('source[srcset]')) {
        const u = bestFromSrcset(s.getAttribute('srcset'));
        if (u) return u;
      }
    }
    return bestFromSrcset(img.getAttribute('srcset')) || img.currentSrc || img.src || '';
  }
  function mediaSrc(m) {
    if (m.tagName === 'IMG') return bestImgSrc(m);
    if (m.tagName === 'VIDEO') return m.currentSrc || m.src || (m.querySelector('source') || {}).src || '';
    return '';
  }
  function rectOf(m) {
    const r = m.getBoundingClientRect();
    return { x: r.left, y: r.top, w: r.width, h: r.height, dpr: window.devicePixelRatio || 1, time: m.currentTime || 0 };
  }
  const titleOf = (m) => ((m && (m.alt || m.title || m.getAttribute('aria-label'))) || document.title || '').slice(0, 160);

  async function quickSave(m, folder) {
    const res = await send({
      type: 'quick-save',
      mediaType: m.tagName === 'VIDEO' ? 'video' : 'image',
      srcUrl: mediaSrc(m),
      pageUrl: location.href,
      title: titleOf(m),
      rect: rectOf(m),
      folder,
    });
    if (!res || !res.ok) showToast({ title: 'Couldn’t save', sub: (res && res.error) || 'Is Kept running?', state: 'err' });
    return res;
  }

  // ---------- last right-clicked element; Alt+right-click saves at once ----------
  let lastTarget = null;
  document.addEventListener(
    'contextmenu',
    (e) => {
      lastTarget = e.target;
      if (!opts.altClick || !e.altKey) return;
      const m = e.target.closest && e.target.closest('img, video');
      if (!m || !mediaSrc(m)) return;
      e.preventDefault();
      e.stopPropagation();
      showToast({ title: 'Saving to Kept…', state: 'busy' });
      quickSave(m);
    },
    true,
  );

  // ---------- hover Save button ----------
  let hover = null;
  let current = null;
  let hideTimer = 0;
  let menu = null;
  let px = -1;
  let py = -1;
  let probing = false;

  function hoverEl() {
    if (!hover) {
      hover = h('div', 'hover', `<button class="main" title="Save to Kept">${ICON.save}<span>Save</span></button><button class="more" title="Save to a collection">${ICON.chevron}</button>`);
      hover.querySelector('.main').addEventListener('click', onSave);
      hover.querySelector('.more').addEventListener('click', onMore);
      for (const b of hover.querySelectorAll('button')) b.addEventListener('mousedown', (e) => e.preventDefault());
      ui().appendChild(hover);
    }
    return hover;
  }
  function setHover(state) {
    const el = hoverEl();
    el.classList.toggle('busy', state === 'busy');
    el.classList.toggle('done', state === 'done');
    const main = el.querySelector('.main');
    if (state === 'busy') main.innerHTML = `${spinner()}<span>Saving</span>`;
    else if (state === 'done') main.innerHTML = `${ICON.check}<span>Saved</span>`;
    else main.innerHTML = `${ICON.save}<span>Save</span>`;
  }
  const spinner = () =>
    '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-opacity=".25" stroke-width="3"/><path d="M12 4a8 8 0 0 1 8 8" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"/></svg>';

  function place() {
    if (!current || !hover) return;
    const r = current.getBoundingClientRect();
    const vw = document.documentElement.clientWidth;
    hover.style.top = `${Math.max(8, Math.min(r.top + 10, r.bottom - 42))}px`;
    hover.style.right = `${Math.max(8, vw - Math.min(r.right, vw) + 10)}px`;
  }
  function showHover(m) {
    if (current !== m) {
      current = m;
      setHover('idle');
    }
    clearTimeout(hideTimer);
    hoverEl();
    place();
    requestAnimationFrame(() => hover && hover.classList.add('show'));
    folders(); // warm the collection list for the menu and the dock
  }
  function hideHover(now) {
    clearTimeout(hideTimer);
    const go = () => {
      if (menu) return;
      if (hover) hover.classList.remove('show');
      current = null;
    };
    if (now) go();
    else hideTimer = setTimeout(go, 220);
  }
  function mediaAt(x, y) {
    const stack = document.elementsFromPoint(x, y);
    if (stack[0] === host) return 'ui';
    for (const n of stack.slice(0, 8)) {
      if (n.tagName !== 'IMG' && n.tagName !== 'VIDEO') continue;
      if (!mediaSrc(n)) continue;
      const r = n.getBoundingClientRect();
      if (r.width >= 140 && r.height >= 100) return n;
    }
    return null;
  }
  function probe() {
    probing = false;
    if (!opts.hoverButton || dragged || region || panel || px < 0) return;
    const m = mediaAt(px, py);
    if (m === 'ui') {
      clearTimeout(hideTimer);
      return;
    }
    if (m) showHover(m);
    else if (current) hideHover();
  }
  const schedule = () => {
    if (!probing) {
      probing = true;
      requestAnimationFrame(probe);
    }
  };
  document.addEventListener(
    'mousemove',
    (e) => {
      px = e.clientX;
      py = e.clientY;
      schedule();
    },
    { passive: true, capture: true },
  );
  document.addEventListener('mouseleave', () => {
    px = -1;
    hideHover();
  });
  window.addEventListener(
    'scroll',
    () => {
      if (menu) closeMenu();
      place();
      schedule();
    },
    { passive: true, capture: true },
  );

  async function onSave(e) {
    e.preventDefault();
    e.stopPropagation();
    if (!current) return;
    const m = current;
    closeMenu();
    setHover('busy');
    const res = await quickSave(m);
    if (res && res.ok) {
      setHover('done');
      setTimeout(() => settle(m), 1100);
    } else setHover('idle');
  }
  // After "Saved": back to "Save" while the pointer is still on the image, otherwise fade out.
  function settle(m) {
    const at = px >= 0 ? mediaAt(px, py) : null;
    if (current === m && (at === m || at === 'ui')) return setHover('idle');
    hideHover(true);
    setTimeout(() => setHover('idle'), 200);
  }

  // ---------- collection menu (from the hover button and the batch picker) ----------
  function closeMenu() {
    if (!menu) return;
    const m = menu;
    menu = null;
    m.classList.remove('show');
    setTimeout(() => m.remove(), 160);
    document.removeEventListener('mousedown', outsideMenu, true);
    window.removeEventListener('keydown', escMenu, true);
  }
  const outsideMenu = (e) => {
    if (!e.composedPath().includes(menu)) closeMenu();
  };
  const escMenu = (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeMenu();
    }
  };
  // Opens the menu next to `anchor`; `pick(id)` gets '' for Inbox or a collection id.
  async function openMenu(anchor, pick, { above = false } = {}) {
    closeMenu();
    const list = await folders();
    const m = h('div', 'panel menu');
    m.appendChild(h('div', 'label', 'Save to'));
    const rows = h('div', 'rows');
    const add = (row, id) => {
      row.addEventListener('click', (e) => {
        e.stopPropagation();
        closeMenu();
        pick(id);
      });
      rows.appendChild(row);
    };
    add(inboxRow(), '');
    if (list.length) rows.appendChild(h('div', 'sep'));
    list.forEach((f, i) => add(folderRow(f, i), f.id));
    m.appendChild(rows);
    const r = anchor.getBoundingClientRect();
    const vw = document.documentElement.clientWidth;
    m.style.right = `${Math.max(8, vw - r.right)}px`;
    if (above) {
      m.style.bottom = `${window.innerHeight - r.top + 6}px`;
      m.style.transformOrigin = 'bottom right';
    } else m.style.top = `${r.bottom + 6}px`;
    ui().appendChild(m);
    menu = m;
    requestAnimationFrame(() => m.classList.add('show'));
    setTimeout(() => {
      document.addEventListener('mousedown', outsideMenu, true);
      window.addEventListener('keydown', escMenu, true);
    });
  }
  function onMore(e) {
    e.preventDefault();
    e.stopPropagation();
    if (menu) return closeMenu();
    const m = current;
    openMenu(hover, async (id) => {
      if (!m) return;
      current = m;
      setHover('busy');
      const res = await quickSave(m, id);
      setHover(res && res.ok ? 'done' : 'idle');
      setTimeout(() => settle(m), 1100);
    });
  }

  // ---------- drag-to-save dock ----------
  let dock = null;
  let dragged = null;

  async function openDock() {
    const list = await folders();
    if (!dragged || dock) return;
    hideHover(true);
    dock = h('div', 'panel dock', `<div class="dock-head"><span class="logo-tile">${ICON.logo}</span><b>Save to Kept</b><span>Drop to save</span></div>`);
    const rows = h('div', 'rows');
    const target = (row, folder) => {
      row.addEventListener('dragenter', (e) => {
        e.preventDefault();
        row.classList.add('over');
      });
      row.addEventListener('dragover', (e) => {
        e.preventDefault();
        e.dataTransfer.dropEffect = 'copy';
        row.classList.add('over');
      });
      row.addEventListener('dragleave', () => row.classList.remove('over'));
      row.addEventListener('drop', async (e) => {
        e.preventDefault();
        e.stopPropagation();
        const item = dragged;
        closeDock();
        if (!item) return;
        showToast({ title: 'Saving to Kept…', state: 'busy' });
        if (item.kind === 'link') {
          const res = await send({ type: 'quick-save', mediaType: 'link', srcUrl: item.url, title: item.title, folder });
          if (!res || !res.ok) showToast({ title: 'Couldn’t save', sub: (res && res.error) || 'Is Kept running?', state: 'err' });
        } else await quickSave(item.media, folder);
      });
      rows.appendChild(row);
    };
    target(inboxRow(), '');
    if (list.length) {
      rows.appendChild(h('div', 'label', 'Collections'));
      list.slice(0, 60).forEach((f, i) => target(folderRow(f, i), f.id));
    }
    dock.appendChild(rows);
    ui().appendChild(dock);
    requestAnimationFrame(() => requestAnimationFrame(() => dock && dock.classList.add('show')));
  }
  function closeDock() {
    dragged = null;
    if (!dock) return;
    const d = dock;
    dock = null;
    d.classList.remove('show');
    setTimeout(() => d.remove(), 200);
  }
  document.addEventListener(
    'dragstart',
    (e) => {
      if (!opts.dragDock) return;
      const t = e.target;
      const m = t.closest && t.closest('img, video');
      if (m && mediaSrc(m)) dragged = { kind: 'media', media: m };
      else {
        const a = t.closest && t.closest('a[href]');
        if (!a || !/^https?:/.test(a.href)) return;
        dragged = { kind: 'link', url: a.href, title: (a.textContent || '').trim().slice(0, 160) };
      }
      openDock();
    },
    true,
  );
  document.addEventListener('dragend', () => setTimeout(closeDock, 60), true);

  // ---------- area capture ----------
  let region = null;
  function regionSelect() {
    if (region) return;
    hideHover(true);
    region = h('div', 'region', `<div class="hint">${ICON.area}<span>Drag to capture an area</span><kbd>Esc</kbd></div><div class="box"></div><div class="size"></div>`);
    const box = region.querySelector('.box');
    const size = region.querySelector('.size');
    const hint = region.querySelector('.hint');
    ui().appendChild(region);
    let start = null;
    const done = () => {
      if (region) region.remove();
      region = null;
      window.removeEventListener('keydown', onKey, true);
    };
    const onKey = (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        done();
      }
    };
    window.addEventListener('keydown', onKey, true);
    const rectFrom = (e) => ({
      x: Math.min(start.x, e.clientX),
      y: Math.min(start.y, e.clientY),
      w: Math.abs(e.clientX - start.x),
      h: Math.abs(e.clientY - start.y),
    });
    region.addEventListener('mousedown', (e) => {
      e.preventDefault();
      start = { x: e.clientX, y: e.clientY };
      hint.style.display = 'none';
      region.classList.add('dragging');
    });
    region.addEventListener('mousemove', (e) => {
      if (!start) return;
      const r = rectFrom(e);
      Object.assign(box.style, { display: 'block', left: `${r.x}px`, top: `${r.y}px`, width: `${r.w}px`, height: `${r.h}px` });
      size.textContent = `${Math.round(r.w)} × ${Math.round(r.h)}`;
      size.style.display = r.w > 2 && r.h > 2 ? 'block' : 'none';
      const below = r.y + r.h + 30 < window.innerHeight;
      size.style.left = `${Math.max(8, r.x + r.w - size.offsetWidth)}px`;
      size.style.top = below ? `${r.y + r.h + 8}px` : `${r.y + r.h - 28}px`;
    });
    region.addEventListener('mouseup', async (e) => {
      if (!start) return;
      const rect = { ...rectFrom(e), dpr: window.devicePixelRatio || 1 };
      done();
      if (rect.w < 8 || rect.h < 8) return;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const res = await send({ type: 'region-selected', rect });
      if (!res || !res.ok) showToast({ title: 'Capture failed', sub: (res && res.error) || '', state: 'err' });
    });
  }

  // ---------- full-page capture ----------
  let full = null;
  function fullBegin() {
    const doc = document.documentElement;
    full = { x: window.scrollX, y: window.scrollY, behavior: doc.style.scrollBehavior, hidden: [] };
    doc.style.scrollBehavior = 'auto';
    if (toast) toast.classList.remove('show');
    return {
      width: doc.clientWidth,
      height: Math.max(doc.scrollHeight, document.body ? document.body.scrollHeight : 0),
      viewH: window.innerHeight,
      dpr: window.devicePixelRatio || 1,
    };
  }
  function hideFixed() {
    // After the first screen, fixed and sticky headers would repeat in every strip.
    for (const n of document.querySelectorAll('body *')) {
      const p = getComputedStyle(n).position;
      if ((p === 'fixed' || p === 'sticky') && n.style.visibility !== 'hidden') {
        full.hidden.push([n, n.style.visibility]);
        n.style.visibility = 'hidden';
      }
    }
  }
  function fullScroll(y, first) {
    if (!first && full && !full.hid) {
      hideFixed();
      full.hid = true;
    }
    window.scrollTo(0, y);
    return { y: window.scrollY };
  }
  function fullEnd() {
    if (!full) return;
    for (const [n, v] of full.hidden) n.style.visibility = v;
    window.scrollTo(full.x, full.y);
    document.documentElement.style.scrollBehavior = full.behavior;
    full = null;
  }

  // ---------- batch picker ----------
  function pageImages(min) {
    const seen = new Set();
    const out = [];
    const add = (src, w, h2, alt) => {
      if (!src || seen.has(src) || src.startsWith('blob:')) return;
      if (w < min && h2 < min) return;
      seen.add(src);
      out.push({ src, w: Math.round(w), h: Math.round(h2), alt: (alt || '').slice(0, 160) });
    };
    for (const img of document.images) add(bestImgSrc(img), img.naturalWidth, img.naturalHeight, img.alt);
    for (const v of document.querySelectorAll('video[poster]')) add(v.poster, v.clientWidth, v.clientHeight, v.title);
    for (const n of document.querySelectorAll('[style*="background"]')) {
      const m = /url\(["']?([^"')]+)["']?\)/.exec(n.style.backgroundImage || '');
      if (m) add(new URL(m[1], location.href).href, n.clientWidth, n.clientHeight, n.getAttribute('aria-label'));
    }
    return out;
  }

  let panel = null;
  async function openBatch() {
    if (panel) return;
    hideHover(true);
    const list = await folders();
    let folder = '';
    panel = h('div', 'scrim');
    const sheet = h('div', 'sheet');
    sheet.innerHTML = `
      <div class="sheet-head">
        <span class="t">Save images</span><span class="c"></span>
        <div class="seg">${[0, 160, 400, 800].map((v) => `<button data-min="${v}">${v ? `${v}px+` : 'All'}</button>`).join('')}</div>
        <button class="ghost more" title="Scroll the page to load more images (boards, feeds, search results)">Load more</button>
        <button class="ghost all">Select all</button>
        <button class="x" title="Close (Esc)">${ICON.close}</button>
      </div>
      <div class="grid"></div>
      <div class="sheet-foot">
        <span class="status"></span>
        <button class="pick"></button>
        <button class="primary go" disabled>Save</button>
      </div>`;
    panel.appendChild(sheet);
    ui().appendChild(panel);
    const $ = (s) => sheet.querySelector(s);
    const grid = $('.grid');
    const go = $('.go');
    const all = $('.all');
    const pickBtn = $('.pick');
    const status = $('.status');

    const showPick = () => {
      const i = list.findIndex((f) => f.id === folder);
      pickBtn.innerHTML = i < 0 ? `<span class="inbox-tile">${ICON.inbox}</span><span class="name">Inbox</span>${ICON.chevron}` : `${tile(list[i], i)}<span class="name">${esc(list[i].name)}</span>${ICON.chevron}`;
    };
    showPick();
    pickBtn.onclick = (e) => {
      e.stopPropagation();
      if (menu) return closeMenu();
      openMenu(pickBtn, (id) => {
        folder = id;
        showPick();
      }, { above: true });
    };

    let images = [];
    let min = 0;
    const picked = new Set();
    // Everything seen so far, kept across scrolling: feeds like Pinterest drop images that
    // scroll out of view.
    const seen = new Map();
    const collect = () => {
      let added = 0;
      for (const im of pageImages(0)) {
        // An image still loading has no size yet; pick it up on a later pass instead of
        // filing it as 0 × 0, which a size filter would then hide for good.
        if (!im.w && !im.h) continue;
        if (!seen.has(im.src)) {
          seen.set(im.src, im);
          added++;
        }
      }
      return added;
    };
    const addCell = (im) => {
      const cell = h('div', 'cell', `<img alt="" loading="lazy"><span class="tick">${ICON.check}</span><span class="dims">${im.w ? `${im.w} × ${im.h}` : ''}</span>`);
      cell.querySelector('img').src = im.src;
      cell.classList.toggle('on', picked.has(im));
      cell.addEventListener('click', () => {
        if (picked.has(im)) picked.delete(im);
        else picked.add(im);
        cell.classList.toggle('on', picked.has(im));
        refresh();
      });
      grid.appendChild(cell);
    };
    const big = (im) => im.w >= min || im.h >= min;
    const refresh = () => {
      $('.c').textContent = `${images.length} found`;
      status.textContent = picked.size ? `${picked.size} selected` : 'Click images to select them';
      go.disabled = !picked.size;
      go.textContent = picked.size ? `Save ${picked.size} image${picked.size === 1 ? '' : 's'}` : 'Save';
      all.textContent = picked.size === images.length && images.length ? 'Select none' : 'Select all';
    };
    const render = (m) => {
      min = m;
      for (const b of sheet.querySelectorAll('.seg button')) b.classList.toggle('on', Number(b.dataset.min) === min);
      collect();
      images = [...seen.values()].filter(big);
      for (const im of [...picked]) if (!big(im)) picked.delete(im);
      grid.replaceChildren();
      for (const im of images) addCell(im);
      if (!images.length) grid.appendChild(h('div', 'empty', 'No images this size on the page.'));
      refresh();
    };
    // Load more: scroll the page underneath, picking up what each screen loads, until nothing
    // new turns up for a few screens, then go back to where the page was.
    const more = $('.more');
    let scrolling = null;
    const stopScroll = () => {
      if (!scrolling) return;
      clearInterval(scrolling.timer);
      window.scrollTo(scrolling.x, scrolling.y);
      scrolling = null;
      more.textContent = 'Load more';
      more.classList.remove('on');
    };
    more.onclick = () => {
      if (scrolling) return stopScroll();
      scrolling = { x: window.scrollX, y: window.scrollY, idle: 0, timer: 0 };
      more.textContent = 'Stop';
      more.classList.add('on');
      scrolling.timer = setInterval(() => {
        if (!panel) return stopScroll();
        const before = document.scrollingElement ? document.scrollingElement.scrollTop : window.scrollY;
        window.scrollBy(0, Math.round(window.innerHeight * 0.85));
        const moved = (document.scrollingElement ? document.scrollingElement.scrollTop : window.scrollY) !== before;
        const added = collect();
        if (added) {
          const fresh = [...seen.values()].filter((im) => big(im) && !images.includes(im));
          if (!images.length) grid.replaceChildren();
          for (const im of fresh) {
            images.push(im);
            addCell(im);
          }
          refresh();
        }
        scrolling.idle = added ? 0 : scrolling.idle + 1;
        if (scrolling.idle >= (moved ? 6 : 3) || images.length >= 2000) stopScroll();
      }, 650);
    };
    const sizes = [0, 160, 400, 800];
    const start = sizes.includes(opts.minBatchSize) ? opts.minBatchSize : 160;
    for (const b of sheet.querySelectorAll('.seg button')) {
      b.onclick = () => {
        const v = Number(b.dataset.min);
        picked.clear();
        chrome.storage.sync.set({ minBatchSize: v });
        render(v);
      };
    }
    all.onclick = () => {
      const on = picked.size !== images.length;
      picked.clear();
      if (on) images.forEach((i) => picked.add(i));
      grid.querySelectorAll('.cell').forEach((c) => c.classList.toggle('on', on));
      refresh();
    };
    $('.x').onclick = closeBatch;
    panel.addEventListener('mousedown', (e) => e.target === panel && closeBatch());
    go.onclick = async () => {
      const items = images.filter((i) => picked.has(i));
      go.disabled = all.disabled = true;
      status.textContent = `Saving ${items.length}…`;
      const res = await send({ type: 'batch-save', items, folder });
      if (res && res.ok) closeBatch();
      else {
        status.textContent = (res && res.error) || 'Could not save';
        go.disabled = all.disabled = false;
      }
    };
    window.addEventListener('keydown', escBatch, true);
    render(start);
  }
  function escBatch(e) {
    if (!panel || menu) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      closeBatch();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      const allBtn = panel.querySelector('.all');
      if (allBtn) allBtn.click();
    }
  }
  function closeBatch() {
    closeMenu();
    const stop = panel && panel.querySelector('.more.on');
    if (stop) stop.click();
    if (panel) panel.remove();
    panel = null;
    window.removeEventListener('keydown', escBatch, true);
  }

  // ---------- messages from the service worker ----------
  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    switch (msg.type) {
      case 'kept-hello':
        sendResponse(true);
        break;
      case 'kept-hide-ui':
        // Keep Kept's own buttons and toasts out of screenshots.
        if (host) host.style.display = msg.on ? 'none' : 'block';
        if (msg.on) requestAnimationFrame(() => requestAnimationFrame(() => sendResponse(true)));
        else sendResponse(true);
        return true;
      case 'kept-toast':
        toastFrom(msg);
        break;
      case 'kept-region':
        regionSelect();
        break;
      case 'kept-batch':
        openBatch();
        break;
      case 'kept-progress':
        if (panel) panel.querySelector('.status').textContent = msg.done < msg.total ? `Saving ${msg.done + 1} of ${msg.total}…` : 'Done';
        else if (msg.done < msg.total) showToast({ title: `Saving ${msg.done + 1} of ${msg.total}…`, state: 'busy' });
        break;
      case 'kept-last-target': {
        const v = lastTarget && lastTarget.closest ? lastTarget.closest('video') || lastTarget : null;
        sendResponse(v ? rectOf(v) : null);
        break;
      }
      case 'kept-full-begin':
        sendResponse(fullBegin());
        break;
      case 'kept-full-scroll':
        sendResponse(fullScroll(msg.y, msg.first));
        break;
      case 'kept-full-end':
        fullEnd();
        sendResponse(true);
        break;
    }
  });
})();
