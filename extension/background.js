// Kept extension service worker. It talks to the Kept desktop app's local API on
// 127.0.0.1 (ports 47821-47825) and does the work the page itself cannot: fetching
// media with the page's cookies, taking screenshots and stitching full-page captures.
const PORTS = [47821, 47822, 47823, 47824, 47825];
let apiBase = null;

async function findApi() {
  if (apiBase) {
    try {
      const r = await fetch(apiBase + '/ping', { cache: 'no-store' });
      if (r.ok) return apiBase;
    } catch {}
    apiBase = null;
  }
  for (const p of PORTS) {
    try {
      const r = await fetch(`http://127.0.0.1:${p}/api/ping`, { cache: 'no-store' });
      const j = await r.json();
      if (j.app === 'Kept') {
        apiBase = `http://127.0.0.1:${p}/api`;
        return apiBase;
      }
    } catch {}
  }
  return null;
}

async function api(path, opts = {}) {
  const base = await findApi();
  if (!base) throw new Error('Kept isn’t running. Open Kept, then try again.');
  const r = await fetch(base + path, {
    ...opts,
    headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
  });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || `Kept returned ${r.status}`);
  return j;
}

const save = (body) => api('/save', { method: 'POST', body: JSON.stringify(body) });
const itemName = (r) => (r && r.item && (r.item.name || r.item.title)) || 'item';

// ---------- settings ----------
const DEFAULTS = { hoverButton: true, altClick: true, dragDock: true, defaultFolder: '', minBatchSize: 160 };
const settings = () => chrome.storage.sync.get(DEFAULTS);

// Folder ids given explicitly win; otherwise the default folder from the popup.
async function withFolder(extra = {}) {
  if (extra.folders && extra.folders.length) return extra;
  const { defaultFolder } = await settings();
  return defaultFolder ? { ...extra, folders: [defaultFolder] } : extra;
}

// ---------- helpers ----------
function blobToDataUrl(blob) {
  return new Promise((resolve, reject) => {
    const fr = new FileReader();
    fr.onload = () => resolve(fr.result);
    fr.onerror = reject;
    fr.readAsDataURL(blob);
  });
}

async function fetchAsData(url, referrer) {
  const r = await fetch(url, { referrer: referrer || undefined, credentials: 'include' });
  if (!r.ok) throw new Error('fetch ' + r.status);
  const blob = await r.blob();
  if (blob.size > 200 * 1024 * 1024) throw new Error('too large');
  return { data: await blobToDataUrl(blob), mime: blob.type };
}

function filenameFrom(url) {
  try {
    return decodeURIComponent(new URL(url).pathname.split('/').pop() || '') || undefined;
  } catch {
    return undefined;
  }
}

async function tell(tabId, msg) {
  if (tabId == null) return null;
  try {
    return await chrome.tabs.sendMessage(tabId, msg);
  } catch {
    return null; // chrome:// pages, the web store and other pages scripts cannot run on
  }
}

// A toast on the page: a title, an optional subtitle and an optional thumbnail URL.
const toast = (tabId, text, ok = true, more = {}) => tell(tabId, { type: 'kept-toast', text, ok, ...more });

// The name of the collection a save went to, for the toast's title.
async function whereTo(extra = {}) {
  const id = extra.folders && extra.folders[0];
  if (!id) return 'Kept';
  const list = folderCache.length ? folderCache : await loadFolders();
  const f = list.find((x) => x.id === id);
  return f ? f.name : 'Kept';
}

// A small JPEG of a screenshot for the toast and the popup preview.
async function thumbOf(dataUrl, width = 120) {
  let bmp = null;
  try {
    bmp = await bitmapOf(dataUrl);
    const w = Math.min(width, bmp.width);
    const h = Math.max(1, Math.round((bmp.height * w) / bmp.width));
    const c = new OffscreenCanvas(w, h);
    const g = c.getContext('2d');
    g.imageSmoothingQuality = 'high';
    g.drawImage(bmp, 0, 0, w, h);
    return blobToDataUrl(await c.convertToBlob({ type: 'image/jpeg', quality: 0.82 }));
  } catch {
    return '';
  } finally {
    if (bmp) bmp.close();
  }
}

// The popup's preview capture, reused by "Save page" when nothing has changed since.
let lastShot = null;

async function ensureContent(tab) {
  const pong = await tell(tab.id, { type: 'kept-hello' });
  if (pong) return;
  await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ['glyphs.js', 'content.js'] });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// captureVisibleTab is rate-limited to two calls a second.
let lastCapture = 0;
async function captureTab(tab, format = 'png', quality = 90) {
  const wait = lastCapture + 560 - Date.now();
  if (wait > 0) await sleep(wait);
  await tell(tab.id, { type: 'kept-hide-ui', on: true });
  try {
    lastCapture = Date.now();
    const opts = format === 'jpeg' ? { format: 'jpeg', quality } : { format: 'png' };
    return await chrome.tabs.captureVisibleTab(tab.windowId, opts);
  } finally {
    await tell(tab.id, { type: 'kept-hide-ui', on: false });
  }
}

async function bitmapOf(dataUrl) {
  return createImageBitmap(await (await fetch(dataUrl)).blob());
}

async function cropDataUrl(dataUrl, rect, dpr) {
  const bmp = await bitmapOf(dataUrl);
  try {
    const sx = Math.max(0, Math.round(rect.x * dpr));
    const sy = Math.max(0, Math.round(rect.y * dpr));
    const sw = Math.min(bmp.width - sx, Math.round(rect.w * dpr));
    const sh = Math.min(bmp.height - sy, Math.round(rect.h * dpr));
    if (sw < 4 || sh < 4) throw new Error('Selection is too small');
    const c = new OffscreenCanvas(sw, sh);
    c.getContext('2d').drawImage(bmp, sx, sy, sw, sh, 0, 0, sw, sh);
    return blobToDataUrl(await c.convertToBlob({ type: 'image/png' }));
  } finally {
    bmp.close();
  }
}

// ---------- savers ----------
async function saveImage({ srcUrl, pageUrl, title, tabId, extra = {} }) {
  extra = await withFolder(extra);
  let body = { kind: 'image', srcUrl, pageUrl, title, ...extra };
  if (srcUrl.startsWith('data:')) {
    body.data = srcUrl;
    body.mime = srcUrl.slice(5, srcUrl.indexOf(';'));
    delete body.srcUrl;
  } else {
    try {
      const { data, mime } = await fetchAsData(srcUrl, pageUrl);
      body = { ...body, data, mime, filename: filenameFrom(srcUrl) };
    } catch {
      // Let the app download it (it sends a Referer, which many CDNs require).
    }
  }
  const r = await save(body);
  if (tabId != null) {
    const thumb = srcUrl.length < 200000 ? srcUrl : '';
    const title = r.reused ? `Already in ${await whereTo(extra)}` : `Saved to ${await whereTo(extra)}`;
    await toast(tabId, title, true, { sub: itemName(r), thumb });
  }
  return r;
}

async function saveVideo({ srcUrl, pageUrl, title, tabId, tab, rect, extra = {} }) {
  extra = await withFolder(extra);
  if (srcUrl && /^https?:/.test(srcUrl)) {
    await toast(tabId, 'Downloading video…', true, { sub: title || '', busy: true });
    const r = await save({ kind: 'video', srcUrl, pageUrl, title, ...extra });
    await toast(tabId, `Saved to ${await whereTo(extra)}`, true, { sub: `Video · ${itemName(r)}` });
    return r;
  }
  // Streaming videos (blob: or MSE sources) can't be downloaded: keep the current
  // frame with the page link and time, like a bookmark into the video.
  const shot = await captureTab(tab);
  const screenshot = rect ? await cropDataUrl(shot, rect, rect.dpr || 1) : shot;
  let url = pageUrl;
  if (rect && rect.time > 1 && /youtube\.com\/watch/.test(pageUrl)) {
    const u = new URL(pageUrl);
    u.searchParams.set('t', Math.floor(rect.time) + 's');
    url = u.toString();
  }
  const r = await save({ kind: 'page', url, title: title || 'Video', screenshot, ...extra, tags: [...(extra.tags || []), 'video'] });
  await toast(tabId, `Saved to ${await whereTo(extra)}`, true, { sub: 'This frame, with a link back to the video', thumb: await thumbOf(screenshot) });
  return r;
}

async function savePage(tab, extra = {}) {
  extra = await withFolder(extra);
  const fresh = lastShot && lastShot.tabId === tab.id && lastShot.url === tab.url && Date.now() - lastShot.at < 20000;
  // Page bookmarks only use the screenshot as a thumbnail, so JPEG is 5-8x faster and smaller.
  const screenshot = fresh ? lastShot.data : await captureTab(tab, 'jpeg', 90);
  lastShot = null;
  const r = await save({ kind: 'page', url: tab.url, title: extra.title || tab.title, screenshot, ...extra });
  await toast(tab.id, `Saved to ${await whereTo(extra)}`, true, { sub: itemName(r), thumb: await thumbOf(screenshot) });
  return r;
}

async function saveBookmark(url, tab, extra = {}) {
  extra = await withFolder(extra);
  const r = await save({ kind: 'link', url, title: extra.title || (url === tab.url ? tab.title : undefined), ...extra });
  await toast(tab.id, `Saved to ${await whereTo(extra)}`, true, { sub: `Link · ${itemName(r)}` });
  return r;
}

async function saveNote(text, tab, extra = {}) {
  extra = await withFolder(extra);
  const body = `${text.trim()}\n\n${tab.title || ''}\n${tab.url}`;
  const r = await save({ kind: 'note', text: body, pageUrl: tab.url, ...extra });
  await toast(tab.id, `Saved to ${await whereTo(extra)}`, true, { sub: 'Note from your selection' });
  return r;
}

async function saveScreenshot(tab, data, extra, label) {
  extra = await withFolder(extra);
  const r = await save({ kind: 'image', data, mime: 'image/png', filename: 'capture.png', pageUrl: tab.url, title: extra.title || tab.title, ...extra });
  await toast(tab.id, `Saved to ${await whereTo(extra)}`, true, { sub: `${label[0].toUpperCase()}${label.slice(1)} · ${itemName(r)}`, thumb: await thumbOf(data) });
  return r;
}

async function captureVisible(tab, extra = {}) {
  return saveScreenshot(tab, await captureTab(tab), extra, 'screenshot');
}

async function startRegion(tab, extra = {}) {
  await chrome.storage.session.set({ pendingRegion: { tabId: tab.id, extra } });
  await ensureContent(tab);
  await tell(tab.id, { type: 'kept-region' });
}

// Scroll the page a screen at a time, capture each, and stitch them on a canvas. The
// scale comes from the captured bitmap itself, so zoom and DPI never misalign the strips.
async function captureFull(tab, extra = {}) {
  await ensureContent(tab);
  const m = await tell(tab.id, { type: 'kept-full-begin' });
  if (!m) throw new Error('This page cannot be captured');
  const MAX_PX = 20000; // keep the canvas inside what browsers can allocate
  let canvas = null;
  let ctx = null;
  let scale = 1;
  let total = m.height;
  try {
    let y = 0;
    let first = true;
    for (let guard = 0; guard < 200; guard++) {
      const at = await tell(tab.id, { type: 'kept-full-scroll', y, first });
      first = false;
      await sleep(150); // let lazy images and sticky bars settle
      const bmp = await bitmapOf(await captureTab(tab));
      try {
        if (!canvas) {
          scale = bmp.width / m.width;
          total = Math.min(m.height, Math.floor(MAX_PX / scale));
          canvas = new OffscreenCanvas(bmp.width, Math.round(total * scale));
          ctx = canvas.getContext('2d');
        }
        const realY = at ? at.y : y;
        const viewH = bmp.height / scale;
        const keep = Math.min(viewH, total - realY);
        if (keep > 0) {
          const h = Math.round(keep * scale);
          ctx.drawImage(bmp, 0, 0, bmp.width, h, 0, Math.round(realY * scale), bmp.width, h);
        }
        if (realY + viewH >= total || (at && at.y < y)) break;
        y = realY + viewH;
      } finally {
        bmp.close();
      }
    }
  } finally {
    await tell(tab.id, { type: 'kept-full-end' });
  }
  const data = await blobToDataUrl(await canvas.convertToBlob({ type: 'image/png' }));
  return saveScreenshot(tab, data, extra, 'full page');
}

async function batchSave(tab, items, extra = {}) {
  extra = await withFolder(extra);
  let ok = 0;
  let failed = 0;
  let done = 0;
  let next = 0;
  const concurrency = Math.min(4, items.length);
  const worker = async () => {
    while (next < items.length) {
      const it = items[next++];
      try {
        await saveImage({ srcUrl: it.src, pageUrl: tab.url, title: it.alt || tab.title, tabId: null, extra });
        ok++;
      } catch {
        failed++;
      }
      done++;
      await tell(tab.id, { type: 'kept-progress', done, total: items.length });
    }
  };
  await tell(tab.id, { type: 'kept-progress', done: 0, total: items.length });
  await Promise.all(Array.from({ length: concurrency }, worker));
  const where = await whereTo(extra);
  if (failed) await toast(tab.id, `Saved ${ok} of ${ok + failed} images`, false, { sub: `${failed} couldn’t be downloaded` });
  else await toast(tab.id, `Saved to ${where}`, true, { sub: `${ok} image${ok === 1 ? '' : 's'}`, thumb: items[0] && items[0].src.length < 200000 ? items[0].src : '' });
  return { ok, failed };
}

async function startBatch(tab) {
  await ensureContent(tab);
  await tell(tab.id, { type: 'kept-batch' });
}

// ---------- folders & context menus ----------
let folderCache = [];
async function loadFolders() {
  try {
    folderCache = await api('/folders');
  } catch {
    folderCache = [];
  }
  return folderCache;
}

let building = null;
function buildMenus() {
  building = building || doBuildMenus().finally(() => (building = null));
  return building;
}

async function doBuildMenus() {
  await chrome.contextMenus.removeAll();
  const folders = await loadFolders();
  const groups = [
    ['image', 'Save image to Kept', ['image']],
    ['video', 'Save video to Kept', ['video']],
    ['link', 'Save link to Kept', ['link']],
    ['selection', 'Save selection as a note', ['selection']],
    ['page', 'Save page to Kept', ['page']],
  ];
  for (const [id, title, contexts] of groups) {
    chrome.contextMenus.create({ id, title, contexts });
    if (folders.length) {
      const parent = `${id}|to`;
      chrome.contextMenus.create({ id: parent, title: `${title.replace(' to Kept', '')} to folder`, contexts });
      for (const f of folders) chrome.contextMenus.create({ id: `${id}|${f.id}`, parentId: parent, title: f.path || f.name, contexts });
    }
  }
  chrome.contextMenus.create({ id: 'sep1', type: 'separator', contexts: ['page', 'image', 'video'] });
  chrome.contextMenus.create({ id: 'region', title: 'Capture area…', contexts: ['page', 'image', 'video'] });
  chrome.contextMenus.create({ id: 'visible', title: 'Capture visible part', contexts: ['page', 'image', 'video'] });
  chrome.contextMenus.create({ id: 'full', title: 'Capture full page', contexts: ['page', 'image', 'video'] });
  chrome.contextMenus.create({ id: 'batch', title: 'Save images on this page…', contexts: ['page', 'image'] });
}

chrome.runtime.onInstalled.addListener(buildMenus);
chrome.runtime.onStartup.addListener(buildMenus);

async function run(kind, tab, info = {}, extra = {}) {
  if (kind === 'image') return saveImage({ srcUrl: info.srcUrl, pageUrl: info.pageUrl || tab.url, title: tab.title, tabId: tab.id, extra });
  if (kind === 'video') {
    const rect = await tell(tab.id, { type: 'kept-last-target' });
    return saveVideo({ srcUrl: info.srcUrl, pageUrl: info.pageUrl || tab.url, title: tab.title, tabId: tab.id, tab, rect, extra });
  }
  if (kind === 'link') return saveBookmark(info.linkUrl, tab, extra);
  if (kind === 'selection') return saveNote(info.selectionText || '', tab, extra);
  if (kind === 'page') return savePage(tab, extra);
  if (kind === 'bookmark') return saveBookmark(tab.url, tab, extra);
  if (kind === 'region') return startRegion(tab, extra);
  if (kind === 'visible') return captureVisible(tab, extra);
  if (kind === 'full') return captureFull(tab, extra);
  if (kind === 'batch') return startBatch(tab);
  return null;
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const [kind, folder] = String(info.menuItemId).split('|');
  const extra = folder && folder !== 'to' ? { folders: [folder] } : {};
  try {
    await run(kind, tab, info, extra);
  } catch (e) {
    await toast(tab && tab.id, String(e.message || e), false);
  }
});

const COMMANDS = {
  'save-page': 'page',
  'save-bookmark': 'bookmark',
  'capture-region': 'region',
  'capture-visible': 'visible',
  'capture-full': 'full',
  'batch-images': 'batch',
};

chrome.commands.onCommand.addListener(async (cmd, tab) => {
  tab = tab || (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
  try {
    if (COMMANDS[cmd]) await run(COMMANDS[cmd], tab);
  } catch (e) {
    await toast(tab && tab.id, String(e.message || e), false);
  }
});

// ---------- messages from the content script and the popup ----------
chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  (async () => {
    const tab = sender.tab;
    switch (msg.type) {
      case 'ping': {
        const base = await findApi();
        if (!base) return { ok: false };
        const checkUrl = msg.url && /^https?:/.test(msg.url) ? api(`/items?url=${encodeURIComponent(msg.url)}`).catch(() => ({ items: [] })) : Promise.resolve({ items: [] });
        const [ping, folders, tags, found] = await Promise.all([api('/ping'), loadFolders(), api('/tags'), checkUrl]);
        buildMenus();
        return { ok: true, ping, folders, tags, existing: (found && found.items) || [], settings: await settings() };
      }
      case 'folders':
        return folderCache.length ? folderCache : loadFolders();
      case 'preview': {
        // The popup's picture of the page; kept for a quick "Save page" right after.
        const t = await chrome.tabs.get(msg.tabId);
        if (!/^https?:/.test(t.url || '')) return null;
        const data = await captureTab(t, 'jpeg', 90);
        lastShot = { tabId: t.id, url: t.url, data, at: Date.now() };
        return thumbOf(data, 720);
      }
      case 'quick-save': {
        // hover button, Alt+right-click and the drag dock
        const extra = msg.folder ? { folders: [msg.folder] } : {};
        if (msg.mediaType === 'video') return saveVideo({ srcUrl: msg.srcUrl, pageUrl: msg.pageUrl, title: msg.title, tabId: tab.id, tab, rect: msg.rect, extra });
        if (msg.mediaType === 'link') return saveBookmark(msg.srcUrl, tab, { ...extra, title: msg.title });
        return saveImage({ srcUrl: msg.srcUrl, pageUrl: msg.pageUrl, title: msg.title, tabId: tab.id, extra });
      }
      case 'region-selected': {
        const { pendingRegion } = await chrome.storage.session.get('pendingRegion');
        const extra = (pendingRegion && pendingRegion.extra) || {};
        await chrome.storage.session.remove('pendingRegion');
        await sleep(80); // let the overlay disappear
        const data = await cropDataUrl(await captureTab(tab), msg.rect, msg.rect.dpr || 1);
        return saveScreenshot(tab, data, extra, 'capture');
      }
      case 'batch-save':
        return batchSave(tab, msg.items, msg.folder ? { folders: [msg.folder] } : {});
      case 'popup-run': {
        const t = await chrome.tabs.get(msg.tabId);
        return run(msg.mode, t, {}, msg.extra || {});
      }
    }
    return null;
  })()
    .then((r) => sendResponse({ ok: true, result: r }))
    .catch((e) => sendResponse({ ok: false, error: String(e.message || e) }));
  return true;
});
