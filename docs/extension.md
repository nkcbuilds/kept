# The Kept browser extension

Save images, video, links and whole pages into Kept straight from Chrome, Edge, Brave or Arc.

![The batch picker saving images from a page](images/extension.jpg)

## Install

1. Open `chrome://extensions` (or `edge://extensions`) and turn on **Developer mode**.
2. Click **Load unpacked** and choose the `extension` folder inside your Kept folder
   (`%LOCALAPPDATA%\Programs\Kept\extension` once Kept is installed).
3. Keep Kept running; sitting in the tray is enough. The popup shows your library's name when
   it's connected.

## What it does

- **Hover to save.** A Save button appears on images and videos. Its arrow opens your
  collections so you can save straight into one.
- **Alt + right-click** an image to save it at once, or right-click any image, video, link,
  selection or page.
- **Drag to a collection.** Start dragging an image or link and a dock of your collections
  appears; drop it on one.
- **Capture** an area, the visible part of the page, or the full page (it scrolls and stitches,
  and sticky headers appear once).
- **Save a whole board.** Pick images on the page, filtered by size. **Load more** keeps
  scrolling for you, so a whole Pinterest board, feed or search result can be saved at once.
- **Streaming video** saves the current frame with a link back to the video.
- **The popup** previews the page and lets you add a name, tags, a collection and a description
  for agents before saving.
- Toasts show what was saved and where.

## Shortcuts

Change them at `chrome://extensions/shortcuts`.

| Shortcut | Action |
| --- | --- |
| Alt+Shift+K | Open the popup |
| Alt+Shift+S | Save the page |
| Alt+Shift+A | Capture an area |
| Alt+Shift+F | Capture the full page |

## Privacy

The extension talks only to Kept on your own PC (`127.0.0.1`). Kept accepts browser requests
only from extensions, never from ordinary web pages. Nothing goes to a server.
