// Kept content script: the hover Save button (with a collection menu), Alt+right-click
// instant save, the drag-to-save dock, area capture, full-page scrolling, the batch image
// picker and toasts. All of Kept's UI lives in one shadow root so pages can't restyle it.
(() => {
  // After the extension reloads (an update), the copy already in this page is cut off from
  // it. The new copy takes over: the old one removes its UI and stops listening.
  if (window.__keptLoaded && window.__keptAlive && window.__keptAlive()) return;
  try {
    if (window.__keptTeardown) window.__keptTeardown();
  } catch {}
  for (const n of document.querySelectorAll('kept-ui')) n.remove();
  window.__keptLoaded = true;
  const runtime = chrome.runtime;
  const alive = () => {
    try {
      return !!runtime.id;
    } catch {
      return false;
    }
  };
  window.__keptAlive = alive;
  // Page listeners, kept so a teardown can take them all off again.
  const listeners = [];
  const on = (target, type, fn, opts) => {
    const wrapped = (e) => {
      if (!alive()) return teardown();
      return fn(e);
    };
    target.addEventListener(type, wrapped, opts);
    listeners.push([target, type, wrapped, opts]);
  };
  function teardown() {
    for (const [t, type, fn, opts] of listeners.splice(0)) t.removeEventListener(type, fn, opts);
    if (host) host.remove();
    host = null;
  }
  window.__keptTeardown = teardown;
  const { ICON, tile, setHTML } = globalThis.KEPT_UI;
  const R = globalThis.KEPT_RESOLVE;

  const send = (msg) => chrome.runtime.sendMessage(msg).catch((e) => ({ ok: false, error: String(e.message || e) }));
  const h = (tag, cls, html) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (html != null) setHTML(e, html);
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
    setHTML(t, '');
    if (thumb && state === 'ok') t.style.backgroundImage = `url("${thumb.replace(/"/g, '%22')}")`;
    else {
      t.classList.add(state);
      if (state === 'ok') setHTML(t, ICON.check);
      if (state === 'err') setHTML(t, ICON.alert);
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

  // ---------- saving what's under the pointer ----------
  // `d` is a target from resolve.js: a video, image, SVG or canvas, with its best source.
  async function saveTarget(d, folder) {
    if (d.kind === 'video') {
      await R.warm(); // the page's full list of renditions, for the best file
      const fresh = R.describe(d.el);
      if (fresh && (fresh.src || !d.src)) d = fresh;
    }
    const req = R.request(d);
    const res = req.mediaType === 'element' ? await captureElement(d.el, folder) : await send({ type: 'quick-save', ...req, folder });
    if (!res || !res.ok) showToast({ title: 'Couldn’t save', sub: (res && res.error) || 'Is Kept running?', state: 'err' });
    return res;
  }
  // A screenshot of exactly one element, stitched when it's taller than the window.
  let capEl = null;
  function captureElement(el, folder) {
    capEl = el;
    // Named by the element's own label or its one heading; a column of many cards is just the page.
    const heads = el.querySelectorAll('h1, h2, h3, h4');
    const own = el.getAttribute('aria-label') || el.getAttribute('title') || (heads.length === 1 ? heads[0].textContent : '');
    return send({ type: 'element-capture', title: (own || document.title || '').trim().slice(0, 160), folder });
  }

  // ---------- last right-clicked element; Alt+right-click saves at once ----------
  // What the right-click landed on, looked up at the moment of the click: the page can scroll
  // or change before the menu item is chosen. Noted on the press too, on the window ahead of
  // the page, since some sites (X on its videos) take the right-click for a menu of their own.
  let lastHit = null;
  const noteHit = (e) => {
    const inView = e.clientX >= 0 && e.clientY >= 0 && e.clientX <= innerWidth && e.clientY <= innerHeight;
    if (!e.isTrusted || !inView) return;
    lastHit = { at: Date.now(), d: R.at(e.clientX, e.clientY), x: e.clientX, y: e.clientY };
  };
  on(window, 'pointerdown', (e) => {
    if (e.button === 2) noteHit(e);
  }, true);
  on(window, 
    'contextmenu',
    (e) => {
      noteHit(e);
      if (!opts.altClick || !e.altKey) return;
      const d = R.at(e.clientX, e.clientY);
      if (!d) return;
      e.preventDefault();
      e.stopPropagation();
      showToast({ title: 'Saving to Kept…', state: 'busy' });
      saveTarget(d);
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
    // Every video saves as a video now: a file directly, or through yt-dlp from its page.
    const what = current && current.kind === 'video' ? ' video' : '';
    if (state === 'busy') setHTML(main, `${spinner()}<span>Saving</span>`);
    else if (state === 'done') setHTML(main, `${ICON.check}<span>Saved</span>`);
    else setHTML(main, `${ICON.save}<span>Save${what}</span>`);
    main.title = current ? `Save to Kept · ${R.label(current)}` : 'Save to Kept';
  }
  const spinner = () =>
    '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-opacity=".25" stroke-width="3"/><path d="M12 4a8 8 0 0 1 8 8" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"/></svg>';

  function place() {
    if (!current || !hover) return;
    const r = current.el.getBoundingClientRect();
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight || innerHeight;
    const w = hover.offsetWidth || 110;
    const top = Math.min(r.top + 10, r.bottom - 42);
    hover.style.top = `${Math.max(8, Math.min(top, vh - 40))}px`;
    hover.style.right = `${Math.max(8, Math.min(vw - Math.min(r.right, vw) + 10, vw - w - 8))}px`;
  }
  function showHover(m) {
    if (!current || current.el !== m.el || current.src !== m.src) {
      current = m;
      setHover('idle');
    }
    clearTimeout(hideTimer);
    hoverEl();
    place();
    if (m.kind === 'video') {
      R.warm().then(() => {
        if (!current || current.el !== m.el || hover.classList.contains('busy')) return;
        const f = R.describe(m.el);
        if (f && f.src && f.src !== current.src) {
          current = f;
          setHover('idle');
        }
      });
    }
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
    const top = document.elementFromPoint(x, y);
    if (top === host) return 'ui';
    const d = R.at(x, y, { min: 100 });
    if (!d || (d.kind !== 'video' && d.kind !== 'image') || (d.kind === 'image' && !d.src)) return null;
    const r = d.el.getBoundingClientRect();
    return r.width >= 140 && r.height >= 100 ? d : null;
  }
  function probe() {
    probing = false;
    if (!opts.hoverButton || dragged || region || panel || picker || px < 0) return;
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
  on(document, 
    'mousemove',
    (e) => {
      px = e.clientX;
      py = e.clientY;
      schedule();
    },
    { passive: true, capture: true },
  );
  on(document, 'mouseleave', () => {
    px = -1;
    hideHover();
  });
  on(window, 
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
    const res = await saveTarget(m);
    if (res && res.ok) {
      setHover('done');
      setTimeout(() => settle(m), 1100);
    } else setHover('idle');
  }
  // After "Saved": back to "Save" while the pointer is still on the image, otherwise fade out.
  function settle(m) {
    const at = px >= 0 ? mediaAt(px, py) : null;
    if (current === m && (at === 'ui' || (at && at.el === m.el))) return setHover('idle');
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
    const vh = document.documentElement.clientHeight || innerHeight;
    // Right-aligned with the button, but never off the left edge.
    m.style.right = `${Math.max(8, Math.min(vw - r.right, vw - 232 - 8))}px`;
    // Below the button, or above it when that has more room; as tall as the room allows.
    const below = vh - r.bottom - 14;
    const aboveRoom = r.top - 14;
    const want = Math.min(420, 44 + (list.length + 1) * 35);
    const up = above ? aboveRoom >= Math.min(want, 160) || aboveRoom > below : below < want && aboveRoom > below;
    m.style.maxHeight = `${Math.max(120, Math.min(420, up ? aboveRoom : below))}px`;
    if (up) {
      m.style.bottom = `${vh - r.top + 6}px`;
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
      const res = await saveTarget(m, id);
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
        } else await saveTarget(item.media, folder);
      });
      rows.appendChild(row);
    };
    target(inboxRow(), '');
    if (list.length) {
      rows.appendChild(h('div', 'label', 'Collections'));
      list.forEach((f, i) => target(folderRow(f, i), f.id));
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
  on(document, 
    'dragstart',
    (e) => {
      if (!opts.dragDock) return;
      const t = e.target;
      const m = R.at(e.clientX, e.clientY) || R.describe(t.closest && t.closest('img, video'));
      if (m && (m.src || m.kind === 'svg')) dragged = { kind: 'media', media: m };
      else {
        const a = t.closest && t.closest('a[href]');
        if (!a || !/^https?:/.test(a.href)) return;
        dragged = { kind: 'link', url: a.href, title: (a.textContent || '').trim().slice(0, 160) };
      }
      openDock();
    },
    true,
  );
  on(document, 'dragend', () => setTimeout(closeDock, 60), true);

  // ---------- area capture ----------
  // Drag out an area, then adjust it: drag the edges or corners to resize, drag inside to
  // move, arrow keys to nudge (Shift for 10px, Alt to resize). Enter, a double-click or
  // Save captures it; Esc or Cancel leaves. Dragging outside the box starts a new one.
  let region = null;
  async function regionSelect(preset = '') {
    if (region) return;
    hideHover(true);
    closeMenu();
    const HANDLES = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];
    region = h(
      'div',
      'region',
      `<div class="hint">${ICON.area}<span>Drag to select an area</span><kbd>Esc</kbd></div>` +
        `<div class="box">${HANDLES.map((d) => `<i class="hdl" data-h="${d}"></i>`).join('')}</div>` +
        `<div class="size"></div>` +
        `<div class="bar"><button class="pick" title="Choose a collection"><span class="where"></span>${ICON.chevron}</button>` +
        `<button class="ghost cancel" title="Cancel (Esc)">Cancel</button>` +
        `<button class="primary save" title="Capture (Enter)">Capture</button></div>`,
    );
    const L = ui();
    L.appendChild(region);
    const box = region.querySelector('.box');
    const size = region.querySelector('.size');
    const hint = region.querySelector('.hint');
    const bar = region.querySelector('.bar');
    const where = region.querySelector('.where');

    let folder = preset || '';
    const nameFolder = async () => {
      if (!folder) return (where.textContent = 'Inbox');
      const f = (await folders()).find((x) => x.id === folder);
      where.textContent = f ? f.name : 'Inbox';
    };
    nameFolder();

    let sel = null; // { x, y, w, h } in viewport CSS pixels
    let drag = null; // { mode: 'draw' | 'move' | 'resize', handle, x0, y0, orig, id }
    const MIN = 8;
    const vw = () => document.documentElement.clientWidth || innerWidth;
    const vh = () => document.documentElement.clientHeight || innerHeight;
    const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

    function layout() {
      const editing = !!sel && !drag;
      region.classList.toggle('has', !!sel);
      region.classList.toggle('editing', editing);
      if (!sel) {
        box.style.display = size.style.display = bar.style.display = 'none';
        return;
      }
      const W = vw();
      const H = vh();
      const { x, y, w, h: hh } = sel;
      Object.assign(box.style, { display: 'block', left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${hh}px` });
      box.classList.toggle('small', w < 48 || hh < 48);

      // The size, above the box's top-left corner, or just inside it at the top of the window.
      size.textContent = `${Math.round(w)} × ${Math.round(hh)}`;
      size.style.display = 'block';
      const sw = size.offsetWidth;
      const sh = size.offsetHeight;
      size.style.left = `${clamp(x, 8, W - sw - 8)}px`;
      size.style.top = `${y - sh - 8 >= 8 ? y - sh - 8 : y + 8}px`;

      // The toolbar: below the box's right edge, above it when there's no room, else inside.
      bar.style.display = editing ? 'flex' : 'none';
      if (editing) {
        const bw = bar.offsetWidth;
        const bh = bar.offsetHeight;
        let top = y + hh + 10;
        if (top + bh > H - 8) top = y - bh - 10;
        if (top < 8) top = Math.min(H - bh - 8, y + hh - bh - 10);
        bar.style.left = `${clamp(x + w - bw, 8, W - bw - 8)}px`;
        bar.style.top = `${clamp(top, 8, H - bh - 8)}px`;
      }
    }

    const done = () => {
      if (!region) return;
      closeMenu();
      region.remove();
      region = null;
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('resize', onResize, true);
    };

    async function confirm() {
      if (!sel || sel.w < MIN || sel.h < MIN) return;
      const W = vw();
      const H = vh();
      const x = clamp(sel.x, 0, W);
      const y = clamp(sel.y, 0, H);
      const rect = {
        x,
        y,
        w: clamp(sel.x + sel.w, 0, W) - x,
        h: clamp(sel.y + sel.h, 0, H) - y,
        viewW: W,
        viewH: H,
        dpr: window.devicePixelRatio || 1,
      };
      const v = window.visualViewport;
      if (v && v.scale && Math.abs(v.scale - 1) > 0.001) rect.vv = { x: v.offsetLeft, y: v.offsetTop, scale: v.scale };
      const chosen = folder;
      done();
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const res = await send({ type: 'region-selected', rect, folder: chosen });
      if (!res || !res.ok) showToast({ title: 'Capture failed', sub: (res && res.error) || '', state: 'err' });
    }

    // ---- pointer ----
    region.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      const t = e.target;
      if (t.closest('.bar')) return;
      e.preventDefault();
      e.stopPropagation();
      if (menu) closeMenu();
      const hdl = t.closest('.hdl');
      const inside = t.closest('.box');
      const mode = hdl ? 'resize' : inside && sel ? 'move' : 'draw';
      drag = { mode, handle: hdl ? hdl.dataset.h : '', x0: e.clientX, y0: e.clientY, orig: sel && { ...sel }, id: e.pointerId, moved: false };
      region.setPointerCapture(e.pointerId);
      region.dataset.mode = mode === 'resize' ? `resize-${drag.handle}` : mode;
      hint.classList.add('gone');
    });
    region.addEventListener('pointermove', (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      e.preventDefault();
      const W = vw();
      const H = vh();
      const cx = clamp(e.clientX, 0, W);
      const cy = clamp(e.clientY, 0, H);
      if (!drag.moved && Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < 3) return;
      drag.moved = true;
      if (drag.mode === 'draw') {
        const x0 = clamp(drag.x0, 0, W);
        const y0 = clamp(drag.y0, 0, H);
        sel = { x: Math.min(x0, cx), y: Math.min(y0, cy), w: Math.abs(cx - x0), h: Math.abs(cy - y0) };
      } else if (drag.mode === 'move') {
        const o = drag.orig;
        sel = { ...o, x: clamp(o.x + e.clientX - drag.x0, 0, W - o.w), y: clamp(o.y + e.clientY - drag.y0, 0, H - o.h) };
      } else {
        // Edges follow the pointer; dragging past the opposite edge flips the box over.
        const o = drag.orig;
        let l = o.x;
        let t = o.y;
        let r = o.x + o.w;
        let b = o.y + o.h;
        const hd = drag.handle;
        if (hd.includes('w')) l = cx;
        if (hd.includes('e')) r = cx;
        if (hd.includes('n')) t = cy;
        if (hd.includes('s')) b = cy;
        sel = { x: Math.min(l, r), y: Math.min(t, b), w: Math.abs(r - l), h: Math.abs(b - t) };
      }
      layout();
    });
    const endDrag = (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      const d = drag;
      drag = null;
      delete region.dataset.mode;
      try {
        region.releasePointerCapture(e.pointerId);
      } catch {}
      // A click without a drag outside the box keeps the old selection.
      if (d.mode === 'draw' && !d.moved) sel = d.orig;
      if (sel && (sel.w < MIN || sel.h < MIN)) sel = d.mode === 'draw' ? d.orig : sel;
      if (sel && (sel.w < MIN || sel.h < MIN)) sel = null;
      if (!sel) hint.classList.remove('gone');
      layout();
    };
    region.addEventListener('pointerup', endDrag);
    region.addEventListener('pointercancel', endDrag);
    region.addEventListener('dblclick', (e) => {
      if (sel && e.target.closest('.box')) {
        e.preventDefault();
        confirm();
      }
    });
    // The page shouldn't scroll under the selection: what's captured is what's on screen.
    region.addEventListener('wheel', (e) => e.preventDefault(), { passive: false });
    region.addEventListener('contextmenu', (e) => e.preventDefault());

    // ---- toolbar ----
    for (const b of bar.querySelectorAll('button')) b.addEventListener('pointerdown', (e) => e.stopPropagation());
    bar.querySelector('.cancel').addEventListener('click', (e) => {
      e.stopPropagation();
      done();
    });
    bar.querySelector('.save').addEventListener('click', (e) => {
      e.stopPropagation();
      confirm();
    });
    const pickBtn = bar.querySelector('.pick');
    pickBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (menu) return closeMenu();
      const r = bar.getBoundingClientRect();
      openMenu(pickBtn, (id) => {
        folder = id;
        nameFolder();
      }, { above: r.bottom + 260 > vh() });
    });

    // ---- keyboard ----
    const onKey = (e) => {
      if (!region) return;
      const k = e.key;
      const nudge = k.startsWith('Arrow');
      if (k !== 'Escape' && k !== 'Enter' && !nudge) return;
      if (menu && k !== 'Escape') return; // the menu has the keys
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      if (k === 'Escape') {
        if (menu) return closeMenu();
        if (drag) {
          sel = drag.orig;
          drag = null;
          delete region.dataset.mode;
          return layout();
        }
        return done();
      }
      if (k === 'Enter') return confirm();
      if (!sel || drag) return;
      const step = e.shiftKey ? 10 : 1;
      const dx = k === 'ArrowLeft' ? -step : k === 'ArrowRight' ? step : 0;
      const dy = k === 'ArrowUp' ? -step : k === 'ArrowDown' ? step : 0;
      const W = vw();
      const H = vh();
      if (e.altKey) {
        sel.w = clamp(sel.w + dx, MIN, W - sel.x);
        sel.h = clamp(sel.h + dy, MIN, H - sel.y);
      } else {
        sel.x = clamp(sel.x + dx, 0, W - sel.w);
        sel.y = clamp(sel.y + dy, 0, H - sel.h);
      }
      layout();
    };
    window.addEventListener('keydown', onKey, true);
    const onResize = () => {
      if (!sel) return;
      const W = vw();
      const H = vh();
      sel.w = Math.min(sel.w, W);
      sel.h = Math.min(sel.h, H);
      sel.x = clamp(sel.x, 0, W - sel.w);
      sel.y = clamp(sel.y, 0, H - sel.h);
      layout();
    };
    window.addEventListener('resize', onResize, true);
    layout();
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
  let panel = null;
  async function openBatch() {
    if (panel) return;
    hideHover(true);
    const [list] = await Promise.all([folders(), R.warm()]);
    let folder = '';
    panel = h('div', 'scrim');
    const sheet = h('div', 'sheet');
    setHTML(sheet, `
      <div class="sheet-head">
        <span class="t">Save images and videos</span><span class="c"></span>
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
      </div>`);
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
      setHTML(pickBtn, i < 0 ? `<span class="inbox-tile">${ICON.inbox}</span><span class="name">Inbox</span>${ICON.chevron}` : `${tile(list[i], i)}<span class="name">${esc(list[i].name)}</span>${ICON.chevron}`);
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
      for (const im of R.pageMedia()) {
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
      const dims = im.kind === 'video' && im.q && im.q !== 700 && im.q >= 240 ? `${Math.round(im.q)}p` : im.w ? `${im.w} × ${im.h}` : '';
      const badge = im.kind === 'video' ? `<span class="kind">${ICON.play}Video</span>` : '';
      const cell = h('div', 'cell', `<img alt="" loading="lazy"><span class="tick">${ICON.check}</span>${badge}<span class="dims">${dims}</span>`);
      if (im.thumb) cell.querySelector('img').src = im.thumb;
      else {
        const v = h('video');
        Object.assign(v, { muted: true, preload: 'metadata', src: im.src + '#t=0.5' });
        cell.querySelector('img').replaceWith(v);
      }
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
      const nv = images.filter((i) => i.kind === 'video').length;
      $('.c').textContent = nv ? `${images.length - nv} images · ${nv} video${nv === 1 ? '' : 's'}` : `${images.length} found`;
      status.textContent = picked.size ? `${picked.size} selected` : 'Click images to select them';
      go.disabled = !picked.size;
      go.textContent = picked.size ? `Save ${picked.size} item${picked.size === 1 ? '' : 's'}` : 'Save';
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
      if (!images.length) grid.appendChild(h('div', 'empty', 'Nothing this size on the page.'));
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


  // ---------- element picker ----------
  // Point at anything: media is saved as its original file, anything else as a screenshot
  // of exactly that element. ↑ ↓ (or Alt + scroll) step out to the parent and back; plain
  // scrolling still scrolls the page.
  let picker = null;
  function pickElement(folder) {
    if (picker) return;
    hideHover(true);
    closeMenu();
    const L = ui();
    const box = h('div', 'pick-box');
    const tag = h('div', 'pick-tag');
    const hint = h('div', 'pick-hint', `${ICON.target}<span>Click what you want to save</span><span class="dim"><kbd>↑</kbd><kbd>↓</kbd> parent and child</span><kbd>Esc</kbd>`);
    L.append(box, tag, hint);
    picker = { box, tag, hint, chain: [], level: 0, x: -1, y: -1, folder, target: null };

    const build = (x, y) => {
      const top = document.elementsFromPoint(x, y).find((n) => n !== host && n !== document.documentElement);
      if (!top) return;
      // The first level is the media under the pointer when there is some, seen through
      // the links and overlays covering it.
      const d = R.at(x, y, { min: 24 });
      const chain = [];
      let e = d ? d.el : top instanceof SVGElement && top.tagName !== 'svg' ? top.ownerSVGElement || top : top;
      for (; e && e !== document.documentElement; e = e.parentElement) {
        const r = e.getBoundingClientRect();
        if (r.width < 8 || r.height < 8) continue;
        if (chain.length && sameBox(r, chain[chain.length - 1].getBoundingClientRect())) continue; // wrappers add nothing
        chain.push(e);
      }
      picker.chain = chain;
      picker.media = d;
      if (d && d.kind === 'video' && !picker.warmed) {
        picker.warmed = true;
        R.warm().then(refresh);
      }
      picker.level = Math.min(picker.level, chain.length - 1);
    };
    const sameBox = (a, b) => Math.abs(a.left - b.left) < 2 && Math.abs(a.top - b.top) < 2 && Math.abs(a.width - b.width) < 2 && Math.abs(a.height - b.height) < 2;
    const show = () => {
      const el = picker.chain[picker.level];
      if (!el) {
        box.style.display = tag.style.display = 'none';
        picker.target = null;
        return;
      }
      const d = picker.level === 0 && picker.media && picker.media.el === el ? picker.media : R.describe(el);
      picker.target = d && (d.src || d.kind === 'svg' || d.kind === 'canvas' || (d.kind === 'video')) ? d : { kind: 'element', el };
      const r = el.getBoundingClientRect();
      Object.assign(box.style, { display: 'block', left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px` });
      box.classList.toggle('media', picker.target.kind !== 'element');
      const what = picker.target.kind === 'element' ? `Screenshot · ${Math.round(r.width)} × ${Math.round(r.height)}` : R.label(picker.target);
      const name = el.tagName.toLowerCase() + (el.id ? `#${el.id}` : '');
      setHTML(tag, `<b>${esc(what)}</b><span>${esc(name)}</span>`);
      tag.style.display = 'flex';
      const below = r.bottom + 34 < innerHeight;
      tag.style.left = `${Math.max(8, Math.min(r.left, innerWidth - tag.offsetWidth - 8))}px`;
      tag.style.top = `${below ? r.bottom + 8 : Math.max(8, r.top - 34)}px`;
      if (r.top < 0 && r.bottom > innerHeight - 34) tag.style.top = `${innerHeight - 42}px`;
    };
    const refresh = () => {
      if (!picker || picker.x < 0) return;
      build(picker.x, picker.y);
      show();
    };
    let raf = 0;
    const onMove = (e) => {
      picker.x = e.clientX;
      picker.y = e.clientY;
      picker.level = 0;
      if (!raf) raf = requestAnimationFrame(() => ((raf = 0), refresh()));
    };
    const step = (by) => {
      if (!picker.chain.length) return;
      picker.level = Math.max(0, Math.min(picker.chain.length - 1, picker.level + by));
      show();
    };
    const block = (e) => {
      if (e.composedPath && e.composedPath().includes(host)) return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
    };
    const onClick = async (e) => {
      block(e);
      if (e.button !== 0) return;
      const t = picker.target;
      const f = picker.folder;
      done();
      if (!t) return;
      showToast({ title: 'Saving to Kept…', state: 'busy' });
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      if (t.kind === 'element') {
        const res = await captureElement(t.el, f);
        if (!res || !res.ok) showToast({ title: 'Capture failed', sub: (res && res.error) || '', state: 'err' });
      } else await saveTarget(t, f);
    };
    const onWheel = (e) => {
      if (!e.altKey) return;
      block(e);
      step(e.deltaY < 0 ? 1 : -1);
    };
    const onKey = (e) => {
      if (!['Escape', 'ArrowUp', 'ArrowDown', 'Enter'].includes(e.key)) return;
      // The page never sees these: Enter would open whatever link has focus.
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      if (e.key === 'Escape') done();
      else if (e.key === 'ArrowUp') step(1);
      else if (e.key === 'ArrowDown') step(-1);
      else if (picker.target) onClick({ button: 0, preventDefault() {}, stopPropagation() {}, stopImmediatePropagation() {} });
    };
    const onScroll = () => requestAnimationFrame(show);
    const evs = [
      ['mousemove', onMove, { capture: true, passive: true }],
      ['click', onClick, true],
      ['mousedown', block, true],
      ['mouseup', block, true],
      ['pointerdown', block, true],
      ['pointerup', block, true],
      ['auxclick', block, true],
      ['contextmenu', (e) => (block(e), done()), true],
      ['wheel', onWheel, { capture: true, passive: false }],
      ['keydown', onKey, true],
      ['scroll', onScroll, { capture: true, passive: true }],
    ];
    for (const [t, f, o] of evs) window.addEventListener(t, f, o);
    const cursor = document.createElement('style');
    cursor.textContent = 'html, html * { cursor: crosshair !important; }';
    (document.head || document.documentElement).appendChild(cursor);
    function done() {
      if (!picker) return;
      for (const [t, f, o] of evs) window.removeEventListener(t, f, o);
      box.remove();
      tag.remove();
      hint.remove();
      cursor.remove();
      picker = null;
    }
    if (px >= 0) onMove({ clientX: px, clientY: py });
  }

  // ---------- element capture (driven by the service worker) ----------
  // The element is scrolled band by band inside whatever actually scrolls it: the window,
  // or an inner panel on sites that scroll one.
  let elCap = null;
  function scrollerOf(el) {
    for (let e = el.parentElement; e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
      const oy = getComputedStyle(e).overflowY;
      if (/(auto|scroll|overlay)/.test(oy) && e.scrollHeight > e.clientHeight + 4) return e;
    }
    return document.scrollingElement || document.documentElement;
  }
  function elBegin() {
    const el = capEl;
    if (!el || !el.isConnected) return null;
    const doc = document.documentElement;
    const sc = scrollerOf(el);
    elCap = { el, sc, top: sc.scrollTop, left: sc.scrollLeft, x: scrollX, y: scrollY, behavior: [doc.style.scrollBehavior, sc.style.scrollBehavior], hidden: [] };
    doc.style.scrollBehavior = 'auto';
    sc.style.scrollBehavior = 'auto';
    if (toast) toast.classList.remove('show');
    const r = el.getBoundingClientRect();
    return { w: r.width, h: r.height, viewW: doc.clientWidth, viewH: innerHeight, dpr: window.devicePixelRatio || 1 };
  }
  // The part of the window the scroller shows.
  function visible() {
    const sc = elCap.sc;
    if (sc === document.scrollingElement || sc === document.documentElement) return { vt: 0, vb: innerHeight };
    const r = sc.getBoundingClientRect();
    return { vt: Math.max(0, r.top), vb: Math.min(innerHeight, r.bottom) };
  }
  function rectNow() {
    const r = elCap.el.getBoundingClientRect();
    return { x: r.left, y: r.top, w: r.width, h: r.height, ...visible() };
  }
  // Bring the band starting `offset` px into the element to the top of what's visible. An
  // element that fits is centred instead, clear of sticky headers.
  function elScroll(offset, hideSticky) {
    if (!elCap) return null;
    // Every band, since some bars (a back-to-top button) only appear once the page scrolls.
    if (hideSticky) {
      for (const n of document.querySelectorAll('body *')) {
        if (n === elCap.el || n.contains(elCap.el) || elCap.el.contains(n)) continue;
        const p = getComputedStyle(n).position;
        if ((p === 'fixed' || p === 'sticky') && n.style.visibility !== 'hidden') {
          elCap.hidden.push([n, n.style.visibility]);
          n.style.visibility = 'hidden';
        }
      }
    }
    const r0 = elCap.el.getBoundingClientRect();
    const { vt, vb } = visible();
    if (offset === 0 && r0.top >= vt && r0.bottom <= vb) return rectNow();
    const fits = r0.height <= vb - vt;
    elCap.sc.scrollTop += fits ? r0.top - vt - (vb - vt - r0.height) / 2 : r0.top + offset - vt;
    return rectNow();
  }
  function elEnd() {
    if (!elCap) return;
    for (const [n, v] of elCap.hidden) n.style.visibility = v;
    elCap.sc.scrollTop = elCap.top;
    elCap.sc.scrollLeft = elCap.left;
    window.scrollTo(elCap.x, elCap.y);
    document.documentElement.style.scrollBehavior = elCap.behavior[0];
    elCap.sc.style.scrollBehavior = elCap.behavior[1];
    elCap = null;
    capEl = null;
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
        regionSelect(msg.folder || '');
        break;
      case 'kept-batch':
        openBatch();
        break;
      case 'kept-progress':
        if (panel) panel.querySelector('.status').textContent = msg.done < msg.total ? `Saving ${msg.done + 1} of ${msg.total}…` : 'Done';
        else if (msg.done < msg.total) showToast({ title: `Saving ${msg.done + 1} of ${msg.total}…`, state: 'busy' });
        break;
      case 'kept-resolve-last': {
        // What the right-click landed on, looked at through overlays and links; its element is
        // described again for the freshest source (the full list of renditions, X's MP4s).
        const hit = lastHit;
        R.warm().then(() => {
          let d = hit && hit.d;
          if (d && d.el && d.el.isConnected) {
            const fresh = R.describe(d.el);
            if (fresh && (fresh.src || !d.src)) d = fresh;
          }
          else if (hit) d = R.at(hit.x, hit.y);
          sendResponse(d ? R.request(d) : null);
        });
        return true;
      }
      case 'kept-pick':
        pickElement(msg.folder || '');
        break;
      case 'kept-el-begin':
        sendResponse(elBegin());
        break;
      case 'kept-el-scroll':
        sendResponse(elScroll(msg.offset, msg.hideSticky));
        break;
      case 'kept-el-end':
        elEnd();
        sendResponse(true);
        break;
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
