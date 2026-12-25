# The Kept browser extension

Save images, video, links and whole pages into Kept straight from Edge, Firefox, Opera, Chrome
or Brave.

![The batch picker saving images from a page](images/extension.jpg)

## Install

Kept's extension is on its way to Edge Add-ons, Firefox Add-ons and Opera add-ons; once it's
listed there, install it from the store and it updates itself. Until then:

**Edge, Opera, Chrome or Brave**

1. Open `edge://extensions` (`opera://extensions`, `chrome://extensions`) and turn on
   **Developer mode**.
2. Click **Load unpacked** and choose the `extension` folder inside your Kept folder
   (`%LOCALAPPDATA%\Programs\Kept\extension` once Kept is installed).
3. Keep Kept running; sitting in the tray is enough. The popup shows your library's name when
   it's connected.

When Kept updates, it updates the files in that folder and the extension reloads itself into
the new version within a few minutes (or at once, the next time you save something). Tabs that
are already open keep working without a refresh. Leave Developer mode on: the browser turns off
unpacked extensions without it.

**Firefox**

1. Open `about:debugging#/runtime/this-firefox`.
2. Click **Load Temporary Add-on…** and choose `manifest.json` in
   `%LOCALAPPDATA%\Kept\extension-firefox` (Settings → Extension in Kept opens it).

Firefox keeps a temporary add-on until it closes. The copy from Firefox Add-ons stays.

## What it does

- **It finds the real file.** Sites wrap images and videos in links and overlays, load them
  lazily, or attach a video only when you hover. Kept looks through all of that and saves the
  original: the largest image, or the best rendition of a video listed on the page (a 1440p
  MP4 rather than the hover preview). Background images, SVG and canvas drawings count too.
- **Right-click → Save to Kept** saves whatever is under the pointer, even on a card that's
  a link. **Save link as bookmark** is there when you want the link instead.
- **Alt + right-click** saves what's under the pointer at once, with no menu.
- **Hover to save.** A Save button (Save video on videos) appears on media. Its arrow opens
  your collections so you can save straight into one.
- **Pick an element.** Point at anything and click. Media is saved as its file; anything else
  (a section, a pricing table, a whole column) as a screenshot of exactly that element,
  stitched when it's taller than the window. Arrow up and down step out to the parent and back.
- **Drag to a collection.** Start dragging an image or link and a dock of your collections
  appears; drop it on one.
- **Capture** an area, the visible part of the page, or the full page (it scrolls and stitches,
  and sticky headers appear once).
- **Save a whole board.** Pick images and videos on the page, filtered by size. **Load more**
  keeps scrolling for you, so a whole Pinterest board, feed or search result can be saved at once.
- **Videos that stream** (X, YouTube, Instagram, TikTok, Vimeo and most other sites) are
  downloaded by Kept with [yt-dlp](https://github.com/yt-dlp/yt-dlp), at the best quality,
  with the video and audio joined by ffmpeg into one MP4. Save, right-click or Alt+right-click
  the video, or right-click a page and choose **Download video from this page**. A pill in
  Kept's window shows the progress. The site's cookies go along so posts you can see signed
  in work too; they stay on your PC and are deleted after the download. If a site can't be
  downloaded, Kept keeps the frame with a link back to it and says so.
  The first time, Kept downloads yt-dlp (about 25 MB) into `%LOCALAPPDATA%\Kept\tools`, plus
  ffmpeg and deno if they aren't already installed, and keeps yt-dlp up to date.
- **The popup** previews the page and lets you add a name, tags, a collection and a description
  for agents before saving.
- Toasts show what was saved and where.

## Shortcuts

Change them at `edge://extensions/shortcuts` (`opera://extensions/shortcuts`,
`chrome://extensions/shortcuts`), or in Firefox at `about:addons` → ⚙ → **Manage Extension
Shortcuts**.

| Shortcut | Action |
| --- | --- |
| Alt+Shift+K | Open the popup |
| Alt+Shift+E | Pick an element to save |
| Alt+Shift+S | Save the page |
| Alt+Shift+A | Capture an area |
| Alt + right-click | Save what's under the pointer |

Capture the visible part, Capture the full page and Save images and videos have no shortcut
until you set one.

## Privacy

The extension talks only to Kept on your own PC (`127.0.0.1`). Kept accepts browser requests
only from extensions, never from ordinary web pages. Nothing goes to a server.
