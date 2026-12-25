// The best version of a file a site serves. Pages show small copies (X serves `name=small`,
// Pinterest `236x`, Dribbble `?resize=400x300`, Next.js `/_next/image?w=640`); the same CDN
// usually has the original a URL away. These are guesses, best first: the service worker keeps
// the first one that really downloads as an image, and falls back to what the page showed.
(() => {
  const SIZE_PARAMS = ['w', 'h', 'width', 'height', 'fit', 'crop', 'resize', 'dpr', 'q', 'quality', 'auto', 'fm', 'scale-down-to', 'max-w', 'max-h', 'compress'];

  function betterImageUrls(src) {
    let u;
    try {
      u = new URL(src);
    } catch {
      return [src];
    }
    if (!/^https?:$/.test(u.protocol)) return [src];
    const out = [];
    const add = (x) => {
      const s = String(x);
      if (s && s !== src && !out.includes(s)) out.push(s);
    };
    const withParam = (k, v) => {
      const c = new URL(u);
      c.searchParams.set(k, v);
      return c;
    };
    const h = u.hostname;
    const path = u.pathname;

    // X / Twitter: ?name=small|medium|large|orig, or the old ":small" suffix.
    if (h === 'pbs.twimg.com' && /^\/(media|ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb)\//.test(path)) {
      add(withParam('name', 'orig'));
      add(withParam('name', '4096x4096'));
      add(withParam('name', 'large'));
      if (/:(thumb|small|medium|large)$/.test(path)) add(u.origin + path.replace(/:(thumb|small|medium|large)$/, ':orig'));
    }
    // Pinterest: /236x/… → /originals/…
    if (h === 'i.pinimg.com' && /^\/\d+x\d*\//.test(path)) {
      add(u.origin + path.replace(/^\/[^/]+\//, '/originals/'));
      add(u.origin + path.replace(/^\/[^/]+\//, '/736x/'));
    }
    // Behance project modules: /max_808/… → /source/…
    if (/(^|\.)behance\.net$/.test(h) && /\/project_modules\/[^/]+\//.test(path)) {
      for (const size of ['source', 'fs', 'max_3840', '2800_opt_1', '1400_opt_1']) add(u.origin + path.replace(/\/project_modules\/[^/]+\//, `/project_modules/${size}/`));
    }
    // Medium: /v2/resize:fit:700/… → /v2/…
    if (h === 'miro.medium.com' && /\/resize:[^/]+\//.test(path)) add(u.origin + path.replace(/\/resize:[^/]+\//, '/'));
    // Next.js / Vercel / Nuxt image optimisers: the original is in ?url=.
    if (/\/(_next|_vercel|_nuxt|_ipx)\/image$/.test(path) || path.endsWith('/_next/image')) {
      const inner = u.searchParams.get('url');
      if (inner) add(new URL(inner, u.origin));
    }
    // Cloudflare image resizing: /cdn-cgi/image/<options>/<source>
    const cf = path.match(/^\/cdn-cgi\/image\/[^/]+\/(.+)$/);
    if (cf) add(new URL(/^https?:/.test(cf[1]) ? cf[1] : '/' + cf[1], u.origin));
    // Cloudinary: drop the transformation segments after /upload/.
    if (/cloudinary/.test(h)) {
      const p = path.replace(/\/upload\/(?:(?:[a-z]{1,3}_[^/]+)\/)+/, '/upload/');
      if (p !== path) add(u.origin + p);
    }
    // WordPress Jetpack (i0.wp.com/…?w=300) and imgix-style query resizing (imgix, Unsplash,
    // Sanity, Contentful, Shopify, Framer, Ghost, Dribbble).
    if ([...u.searchParams.keys()].some((k) => SIZE_PARAMS.includes(k.toLowerCase()))) {
      const c = new URL(u);
      for (const k of [...c.searchParams.keys()]) if (SIZE_PARAMS.includes(k.toLowerCase())) c.searchParams.delete(k);
      add(c);
    }
    // Squarespace ?format=500w
    if (/^\d+w$/.test(u.searchParams.get('format') || '')) add(withParam('format', '2500w'));
    // Size suffixes on the file name: Webflow "-p-500", WordPress "-300x200", Shopify "_400x".
    const bare = path
      .replace(/-p-\d{2,4}(\.\w+)$/, '$1')
      .replace(/-\d{2,4}x\d{2,4}(\.\w+)$/, '$1')
      .replace(/_(?:\d{2,4}x\d{0,4}|x\d{2,4})(?:@\dx)?(\.\w+)$/, '$1');
    if (bare !== path) add(u.origin + bare + u.search);
    out.push(src);
    return out;
  }

  // Preview loops and small renditions next to the real video: try the usual names for the
  // full one in the same folder (with the same query, which often carries a version).
  const WEAK_VIDEO = /(?:^|[\/_.-])(hover|preview|teaser|thumb|small|low|mobile|tiny|sd|240p?|360p?|480p?)(?=[\/_.-]|$)/i;
  function betterVideoUrls(src) {
    let u;
    try {
      u = new URL(src);
    } catch {
      return [];
    }
    const file = u.pathname.split('/').pop() || '';
    if (!WEAK_VIDEO.test(file)) return [];
    const ext = (file.match(/\.(mp4|webm|mov|m4v)$/i) || [, 'mp4'])[1];
    const dir = u.pathname.slice(0, u.pathname.length - file.length);
    const out = [];
    const add = (name) => {
      const c = new URL(u);
      c.pathname = dir + name;
      const s = String(c);
      if (s !== src && !out.includes(s)) out.push(s);
    };
    // The same name with a higher resolution ("clip-360p.mp4" → "clip-1080p.mp4").
    for (const r of ['2160p', '1440p', '1080p', '720p']) {
      if (/\d{3,4}p/i.test(file)) add(file.replace(/\d{3,4}p/i, r));
      add(`${r}.${ext}`);
    }
    for (const n of ['source', 'original', 'full', 'hd', 'high']) add(`${n}.${ext}`);
    const stem = file.replace(/[_.-]?(hover|preview|teaser|thumb|small|low|mobile|tiny|sd)(?=[_.-]|\.)/i, '');
    if (stem !== file) add(stem);
    return out;
  }

  globalThis.KEPT_QUALITY = { betterImageUrls, betterVideoUrls };
})();
