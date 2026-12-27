// What is worth saving at a point on the page. Shared by the hover button, right-click,
// Alt+right-click, the drag dock, the element picker and the batch picker.
//
// Pages rarely put an <img> or <video> directly under the pointer: cards are wrapped in
// links and overlays, videos get their file only on hover, images load lazily, and the
// best version of a video is often listed in the page's data rather than on the element.
// This looks through all of that and returns the original file when there is one.
(() => {
  if (globalThis.KEPT_RESOLVE) return;

  const VIDEO_EXT = /\.(mp4|webm|mov|m4v|ogv)(?:[?#]|$)/i;
  const WEAK = /(?:^|[\/_.-])(hover|preview|teaser|thumb|thumbnail|small|low|mobile|tiny|sd)(?=[\/_.-]|$)/i;
  const abs = (u) => {
    try {
      return new URL(u, location.href).href;
    } catch {
      return '';
    }
  };
  const isHttp = (u) => /^https?:/i.test(u || '');

  // ---------- images ----------
  function bestFromSrcset(srcset) {
    if (!srcset) return '';
    let best = '';
    let score = -1;
    // Commas can appear inside URLs (Cloudinary, Imgix), so split only before a new URL.
    for (const part of srcset.trim().split(/,(?=\s*(?:https?:|\/|\.|data:|[\w-]+\/))/)) {
      const [url, desc = '1x'] = part.trim().split(/\s+/);
      if (!url) continue;
      const s = desc.endsWith('w') ? parseFloat(desc) || 1 : desc.endsWith('x') ? (parseFloat(desc) || 1) * 1000 : 1;
      if (s > score) {
        score = s;
        best = url;
      }
    }
    return best ? abs(best) : '';
  }
  const LAZY = ['data-src', 'data-original', 'data-lazy-src', 'data-full', 'data-hires', 'data-hi-res', 'data-large', 'data-zoom-src', 'data-image'];
  function imgSrc(img) {
    const pic = img.parentElement && img.parentElement.tagName === 'PICTURE' ? img.parentElement : null;
    if (pic) {
      for (const s of pic.querySelectorAll('source')) {
        const u = bestFromSrcset(s.getAttribute('srcset') || s.getAttribute('data-srcset'));
        if (u) return u;
      }
    }
    const set = bestFromSrcset(img.getAttribute('srcset')) || bestFromSrcset(img.getAttribute('data-srcset'));
    if (set) return set;
    for (const a of LAZY) {
      const v = img.getAttribute(a);
      if (v && !v.startsWith('data:')) return abs(v);
    }
    return img.currentSrc || img.src || '';
  }
  // The last url() in a background, which for image-set() is the sharpest.
  function bgSrc(el) {
    let bg = '';
    try {
      bg = getComputedStyle(el).backgroundImage;
    } catch {
      return '';
    }
    if (!bg || bg === 'none' || !bg.includes('url(')) return '';
    const urls = [...bg.matchAll(/url\(\s*["']?([^"')]+)["']?\s*\)/g)].map((m) => m[1]);
    const u = urls.length ? urls[urls.length - 1] : '';
    return u && !u.startsWith('data:image/svg') ? abs(u) : '';
  }

  // ---------- X (Twitter) ----------
  const onX = () => /(^|\.)(x|twitter)\.com$/.test(location.hostname);
  // The post an element is in. X's docked player keeps a video playing in a corner once its
  // post scrolls away, outside every post, so a docked video is matched to the post showing
  // the same media: its id is in the poster's address (…/amplify_video_thumb/<id>/…).
  const X_MEDIA = /\/(?:ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb|tweet_video)\/(\d+)/;
  function xArticle(el) {
    const art = el && el.closest && el.closest('article');
    if (art || !el || el.tagName !== 'VIDEO') return art || null;
    const m = X_MEDIA.exec(el.poster || '') || X_MEDIA.exec(el.currentSrc || el.src || '');
    if (!m) return null;
    for (const a of document.querySelectorAll('article')) {
      for (const e of a.querySelectorAll('video[poster], img[src]')) {
        if ((e.getAttribute('poster') || e.getAttribute('src') || '').includes(`/${m[1]}/`)) return a;
      }
    }
    return null;
  }
  // The post a video or picture belongs to, and its text, for the saved item's link and name.
  function xPost(el) {
    const art = xArticle(el);
    if (!art) return null;
    const link = [...art.querySelectorAll('a[href*="/status/"]')].find((a) => a.querySelector('time')) || art.querySelector('a[href*="/status/"]');
    const text = (art.querySelector('[data-testid="tweetText"]') || {}).textContent || '';
    return { url: link ? link.href.replace(/\/(photo|video|analytics)\/\d+$/, '') : '', text: text.trim() };
  }

  // ---------- videos ----------
  let pageUrls = null;
  let pageAt = 0;
  // The page as the server sent it. Frameworks often delete their data scripts once the page
  // is running, and those list every rendition of every video; the original HTML still does.
  let served = '';
  let servedFor = '';
  let servedP = null;
  function warm() {
    if (servedFor === location.href && servedP) return servedP;
    servedFor = location.href;
    servedP = fetch(location.href, { credentials: 'include' })
      .then((r) => (r.ok && /html/i.test(r.headers.get('content-type') || '') ? r.text() : ''))
      .catch(() => '')
      .then((t) => {
        served = t.length > 8e6 ? t.slice(0, 8e6) : t;
        pageUrls = null;
      });
    return servedP;
  }
  // Every video file the page mentions: in its markup, its inline data (Next.js, Nuxt and
  // friends ship the full list of renditions there) and what it has already downloaded.
  function pageVideoUrls() {
    if (pageUrls && Date.now() - pageAt < 4000) return pageUrls;
    const set = new Set();
    let html = '';
    try {
      html = (document.documentElement.innerHTML + (servedFor === location.href ? served : '')).replace(/\\u002F/gi, '/').replace(/\\\//g, '/').replace(/&amp;/g, '&');
    } catch {}
    for (const m of html.matchAll(/https?:\/\/[^\s"'<>()\\]+?\.(?:mp4|webm|mov|m4v)(?:\?[^\s"'<>()\\]*)?/gi)) set.add(m[0]);
    for (const m of html.matchAll(/["'(](\/[^\s"'<>()\\]+?\.(?:mp4|webm|mov|m4v)(?:\?[^\s"'<>()\\]*)?)["')]/gi)) set.add(abs(m[1]));
    try {
      for (const e of performance.getEntriesByType('resource')) if (isHttp(e.name) && VIDEO_EXT.test(e.name)) set.add(e.name);
    } catch {}
    pageUrls = [...set].filter(Boolean);
    pageAt = Date.now();
    return pageUrls;
  }
  function parts(u) {
    try {
      const x = new URL(u);
      const p = x.pathname.split('/').filter(Boolean);
      const file = decodeURIComponent(p.pop() || '');
      return { dir: [x.host, ...p], stem: file.replace(/\.[^.]+$/, '').toLowerCase() };
    } catch {
      return { dir: [], stem: '' };
    }
  }
  const shared = (a, b) => {
    let n = 0;
    while (n < a.length && n < b.length && a[n] === b[n]) n++;
    return n;
  };
  // Strip size and role words so "clip-poster.jpg" and "clip_1080p.mp4" share "clip".
  const core = (stem) => stem.replace(/[_.-]?(poster|thumb|thumbnail|cover|preview|still|\d{3,4}p?|\d{3,4}x\d{3,4}|@\dx)$/g, '');

  // Files on the page that belong with these hints (a poster, a hover clip): the same name,
  // or the same folder when that folder is this item's own (others on the page differ).
  function related(hints, all) {
    const out = new Set();
    const hp = hints.filter(isHttp).map(parts);
    if (!hp.length || !all.length) return out;
    const cp = all.map((u) => [u, parts(u)]);
    for (const h of hp) {
      const hc = core(h.stem);
      if (hc.length >= 4) for (const [u, p] of cp) if (core(p.stem) === hc && p.dir[0] === h.dir[0]) out.add(u);
      let best = 0;
      const scores = cp.map(([u, p]) => [u, shared(h.dir, p.dir)]);
      for (const [, s] of scores) best = Math.max(best, s);
      if (best < 3) continue; // the host plus two folders at least
      const group = scores.filter(([, s]) => s === best);
      // Either the folder is this item's own (other videos on the page live elsewhere), or
      // the hint sits in it with a handful of siblings: one item's renditions.
      const distinct = group.length < scores.length || scores.length === 1 || (best === h.dir.length && group.length <= 6);
      if (distinct && group.length <= 12) for (const [u] of group) out.add(u);
    }
    return out;
  }
  // How good a rendition looks from its name: 1440p over 720p, and never the hover loop
  // when a real one exists.
  function quality(u) {
    let name = '';
    let q = null;
    try {
      const x = new URL(u);
      name = decodeURIComponent(x.pathname).toLowerCase();
      for (const k of ['height', 'h', 'quality', 'res', 'resolution']) {
        const v = parseInt(x.searchParams.get(k), 10);
        if (v >= 144 && v <= 4320) q = v;
      }
    } catch {
      return 0;
    }
    const p = /(\d{3,4})p(?![a-z])/.exec(name);
    const wh = /(\d{3,4})x(\d{3,4})/.exec(name);
    if (p) q = +p[1];
    else if (wh) q = Math.min(+wh[1], +wh[2]);
    else if (/\b(4k|uhd)\b/.test(name)) q = 2160;
    else if (/(^|[\/_.-])(source|original|master|full|hd)([\/_.-]|$)/.test(name)) q = 1080;
    if (q == null) q = 700; // unnamed: most likely the one file there is
    if (WEAK.test(name)) q = Math.min(q, 200);
    if (q > 2160) q = 2160 - (q - 2160) / 100; // 8K masters are rarely what anyone wants
    return q;
  }
  function attrVideos(el) {
    const out = [];
    if (!el || !el.attributes) return out;
    for (const a of el.attributes) {
      const v = a.value || '';
      if (a.name === 'poster') continue;
      if (VIDEO_EXT.test(v) && !/\s/.test(v.trim())) out.push(abs(v.trim()));
    }
    return out;
  }
  // The best downloadable file for a <video>, or '' when it only streams (blob:, HLS).
  function videoSrc(v, card) {
    const direct = [v.currentSrc, v.src, ...[...v.querySelectorAll('source')].map((s) => s.src), ...attrVideos(v), ...[...v.querySelectorAll('source')].flatMap(attrVideos)].filter(isHttp);
    const hints = [...direct, v.poster];
    if (card) for (const img of card.querySelectorAll('img')) hints.push(imgSrc(img));
    let cands = new Set(direct);
    for (const u of related(hints.filter(Boolean), pageVideoUrls())) cands.add(u);
    cands = [...cands].filter((u) => isHttp(u) && !/\.m3u8|\.mpd/i.test(u));
    if (!cands.length) return { src: '', q: 0 };
    cands.sort((a, b) => quality(b) - quality(a));
    return { src: cands[0], q: quality(cands[0]) };
  }

  // ---------- elements ----------
  const host = () => document.querySelector('kept-ui');
  const rectOf = (el) => el.getBoundingClientRect();
  const area = (r) => Math.max(0, r.width) * Math.max(0, r.height);
  function overlap(a, b) {
    const w = Math.min(a.right, b.right) - Math.max(a.left, b.left);
    const h = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
    if (w <= 0 || h <= 0) return 0;
    return (w * h) / Math.max(1, Math.min(area(a), area(b)));
  }
  // The card around a point: the nearest link, article or figure that isn't the whole page.
  function cardOf(n) {
    const vp = innerWidth * innerHeight;
    for (let e = n, i = 0; e && e !== document.body && i < 10; e = e.parentElement, i++) {
      if (!e.matches) continue;
      if (e.matches('a[href], article, figure, li, [role="link"], [role="article"], [role="listitem"]') && area(rectOf(e)) < vp * 0.7) return e;
    }
    return n && n.parentElement && n.parentElement !== document.body ? n.parentElement : null;
  }
  function svgRoot(n) {
    let s = n.closest && n.closest('svg');
    while (s && s.ownerSVGElement) s = s.ownerSVGElement;
    return s;
  }

  // One element as a saveable thing, or null.
  function describe(el, card) {
    if (!el || el.nodeType !== 1) return null;
    const t = el.tagName;
    if (t === 'VIDEO') {
      const { src, q } = videoSrc(el, card || cardOf(el));
      const w = el.videoWidth || +el.getAttribute('width') || 0;
      const h = el.videoHeight || +el.getAttribute('height') || 0;
      return { kind: 'video', el, src, w, h, q, poster: el.poster || '' };
    }
    if (t === 'IMG') {
      const src = imgSrc(el);
      return src ? { kind: 'image', el, src, w: el.naturalWidth, h: el.naturalHeight } : null;
    }
    if (t === 'PICTURE') {
      const img = el.querySelector('img');
      return img ? describe(img, card) : null;
    }
    if (t === 'CANVAS') return { kind: 'canvas', el, w: el.width, h: el.height };
    if (t === 'svg' || t === 'SVG') return { kind: 'svg', el, w: Math.round(rectOf(el).width), h: Math.round(rectOf(el).height) };
    if (t === 'image' && el.ownerSVGElement) {
      const href = el.getAttribute('href') || el.getAttribute('xlink:href');
      return href ? { kind: 'image', el, src: abs(href), w: 0, h: 0 } : null;
    }
    const bg = bgSrc(el);
    if (bg) return { kind: 'image', el, src: bg, w: 0, h: 0 };
    return null;
  }

  const bigEnough = (el, min) => {
    const r = rectOf(el);
    return r.width >= min && r.height >= min;
  };

  // The thing to save at (x, y): looks through overlays and into the card under the
  // pointer, and prefers a card's video over its poster image.
  function at(x, y, { min = 40 } = {}) {
    const ui = host();
    let stack = [];
    try {
      stack = document.elementsFromPoint(x, y).filter((n) => n !== ui && n !== document.documentElement && n !== document.body);
    } catch {
      return null;
    }
    if (!stack.length) return null;
    const found = [];
    const seen = new Set();
    const consider = (n, card) => {
      if (seen.has(n)) return;
      seen.add(n);
      // Any shape inside an inline SVG stands for the whole drawing.
      const target = n instanceof SVGElement && n.tagName !== 'image' ? svgRoot(n) : n;
      if (!target || (target !== n && seen.has(target))) return;
      seen.add(target);
      if (!bigEnough(target, min)) return;
      const d = describe(target, card);
      if (d) found.push(d);
    };
    for (const n of stack.slice(0, 24)) consider(n);
    // Media that ignores the pointer (pointer-events: none) never shows up in the stack.
    const card = cardOf(stack[0]);
    if (card) {
      for (const n of card.querySelectorAll('video, img, picture, canvas, svg')) {
        if (n.ownerSVGElement) continue;
        const r = rectOf(n);
        if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) consider(n, card);
      }
    }
    if (!found.length) return null;
    const top = found[0];
    // A video playing over (or under) the same picture is the real thing, if it can be had.
    const video = found.find((d) => d.kind === 'video' && d.src && overlap(rectOf(d.el), rectOf(top.el)) > 0.6);
    if (video) return video;
    if (top.kind === 'video' && !top.src) {
      const img = found.find((d) => d.kind === 'image' && overlap(rectOf(d.el), rectOf(top.el)) > 0.6);
      // A streaming video can't be downloaded; keep its frame unless it hasn't started,
      // in which case its poster image is what's on screen.
      if (img && top.el.readyState < 2) return img;
    }
    return top;
  }

  // ---------- turning a target into a save request ----------
  function svgData(el) {
    const c = el.cloneNode(true);
    const r = rectOf(el);
    c.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
    if (!c.getAttribute('width')) c.setAttribute('width', String(Math.round(r.width)));
    if (!c.getAttribute('height')) c.setAttribute('height', String(Math.round(r.height)));
    try {
      const cs = getComputedStyle(el);
      c.style.color = cs.color; // icons drawn in currentColor keep their colour
    } catch {}
    // Pull in <symbol>s that <use> points at elsewhere in the page (icon sprites).
    const ids = new Set([...c.querySelectorAll('use')].map((u) => (u.getAttribute('href') || u.getAttribute('xlink:href') || '').replace(/^#/, '')).filter(Boolean));
    if (ids.size) {
      const defs = document.createElementNS('http://www.w3.org/2000/svg', 'defs');
      for (const id of ids) {
        const s = document.getElementById(id);
        if (s && !c.querySelector(`#${CSS.escape(id)}`)) defs.appendChild(s.cloneNode(true));
      }
      if (defs.childNodes.length) c.insertBefore(defs, c.firstChild);
    }
    const xml = new XMLSerializer().serializeToString(c);
    return 'data:image/svg+xml;base64,' + btoa(unescape(encodeURIComponent(xml)));
  }
  // The frame on screen at full resolution, when the video's origin allows reading it.
  function frameOf(v) {
    try {
      if (!v.videoWidth) return '';
      const c = document.createElement('canvas');
      c.width = v.videoWidth;
      c.height = v.videoHeight;
      c.getContext('2d').drawImage(v, 0, 0);
      return c.toDataURL('image/png');
    } catch {
      return ''; // cross-origin: the service worker crops a screenshot instead
    }
  }
  function label(d) {
    if (!d) return '';
    const dims = d.w && d.h ? ` · ${d.w} × ${d.h}` : '';
    if (d.kind === 'video') return d.src ? `Video${d.q && d.q !== 700 && d.q >= 240 ? ` · ${Math.round(d.q)}p` : dims}` : 'Video frame';
    if (d.kind === 'svg') return `SVG${dims}`;
    if (d.kind === 'canvas') return `Canvas${dims}`;
    if (d.src && /\.gif(?:[?#]|$)/i.test(d.src)) return `GIF${dims}`;
    return `Image${dims}`;
  }
  function titleOf(el) {
    const post = onX() && xPost(el);
    if (post && post.text) return post.text.replace(/\s+/g, ' ').slice(0, 160);
    // A post's own page is titled 'Name on X: "the text" / X'.
    const t = onX() && /^(.+?) on X: [“"]([\s\S]*)[”"] \/ X$/.exec(document.title);
    if (t) return t[2].replace(/\s*https:\/\/t\.co\/\S+/g, '').replace(/\s+/g, ' ').trim().slice(0, 160) || t[1];
    const own = el && (el.getAttribute('alt') || el.getAttribute('title') || el.getAttribute('aria-label'));
    if (own) return own.slice(0, 160);
    const card = el && cardOf(el);
    const labelled = card && card.querySelector('a[aria-label], [role="link"][aria-label]');
    const named = card && (card.getAttribute('aria-label') || card.getAttribute('title') || (labelled && labelled.getAttribute('aria-label')) || (card.querySelector('h1,h2,h3,h4,figcaption,[class*="title"]') || {}).textContent);
    return ((named || document.title || '').trim().replace(/^View post:\s*/i, '')).slice(0, 160);
  }
  function viewRect(el) {
    const r = rectOf(el);
    return { x: r.left, y: r.top, w: r.width, h: r.height, dpr: window.devicePixelRatio || 1, time: el.currentTime || 0 };
  }
  // The message the service worker saves from.
  // The page a streaming video lives on, for yt-dlp: X's post, else the post the card links
  // to (a feed of videos), else this page.
  function videoPage(el) {
    const post = onX() && xPost(el);
    if (post && post.url) return post.url;
    const a = el.closest('a[href]') || (cardOf(el) && cardOf(el).matches('a[href]') ? cardOf(el) : null);
    if (a && /^https?:/.test(a.href) && a.href.split('#')[0] !== location.href.split('#')[0]) return a.href;
    return location.href;
  }
  function request(d) {
    const post = onX() && xPost(d.el);
    const base = { pageUrl: (post && post.url) || location.href, title: titleOf(d.el), rect: viewRect(d.el) };
    if (d.kind === 'video' && !d.src) {
      // A post with several videos: which one (yt-dlp counts them from 1).
      const art = onX() && xArticle(d.el);
      const all = art ? [...art.querySelectorAll('video')] : [];
      const videoIndex = all.length > 1 ? all.indexOf(d.el) + 1 : 0;
      return { ...base, mediaType: 'video', srcUrl: '', videoPage: videoPage(d.el), videoIndex, frame: frameOf(d.el) };
    }
    if (d.kind === 'video') return { ...base, mediaType: 'video', srcUrl: d.src, frame: d.src ? '' : frameOf(d.el), thumb: d.poster };
    if (d.kind === 'svg') return { ...base, mediaType: 'image', srcUrl: svgData(d.el) };
    if (d.kind === 'canvas') {
      let data = '';
      try {
        data = d.el.toDataURL('image/png');
      } catch {}
      return data ? { ...base, mediaType: 'image', srcUrl: data } : { ...base, mediaType: 'element' };
    }
    return { ...base, mediaType: 'image', srcUrl: d.src };
  }

  // Everything on the page worth saving, for the batch picker: images, and videos with a
  // downloadable file (whose poster images are then left out).
  function pageMedia() {
    const out = [];
    const seen = new Set();
    const posters = new Set();
    for (const v of document.querySelectorAll('video')) {
      const r = rectOf(v);
      if (r.width < 60 && r.height < 60) continue;
      const card = cardOf(v);
      const { src, q } = videoSrc(v, card);
      if (!src || seen.has(src)) continue;
      seen.add(src);
      let thumb = v.poster || '';
      if (card) {
        for (const img of card.querySelectorAll('img')) {
          if (overlap(rectOf(img), r) > 0.6) {
            posters.add(img);
            if (!thumb) thumb = imgSrc(img);
          }
        }
      }
      const w = v.videoWidth || +v.getAttribute('width') || Math.round(r.width);
      const h = v.videoHeight || +v.getAttribute('height') || Math.round(r.height);
      out.push({ kind: 'video', src, thumb, w, h, q, alt: titleOf(v) });
    }
    const add = (src, w, h, alt) => {
      if (!src || seen.has(src) || src.startsWith('blob:')) return;
      seen.add(src);
      out.push({ kind: 'image', src, thumb: src, w: Math.round(w), h: Math.round(h), alt: (alt || '').slice(0, 160) });
    };
    for (const img of document.images) if (!posters.has(img)) add(imgSrc(img), img.naturalWidth, img.naturalHeight, img.alt);
    for (const n of document.querySelectorAll('[style*="background"]')) add(bgSrc(n), n.clientWidth, n.clientHeight, n.getAttribute('aria-label'));
    return out;
  }

  globalThis.KEPT_RESOLVE = { onX, warm, at, describe, request, label, pageMedia, imgSrc, cardOf, titleOf, viewRect };
})();
