// Shared by the popup and the content script: Kept's logo, UI icons, and the collection
// tiles the desktop app draws (a colour gradient with a white glyph).
(() => {
  const S = (d, w = 2.8) =>
    `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${d}"/></svg>`;
  const F = (d) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="${d}"/></svg>`;

  const COLLECTION = {
    star: F('M12.9 2.9a1 1 0 0 0-1.8 0L8.75 7.7l-5.3.77a1 1 0 0 0-.55 1.7l3.83 3.74-.9 5.27a1 1 0 0 0 1.45 1.06L12 17.75l4.73 2.49a1 1 0 0 0 1.45-1.06l-.9-5.27 3.83-3.74a1 1 0 0 0-.55-1.7l-5.3-.77Z'),
    arrow: S('M5 12h13.5M13 6.5l5.5 5.5-5.5 5.5'),
    command: S('M9 9V6.5A2.5 2.5 0 1 0 6.5 9H17.5A2.5 2.5 0 1 0 15 6.5V17.5a2.5 2.5 0 1 0 2.5-2.5H6.5A2.5 2.5 0 1 0 9 17.5Z', 2.3),
    up: S('M12 19V5.5M6.5 11 12 5.5l5.5 5.5'),
    x: S('M17.5 6.5l-11 11M6.5 6.5l11 11'),
    bolt: F('M13.6 2.2 4.6 13.1c-.4.48-.06 1.2.56 1.2h5.5l-1.3 7.4c-.12.7.76 1.1 1.2.55l9-10.9c.4-.48.06-1.2-.56-1.2h-5.5l1.3-7.4c.12-.7-.76-1.1-1.2-.55Z'),
    hash: S('M5 9h14.5M4.5 15H19M10.2 3.8 8.3 20.2M15.7 3.8l-1.9 16.4', 2.6),
    check: S('m5 12.5 4.5 4.5L19 7.5', 3),
    plus: S('M12 5v14M5 12h14', 2.9),
    heart: F('M12 21.3c-.32 0-.63-.1-.88-.3C6.2 17.15 2.3 13.7 2.3 9.05 2.3 5.88 4.75 3.4 7.8 3.4c1.75 0 3.25.82 4.2 2.15.95-1.33 2.45-2.15 4.2-2.15 3.05 0 5.5 2.48 5.5 5.65 0 4.65-3.9 8.1-8.82 11.95-.25.2-.56.3-.88.3Z'),
    bookmark: F('M6.8 2.5h10.4c.94 0 1.7.76 1.7 1.7V20.4c0 .85-.98 1.33-1.65.8L12 17.2l-5.25 4c-.67.52-1.65.05-1.65-.8V4.2c0-.94.76-1.7 1.7-1.7Z'),
    flame: F('M12.6 2.2c-.4-.3-.98-.03-.98.47 0 2.9-1.6 4.6-3.2 6.3C6.9 10.6 5.3 12.3 5.3 15a6.7 6.7 0 0 0 13.4 0c0-2.4-1.1-4.2-2.2-5.6-.3-.38-.9-.25-1 .22-.17.85-.6 1.6-1.25 2.06.35-3.7-.9-7.3-1.65-9.48Z'),
    circle: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="7" fill="currentColor"/></svg>',
  };

  const ICON = {
    logo:
      '<svg viewBox="0 0 64 64" aria-hidden="true"><defs><linearGradient id="kg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffd23f"/><stop offset="1" stop-color="#ff9f0a"/></linearGradient></defs><rect width="64" height="64" rx="14.5" fill="url(#kg)"/><g fill="#1b1b1b"><path d="M15 12h12a3 3 0 0 1 3 3v37l-9-5.6-9 5.6V15a3 3 0 0 1 3-3Z"/><rect x="33" y="12" width="19" height="16" rx="3"/><rect x="33" y="31" width="19" height="21" rx="3"/></g></svg>',
    save: F('M6.8 2.5h10.4c.94 0 1.7.76 1.7 1.7V20.4c0 .85-.98 1.33-1.65.8L12 17.2l-5.25 4c-.67.52-1.65.05-1.65-.8V4.2c0-.94.76-1.7 1.7-1.7Z'),
    check: S('m5 12.5 4.5 4.5L19 7.5', 3),
    chevron: S('m7 10 5 5 5-5', 2.4),
    chevronRight: S('m10 7 5 5-5 5', 2.4),
    back: S('m14 7-5 5 5 5', 2.4),
    close: S('M17 7 7 17M7 7l10 10', 2.4),
    alert: F('M12 2.3a9.7 9.7 0 1 1 0 19.4 9.7 9.7 0 0 1 0-19.4Zm0 12.6a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8Zm0-8.6c-.7 0-1.25.58-1.2 1.28l.35 5.2a.85.85 0 0 0 1.7 0l.35-5.2c.05-.7-.5-1.28-1.2-1.28Z'),
    area: S('M4 8.5V6a2 2 0 0 1 2-2h2.5M15.5 4H18a2 2 0 0 1 2 2v2.5M20 15.5V18a2 2 0 0 1-2 2h-2.5M8.5 20H6a2 2 0 0 1-2-2v-2.5', 2.2),
    images:
      '<svg viewBox="0 0 24 24" aria-hidden="true"><g fill="currentColor"><rect x="3" y="3" width="8" height="8" rx="2.2"/><rect x="13" y="3" width="8" height="8" rx="2.2"/><rect x="3" y="13" width="8" height="8" rx="2.2" fill-opacity=".55"/><rect x="13" y="13" width="8" height="8" rx="2.2" fill-opacity=".55"/></g></svg>',
    settings:
      F('M10.3 2.3h3.4l.55 2.6c.6.22 1.16.54 1.66.94l2.52-.84 1.7 2.94-1.98 1.76c.1.62.1 1.26 0 1.88l1.98 1.76-1.7 2.94-2.52-.84c-.5.4-1.06.72-1.66.94l-.55 2.6h-3.4l-.55-2.6a6.3 6.3 0 0 1-1.66-.94l-2.52.84-1.7-2.94 1.98-1.76a6 6 0 0 1 0-1.88L3.87 8.94l1.7-2.94 2.52.84c.5-.4 1.06-.72 1.66-.94ZM12 8.9a3.1 3.1 0 1 0 0 6.2 3.1 3.1 0 0 0 0-6.2Z'),
    globe:
      F('M12 2.3a9.7 9.7 0 1 1 0 19.4 9.7 9.7 0 0 1 0-19.4Zm-2.05 2.5A7.5 7.5 0 0 0 4.6 11h3.15c.1-2.3.85-4.5 2.2-6.2Zm4.1 0c1.35 1.7 2.1 3.9 2.2 6.2h3.15a7.5 7.5 0 0 0-5.35-6.2Zm-.1 6.2c-.1-2.1-.88-4-2-5.3-1.1 1.3-1.88 3.2-1.98 5.3Zm-3.98 2c.1 2.1.88 4 1.98 5.3 1.12-1.3 1.9-3.2 2-5.3Zm-2.22 0H4.6a7.5 7.5 0 0 0 5.35 6.2c-1.35-1.7-2.1-3.9-2.2-6.2Zm8.5 0c-.1 2.3-.85 4.5-2.2 6.2a7.5 7.5 0 0 0 5.35-6.2Z'),
    inbox: F('M6.3 3.5h11.4a2.8 2.8 0 0 1 2.6 1.75l2.2 5.5c.13.33.2.68.2 1.04v5.9a2.8 2.8 0 0 1-2.8 2.8H4.1a2.8 2.8 0 0 1-2.8-2.8v-5.9c0-.36.07-.71.2-1.04l2.2-5.5A2.8 2.8 0 0 1 6.3 3.5Zm0 2.2a.6.6 0 0 0-.56.38L3.9 10.6h3.6c.5 0 .95.3 1.13.77l.46 1.13h5.82l.46-1.13c.18-.46.63-.77 1.13-.77h3.6l-1.84-4.52a.6.6 0 0 0-.56-.38Z'),
    target: S('M12 3v3.2M12 17.8V21M3 12h3.2M17.8 12H21M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8Z', 2.2),
    play: F('M8 5.6v12.8c0 .8.87 1.3 1.56.88l10.2-6.4a1 1 0 0 0 0-1.76L9.56 4.72A1.03 1.03 0 0 0 8 5.6Z'),
    link: S('M10.2 13.8a4.4 4.4 0 0 0 6.2 0l3-3a4.4 4.4 0 0 0-6.2-6.2l-1.3 1.3M13.8 10.2a4.4 4.4 0 0 0-6.2 0l-3 3a4.4 4.4 0 0 0 6.2 6.2l1.3-1.3', 2.3),
  };

  // The desktop app's palette, used when a collection has no colour of its own.
  const COLORS = ['#ffd60a', '#0a84ff', '#bf5af2', '#ff9f0a', '#40c8e0', '#5e5ce6', '#ff453a', '#30d158', '#ff375f'];

  function rgb(hex) {
    const m = /^#?([0-9a-f]{6})$/i.exec(hex || '');
    if (!m) return null;
    const n = parseInt(m[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  // Same maths as the app's theme::shade: lighten toward white, darken toward black.
  function shade(hex, amount) {
    const c = rgb(hex) || [128, 128, 128];
    const v = c.map((x) => Math.round(amount >= 0 ? x + (255 - x) * amount : x * (1 + amount)));
    return `rgb(${v[0]},${v[1]},${v[2]})`;
  }

  // A collection tile as an HTML string; `f` is a folder from Kept's API.
  function tile(f, i = 0) {
    const color = (f && f.color) || COLORS[i % COLORS.length];
    const glyph = COLLECTION[(f && f.icon) || ''] || COLLECTION.star;
    return `<span class="kt-tile" style="background:linear-gradient(180deg,${shade(color, 0.18)},${shade(color, -0.12)})">${glyph}</span>`;
  }

  // Puts Kept's own markup (its icons, and text that's been escaped) into an element. It's
  // parsed in a template, so nothing in it runs, and the result replaces what was there.
  function setHTML(el, markup) {
    const doc = new DOMParser().parseFromString(`<template>${markup}</template>`, 'text/html');
    el.replaceChildren(doc.querySelector('template').content);
  }

  globalThis.KEPT_UI = { ICON, COLLECTION, COLORS, tile, shade, setHTML };
})();
