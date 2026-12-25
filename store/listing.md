# Store listing

Everything the store dashboards ask for, ready to paste: Edge Add-ons, Firefox Add-ons, Opera
add-ons and, later, the Chrome Web Store. The images are in this folder. `README.md` says
which field goes where in each store.

## Listing

**Name** (from the manifest): Kept: save to your library

**Summary** (from the manifest, 132 characters at most):
Save images, videos, any part of a page, screenshots and notes from any site into the Kept desktop library on Windows.

**Category:** Productivity (Edge, Opera; Chrome: Productivity → Tools). Firefox: Photos,
Music & Videos, and Download Management.

**Language:** English

**Description:**

```
Kept is a visual library for designers and anyone who collects references. This extension saves what you find on the web straight into the Kept app on your Windows PC.

It saves the real thing, not a screenshot of it:
• Right-click anything and choose Save to Kept. Kept looks through the links and overlays sites put over their pictures and saves the original file: the full-size image, or the best version of a video (the 1440p MP4, not the small preview loop).
• Hover an image or video and press Save, or pick a collection from its menu.
• Alt + right-click saves at once, with no menu.

Save any part of a page:
• Pick an element: point at a section, a pricing table, a hero or a whole column and click. Media is saved as its file; anything else as a pixel-exact screenshot of just that element, stitched together when it's taller than your screen.
• Capture an area, the visible page, or the full scrolling page.

Save a lot at once:
• Pick images and videos from a page, filtered by size. Load more scrolls for you, so a whole board, feed or search result goes in one go.
• Drag an image or link onto one of your collections.

And the rest:
• Save pages as bookmarks with a screenshot, links, and selected text as notes.
• Add a name, tags, a collection and a description before saving.
• Works with background images, SVG drawings and canvas, as well as ordinary images.

Private by design: the extension talks only to the Kept app on your own computer (127.0.0.1). No account, no cloud, no tracking.

Kept is free. Get the app at https://github.com/nkcbuilds/kept
```

**Graphic assets** (in this folder):
- Store icon: `../extension/icons/icon128.png`
- Screenshots, 1280 × 800: `screenshot-1.png` to `screenshot-5.png`
- Small promo tile, 440 × 280: `promo-small.png`
- Marquee promo tile, 1400 × 560 (optional): `promo-marquee.png`

**Official URL / homepage:** https://github.com/nkcbuilds/kept

**Support URL:** https://github.com/nkcbuilds/kept/issues

**License:** MIT

## Privacy

**Firefox's data collection question** (the manifest already answers it): the extension
collects no data. What the user saves goes to their own Kept app on the same computer and
nowhere else.


**Single purpose:**
Save images, videos, links, page screenshots and notes from web pages into the user's own Kept library, an app running on the same computer.

**Permission justifications:**

| Permission | Why |
| --- | --- |
| `contextMenus` | Adds Save to Kept, Pick an element, the capture commands and Save to collection to the right-click menu. |
| `activeTab` | Captures a screenshot of the tab when the user asks to capture an area, an element, the visible page or the full page. |
| `scripting` | Adds the extension's script to a tab that was open before the extension was installed, when the user starts the element picker, area capture or batch picker there. |
| `cookies` | When the user saves a video that streams, reads that site's cookies and gives them to the Kept app on the same computer, so its downloader can reach a post the user can see signed in. Nothing is sent anywhere else. |
| `alarms` | Checks every few minutes whether the extension has been updated, to reload into the new version. |
| `storage` | Remembers the user's settings (Save button on or off, Alt + right-click, default collection) and the collection last used. |
| Host permission `<all_urls>` | The Save button, right-click saving and the element picker work on any site the user chooses to save from. Downloading the original image or video needs the user's access to the site that hosts it, and saving goes to the Kept app at http://127.0.0.1. |

**Remote code:** No, I am not using remote code. All code is in the package.

**Data usage** (Chrome's form). Tick these, since saving sends them to the user's own Kept app:
- Website content (the images, videos and screenshots the user saves)
- Web history (the address and title of a page the user saves)

Leave every other type unticked. Then certify all three statements:
- I do not sell or transfer user data to third parties, outside of the approved use cases.
- I do not use or transfer user data for purposes that are unrelated to my item's single purpose.
- I do not use or transfer user data to determine creditworthiness or for lending purposes.

**Privacy policy URL:** https://github.com/nkcbuilds/kept/blob/main/docs/privacy.md

## Distribution

- Visibility: Public
- Regions: All regions
- Pricing: Free

## Note for the reviewer

For Edge's Notes for certification, Firefox's Notes to reviewer, Opera's moderator notes and
Chrome's Test instructions tab.

```
The extension sends items to the Kept desktop app on the same Windows PC (http://127.0.0.1:47821). To test it end to end, install Kept from https://github.com/nkcbuilds/kept/releases/latest/download/Kept-Setup.exe, open it, then right-click an image or video on any site and choose Save to Kept. Without the app running, the popup says "Kept isn't running" and saving shows the same message.
```
