// Kept extension service worker. It talks to the Kept desktop app's local API on
// 127.0.0.1 (ports 47821-47825) and does the work the page itself cannot: fetching
// media with the page's cookies, taking screenshots and stitching full-page captures.
// Chrome, Edge and Opera run this as a service worker, which loads quality.js itself; Firefox
// runs it as a background page, and its manifest lists quality.js first.
if (typeof importScripts === 'function' && !globalThis.KEPT_QUALITY) importScripts('quality.js');
const { betterImageUrls, betterVideoUrls } = globalThis.KEPT_QUALITY;
const PORTS = [47821, 47822, 47823, 47824, 47825];
let apiBase = null;

async function findApi() {
  checkForNewVersion();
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

async function fetchAsData(url, referrer, { imageOnly = false } = {}) {
  const r = await fetch(url, { referrer: referrer || undefined, credentials: 'include' });
  if (!r.ok) throw new Error('fetch ' + r.status);
  const blob = await r.blob();
  if (blob.size > 200 * 1024 * 1024) throw new Error('too large');
  // A guessed URL must really be a picture: some CDNs answer a bad one with an HTML page.
  if (imageOnly && !/^image\//i.test(blob.type)) throw new Error('not an image');
  return { data: await blobToDataUrl(blob), mime: blob.type };
}

// The best version of an image: the full-size one where the site's CDN has it (quality.js),
// else what the page showed.
async function bestImage(srcUrl, pageUrl) {
  const tries = betterImageUrls(srcUrl);
  for (const [i, url] of tries.entries()) {
    try {
      const got = await fetchAsData(url, pageUrl, { imageOnly: i < tries.length - 1 });
      return { ...got, url };
    } catch {}
  }
  return null;
}

// A video file that exists, checked without downloading it.
async function exists(url, referrer) {
  const ok = (r) => r.ok && /^(video\/|application\/octet-stream|binary\/)/i.test(r.headers.get('content-type') || 'video/');
  try {
    const r = await fetch(url, { method: 'HEAD', referrer: referrer || undefined, credentials: 'include' });
    if (r.status !== 405 && r.status !== 403) return ok(r);
  } catch {}
  try {
    const r = await fetch(url, { headers: { Range: 'bytes=0-0' }, referrer: referrer || undefined, credentials: 'include' });
    r.body && r.body.cancel();
    return ok(r) || r.status === 206;
  } catch {
    return false;
  }
}

// The full video when the page only had its preview loop or a small rendition.
async function bestVideo(srcUrl, pageUrl) {
  for (const url of betterVideoUrls(srcUrl)) if (await exists(url, pageUrl)) return url;
  return srcUrl;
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
  await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ['glyphs.js', 'resolve.js', 'content.js'] });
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

// Screenshot pixels per CSS pixel. The page's devicePixelRatio already includes zoom; the
// bitmap's own size can't be trusted alone, as it may carry scrollbars or window edges.
function captureScale(bmp, m) {
  const dpr = m.dpr || 1;
  return bmp.height >= m.viewH * dpr * 0.98 ? dpr : bmp.height / m.viewH;
}

async function bitmapOf(dataUrl) {
  return createImageBitmap(await (await fetch(dataUrl)).blob());
}

// Cuts the area chosen in the page out of a capture of the visible tab. `rect` is in CSS
// pixels of the layout viewport; a pinch zoom (`rect.vv`) maps it onto the visual one.
async function cropDataUrl(dataUrl, rect) {
  const bmp = await bitmapOf(dataUrl);
  try {
    const scale = rect.viewH ? captureScale(bmp, rect) : rect.dpr || 1;
    const vv = rect.vv || { x: 0, y: 0, scale: 1 };
    const px = (v, o) => ((v - o) * vv.scale) * scale;
    // Each edge is clamped on its own, so an area running off the window doesn't shift.
    const sx = Math.max(0, Math.min(bmp.width, Math.round(px(rect.x, vv.x))));
    const sy = Math.max(0, Math.min(bmp.height, Math.round(px(rect.y, vv.y))));
    const ex = Math.max(0, Math.min(bmp.width, Math.round(px(rect.x + rect.w, vv.x))));
    const ey = Math.max(0, Math.min(bmp.height, Math.round(px(rect.y + rect.h, vv.y))));
    const sw = ex - sx;
    const sh = ey - sy;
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
    const best = await bestImage(srcUrl, pageUrl);
    if (best) body = { ...body, srcUrl: best.url, data: best.data, mime: best.mime, filename: filenameFrom(best.url) };
    // Otherwise the app downloads it (it sends a Referer, which many CDNs require).
  }
  const r = await save(body);
  if (tabId != null) {
    const thumb = srcUrl.length < 200000 ? srcUrl : '';
    const title = r.reused ? `Already in ${await whereTo(extra)}` : `Saved to ${await whereTo(extra)}`;
    await toast(tabId, title, true, { sub: itemName(r), thumb });
  }
  return r;
}

// The site's cookies, for yt-dlp to see what the user sees signed in. Read only when a video is
// saved, sent only to Kept on this PC, and deleted after the download.
async function cookiesFor(url) {
  try {
    return (await chrome.cookies.getAll({ url })).map((c) => ({ domain: c.domain, path: c.path, secure: c.secure, hostOnly: c.hostOnly, expirationDate: c.expirationDate, name: c.name, value: c.value }));
  } catch {
    return [];
  }
}

// A video with no file of its own (it streams: X, YouTube, Instagram…): Kept downloads it from
// its page with yt-dlp, in the background. The frame goes along in case the site can't be read.
async function savePageVideo({ page, title, tabId, frame, index, extra = {} }) {
  extra = await withFolder(extra);
  // The name: X's post text (yt-dlp's X titles lead with the account's name); elsewhere the
  // clean title yt-dlp reads, rather than the tab's "… - YouTube".
  const onX = /^https:\/\/([^/]+\.)?(x|twitter)\.com\//.test(page);
  const r = await save({ kind: 'video', page: true, url: page, pageUrl: page, title: onX ? title : undefined, frame: frame || undefined, index: index || undefined, cookies: await cookiesFor(page), ...extra });
  await toast(tabId, `Downloading into ${await whereTo(extra)}`, true, { sub: `Video · ${title || 'it appears in Kept when it’s done'}`, thumb: frame && frame.length < 200000 ? frame : '' });
  return r;
}

async function saveVideo({ srcUrl, pageUrl, title, tabId, tab, rect, frame, thumb, videoPage, videoIndex, extra = {} }) {
  extra = await withFolder(extra);
  if (srcUrl && /^https?:/.test(srcUrl)) {
    await toast(tabId, 'Downloading video…', true, { sub: title || '', busy: true });
    srcUrl = await bestVideo(srcUrl, pageUrl);
    const r = await save({ kind: 'video', srcUrl, pageUrl, title, ...extra });
    const t = thumb && /^https?:|^data:/.test(thumb) && thumb.length < 200000 ? thumb : '';
    // Kept downloads the video in the background and adds it when the whole file is in.
    if (r.pending) await toast(tabId, `Downloading into ${await whereTo(extra)}`, true, { sub: `Video · ${title || 'it appears in Kept when it’s done'}`, thumb: t });
    else await toast(tabId, r.reused ? `Already in ${await whereTo(extra)}` : `Saved to ${await whereTo(extra)}`, true, { sub: `Video · ${itemName(r)}`, thumb: t });
    return r;
  }
  // Streaming videos (blob: or MSE sources) have no file: yt-dlp gets them from their page.
  // The frame on screen goes along, kept with a link if the site can't be downloaded.
  let screenshot = frame || '';
  if (!screenshot && tab) {
    try {
      const shot = await captureTab(tab);
      screenshot = rect ? await cropDataUrl(shot, rect, rect.dpr || 1) : shot;
    } catch {}
  }
  if (videoPage || pageUrl) return savePageVideo({ page: videoPage || pageUrl, title, tabId, frame: screenshot, index: videoIndex, extra });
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
  await tell(tab.id, { type: 'kept-region', folder: (extra.folders && extra.folders[0]) || '' });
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
          scale = captureScale(bmp, m);
          total = Math.min(m.height, Math.floor(MAX_PX / scale));
          canvas = new OffscreenCanvas(Math.round(m.width * scale), Math.round(total * scale));
          ctx = canvas.getContext('2d');
        }
        const realY = at ? at.y : y;
        const viewH = bmp.height / scale;
        const keep = Math.min(viewH, total - realY);
        if (keep > 0) {
          const h = Math.round(keep * scale);
          ctx.drawImage(bmp, 0, 0, canvas.width, h, 0, Math.round(realY * scale), canvas.width, h);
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

// Screenshot one element the page picked (content.js keeps it), stitching bands when it's
// taller than the window. Sticky headers are hidden after the first band so they don't repeat.
async function captureElement(tab, extra = {}) {
  const m = await tell(tab.id, { type: 'kept-el-begin' });
  if (!m) throw new Error('That element is gone. Try again.');
  const MAX_PX = 20000;
  let canvas = null;
  let ctx = null;
  let scale = 1;
  let height = m.h;
  let left = 0;
  let drawn = 0;
  try {
    let offset = 0;
    let prevY = null;
    for (let guard = 0; guard < 120; guard++) {
      const r = await tell(tab.id, { type: 'kept-el-scroll', offset, hideSticky: guard > 0 });
      if (!r) throw new Error('This page cannot be captured');
      await sleep(guard ? 140 : 60);
      const bmp = await bitmapOf(await captureTab(tab));
      try {
        if (!canvas) {
          scale = captureScale(bmp, m);
          height = Math.min(m.h, Math.floor(MAX_PX / scale));
          left = Math.max(0, r.x);
          const width = Math.min(m.viewW, r.x + r.w) - left;
          if (width < 4) throw new Error('That element is off screen');
          canvas = new OffscreenCanvas(Math.round(width * scale), Math.max(1, Math.round(height * scale)));
          ctx = canvas.getContext('2d');
        }
        // The part of the element on screen, in the element's own coordinates.
        // A capture can be a few pixels shorter than the page's idea of the window (zoom,
        // scrollbars), so the bitmap itself says how far down is really there.
        const vb = Math.min(r.vb, bmp.height / scale);
        const from = Math.max(0, r.vt - r.y);
        const to = Math.min(height, vb - r.y);
        if (to > from) {
          const sx = Math.round(left * scale);
          const sy = Math.round((r.y + from) * scale);
          const sh = Math.min(bmp.height - sy, Math.round((to - from) * scale));
          if (sh > 0) ctx.drawImage(bmp, sx, sy, canvas.width, sh, 0, Math.round(from * scale), canvas.width, sh);
          drawn = Math.max(drawn, to);
        }
        if (to >= height) break;
        // Stop where the page won't scroll any further rather than repeat the same band.
        if (to <= offset || (prevY !== null && Math.abs(r.y - prevY) < 1)) break;
        prevY = r.y;
        offset = to;
      } finally {
        bmp.close();
      }
    }
  } finally {
    await tell(tab.id, { type: 'kept-el-end' });
  }
  if (!drawn) throw new Error('That element is off screen');
  // When the page ran out of scroll before the element did, keep only what was captured.
  if (drawn < height - 1) {
    const h = Math.round(drawn * scale);
    const c = new OffscreenCanvas(canvas.width, h);
    c.getContext('2d').drawImage(canvas, 0, 0, canvas.width, h, 0, 0, canvas.width, h);
    canvas = c;
  }
  const data = await blobToDataUrl(await canvas.convertToBlob({ type: 'image/png' }));
  return saveScreenshot(tab, data, extra, 'element');
}

async function startPick(tab, extra = {}) {
  await ensureContent(tab);
  await tell(tab.id, { type: 'kept-pick', folder: (extra.folders && extra.folders[0]) || '' });
}

// Whatever the right-click landed on: the media under it (seen through links and overlays),
// else the link, else the page.
async function saveSmart(tab, info, extra = {}) {
  const t = await tell(tab.id, { type: 'kept-resolve-last' });
  if (t && t.mediaType === 'video') return saveVideo({ ...t, tabId: tab.id, tab, extra });
  if (t && t.mediaType === 'image' && t.srcUrl) return saveImage({ srcUrl: t.srcUrl, pageUrl: t.pageUrl, title: t.title, tabId: tab.id, extra });
  if (info.srcUrl && info.mediaType === 'image') return saveImage({ srcUrl: info.srcUrl, pageUrl: info.pageUrl || tab.url, title: tab.title, tabId: tab.id, extra });
  if (info.srcUrl && info.mediaType === 'video') return saveVideo({ srcUrl: info.srcUrl, pageUrl: info.pageUrl || tab.url, title: tab.title, tabId: tab.id, tab, extra });
  if (info.linkUrl) return saveBookmark(info.linkUrl, tab, extra);
  if (info.selectionText) return saveNote(info.selectionText, tab, extra);
  return savePage(tab, extra);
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
        if (it.kind === 'video') await save({ kind: 'video', srcUrl: await bestVideo(it.src, tab.url), pageUrl: tab.url, title: it.alt || tab.title, ...extra });
        else await saveImage({ srcUrl: it.src, pageUrl: tab.url, title: it.alt || tab.title, tabId: null, extra });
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
  if (failed) await toast(tab.id, `Saved ${ok} of ${ok + failed}`, false, { sub: `${failed} couldn’t be downloaded` });
  else await toast(tab.id, `Saved to ${where}`, true, { sub: `${ok} item${ok === 1 ? '' : 's'}`, thumb: items[0] && items[0].thumb && items[0].thumb.length < 200000 ? items[0].thumb : '' });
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
  const media = ['page', 'image', 'video', 'audio', 'link', 'frame'];
  const add = (id, title, contexts, parentId) => chrome.contextMenus.create({ id, title, contexts, ...(parentId ? { parentId } : {}) });
  // One smart item: the image or video under the pointer, even under a link or overlay.
  add('smart', 'Save to Kept', media);
  if (folders.length) {
    add('smart|to', 'Save to collection', media);
    for (const f of folders) add(`smart|${f.id}`, f.path || f.name, media, 'smart|to');
  }
  add('link', 'Save link as bookmark', ['link']);
  add('page', 'Save page', ['page']);
  add('pagevideo', 'Download video from this page', ['page', 'video']);
  add('selection', 'Save selection as a note', ['selection']);
  if (folders.length) {
    add('selection|to', 'Save selection to collection', ['selection']);
    for (const f of folders) add(`selection|${f.id}`, f.path || f.name, ['selection'], 'selection|to');
  }
  chrome.contextMenus.create({ id: 'sep1', type: 'separator', contexts: media });
  add('pick', 'Pick an element to save…', media);
  add('region', 'Capture area…', media);
  add('visible', 'Capture visible part', media);
  add('full', 'Capture full page', media);
  chrome.contextMenus.create({ id: 'sep2', type: 'separator', contexts: media });
  add('batch', 'Save images and videos on this page…', media);
}

chrome.runtime.onInstalled.addListener((details) => {
  buildMenus();
  // Tabs that were open before this version loaded get its content script now, instead of
  // after a refresh; the old copy in them steps aside (content.js).
  if (details.reason === 'install' || details.reason === 'update') injectOpenTabs();
});
chrome.runtime.onStartup.addListener(() => {
  buildMenus();
  checkForNewVersion();
});

async function injectOpenTabs() {
  let tabs = [];
  try {
    tabs = await chrome.tabs.query({ url: ['http://*/*', 'https://*/*'] });
  } catch {}
  for (const t of tabs) {
    chrome.scripting.executeScript({ target: { tabId: t.id }, files: ['glyphs.js', 'resolve.js', 'content.js'] }).catch(() => {});
  }
}

// ---------- reloading itself after an update ----------
// Kept's installer and updater replace this folder's files, but Chrome keeps running the
// version it loaded until the extension is reloaded. Chrome reads an unpacked extension's
// files from disk, so a newer manifest there means an update landed: wait for the copy to
// finish, check again, then reload into it.
let reloading = false;
async function diskVersion() {
  try {
    const r = await fetch(chrome.runtime.getURL('manifest.json') + '?t=' + Date.now(), { cache: 'no-store' });
    return (await r.json()).version || null;
  } catch {
    return null; // mid-copy, or packed: nothing to do
  }
}
async function checkForNewVersion() {
  if (reloading) return;
  const running = chrome.runtime.getManifest().version;
  const first = await diskVersion();
  if (!first || first === running) return;
  reloading = true;
  await sleep(4000);
  const settled = await diskVersion();
  if (settled && settled === first && settled !== running) chrome.runtime.reload();
  else reloading = false;
}
chrome.alarms.create('kept-version', { periodInMinutes: 10 });
chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === 'kept-version') checkForNewVersion();
});
checkForNewVersion();

async function run(kind, tab, info = {}, extra = {}) {
  if (kind === 'smart') return saveSmart(tab, info, extra);
  if (kind === 'pick') return startPick(tab, extra);
  if (kind === 'image') return saveImage({ srcUrl: info.srcUrl, pageUrl: info.pageUrl || tab.url, title: tab.title, tabId: tab.id, extra });
  if (kind === 'video') {
    const rect = await tell(tab.id, { type: 'kept-last-target' });
    return saveVideo({ srcUrl: info.srcUrl, pageUrl: info.pageUrl || tab.url, title: tab.title, tabId: tab.id, tab, rect, extra });
  }
  if (kind === 'link') return saveBookmark(info.linkUrl, tab, extra);
  if (kind === 'selection') return saveNote(info.selectionText || '', tab, extra);
  if (kind === 'page') return savePage(tab, extra);
  if (kind === 'pagevideo') return savePageVideo({ page: tab.url, title: tab.title, tabId: tab.id, extra });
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
  'pick-element': 'pick',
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
        if (msg.mediaType === 'video') return saveVideo({ ...msg, tabId: tab.id, tab, extra });
        if (msg.mediaType === 'link') return saveBookmark(msg.srcUrl, tab, { ...extra, title: msg.title });
        return saveImage({ srcUrl: msg.srcUrl, pageUrl: msg.pageUrl, title: msg.title, tabId: tab.id, extra });
      }
      case 'region-selected': {
        const { pendingRegion } = await chrome.storage.session.get('pendingRegion');
        // Only this tab's request carries its options: another tab may have started one since.
        const mine = pendingRegion && pendingRegion.tabId === tab.id;
        const base = (mine && pendingRegion.extra) || {};
        if (mine) await chrome.storage.session.remove('pendingRegion');
        // The collection picked in the area tool wins; Inbox there means no collection.
        const { folders: _f, ...rest } = base;
        const extra = msg.folder ? { ...rest, folders: [msg.folder] } : rest;
        const data = await cropDataUrl(await captureTab(tab), msg.rect);
        return saveScreenshot(tab, data, extra, 'capture');
      }
      case 'element-capture':
        return captureElement(tab, { ...(msg.folder ? { folders: [msg.folder] } : {}), title: msg.title });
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
