<p align="center"><img src="assets/kept.png" width="96" alt=""></p>

# Kept

A native visual-inspiration library for Windows, built in Rust on the
[Rune](https://github.com/anomalyco/rune) GPU UI framework. Collect images, videos, pages,
screenshots and notes; organise them with folders, smart folders, tags, ratings and colour;
and let AI agents read and add to the library through MCP or a local HTTP API.

## What's in it

**App**

- **Grid:** a justified row layout (**Grid**) or square **Tiles**. Links and notes without a preview show as white cards. Change thumbnail size with the floating zoom button at the bottom right or Ctrl+wheel. The floating buttons beside it switch layout, toggle names and change the sort order. The grid is virtualised and decodes thumbnails at the size shown, so big libraries stay smooth.
- **Sidebar:**
  - All, Inbox (items in no collection), Likes, Trash and Tags.
  - **Collections**, each with a colour and an icon (right-click → Colour / Icon). They can be nested, and an item can sit in several. A collection can have **auto-tags** that are added to everything put in it.
  - **Smart folders**: Untagged, Added This Week, and your own, built from rules (rating, tags, type, format, size, date, colour, URL, notes and more, matching all or any).
- **Search and filter bar:**
  - Text search, with `#tag` and `-word` syntax.
  - Filters for colour (24 swatches, the selected item's palette, or any hex), tags, shape, rating, type and format, date added, has notes and has URL.
  - Eight sort orders.
- **Inspector:**
  - Preview and colour palette (click a swatch to find similar colours).
  - Name, star rating, a **like** (the heart, or press L), notes, and a **description for agents**.
  - URL, tags, collections, and properties (dimensions, size, format, duration, dates).
  - With nothing selected, it shows library stats: items, size, collections, tags and counts by type.
  - Open, Show in folder, Trash or Restore.
  - Select several items to rate, tag, file or trash them all at once.
- **Quick Look** (Space): full-window viewer. Videos play, and the arrow keys step through items.
- **Import:**
  - Drag files or folders onto the window (or onto a folder in the sidebar).
  - Paste images, files or URLs.
  - Add → Import files or Import folder; Add link (Kept reads the page title and preview image); New note.
- **Drag out:** drag items into Figma, Explorer, Slack and other apps. Ctrl+C copies the file and the image.
- **Media:** thumbnails and colour palettes for PNG, JPEG, GIF, WebP, BMP, ICO, TIFF and SVG. Video thumbnails and durations need `ffmpeg` on PATH.
- **Tray:** closing the window leaves Kept in the notification area, so the extension and agents can keep saving. It uses no CPU while it waits. Click the icon to open Kept; its menu has **Start with Windows** and **Quit**. Turn **Start with Windows** on there or in Settings → General, and Kept starts in the tray when you sign in, with no window (`kept --hidden`). If you'd rather closing the window quit Kept, turn off **Keep Kept in the tray when closed** in Settings → General.
- **Libraries:** stored as plain files (`files/`, `thumbs/` and `library.json`). Switch, open or create libraries from the library name at the bottom of the sidebar.
- **Shortcuts:** Space Quick Look · Ctrl+F search · F filters · I inspector · 0–5 rate · T tag · L like · Delete trash · Ctrl+V paste · Ctrl+L add link · Ctrl+N new note · Ctrl+Shift+N new collection · Ctrl+\ sidebar · Ctrl+wheel thumbnail size.

**Browser extension** (`extension/`, Manifest V3, for Chrome, Edge, Brave and Arc)

- Same look as the app: Inter, the app's dark surfaces, and collection tiles in their own colours and icons. All in-page UI sits in a shadow root, so sites can't restyle it.
- Right-click any image, video, link, selection or page to save it, either straight into the library or into a chosen collection.
- Hover **Save** button on images and videos. Its arrow opens your collections to save straight into one.
- **Alt + right-click** an image to save it at once.
- Toasts show what was saved and where, with a thumbnail.
- **Drag an image or link**, and a dock of your collections appears. Drop the item on one to save it there.
- Captures:
  - **Area**: drag to select.
  - **Visible part** of the page.
  - **Full page**: scrolls and stitches; sticky headers appear once.
- **Batch save:** pick images on the page, filtered by size, and save them to a collection.
- **Streaming video:** saves the current frame and a link back to the video.
- Popup: a live preview of the page, its name, Page / Full page / Link, a collection picker with search, tags and a description for agents, plus Capture area and Pick images. Options (the gear) turn the in-page helpers on or off and set a default collection for quick saves.
- Shortcuts (change them at `chrome://extensions/shortcuts`):

  | Shortcut | Action |
  | --- | --- |
  | Alt+Shift+K | Open the popup |
  | Alt+Shift+S | Save the page |
  | Alt+Shift+A | Capture an area |
  | Alt+Shift+F | Capture the full page |

**Agents**

- `kept mcp` is an MCP server on stdio. Its tools are:
  - `search_library`, `get_item` (which can return the image itself)
  - `list_folders`, `list_tags`, `list_smart_folders`
  - `save_link`, `save_image`, `save_note`
  - `update_item`, `create_folder`, `trash_item`

  It talks to the running app. When the app is closed, it opens the library itself.
- Local HTTP API on `http://127.0.0.1:47821/api`. If that port is taken, Kept tries the next four. See the API section below.
- `kept serve` runs the API and the media workers with no window and no tray icon, for scripts and headless machines.

## Build

You need Windows 10 or 11, the Rust toolchain from `rust-toolchain.toml` (rustup installs it
automatically), and the MSVC build tools with a Windows SDK, whose `rc.exe` embeds the icon. Cargo
fetches Rune from GitHub at the revision pinned in `Cargo.toml`. A release build needs a few GB for
`target\`.

```powershell
cargo build --release
.\package.ps1 -Zip     # copies kept.exe, the extension and this README into dist\Kept, and zips them
```

For development, `cargo run` starts the app. Headless snapshots use the scenes listed by
`kept --list-scenes`, for example:

```powershell
$env:KEPT_LIBRARY="C:\path\to\a\library"; .\target\debug\kept.exe --snap out.png --scene selected --settle --size 1380x860
```

## Install the browser extension

1. Open `chrome://extensions` (or `edge://extensions`) and turn on **Developer mode**.
2. Click **Load unpacked** and pick the `extension` folder (in `dist\Kept\extension` after packaging).
3. Keep Kept running; the tray is enough. The popup shows the library name when it's connected.

The extension only talks to `127.0.0.1`. The app accepts browser requests only from extension
origins (`chrome-extension://`, `moz-extension://` and similar), never from ordinary web pages.

## Connect an agent

Claude Code:

```powershell
claude mcp add kept -- "C:\path\to\Kept\kept.exe" mcp
```

Any MCP client (JSON config):

```json
{ "mcpServers": { "kept": { "command": "C:\\path\\to\\Kept\\kept.exe", "args": ["mcp"] } } }
```

Settings → Agents & API in the app shows both with the right path filled in.

## HTTP API

| Method | Path | |
| --- | --- | --- |
| GET | `/api/ping` | app, version, library, item count |
| GET | `/api/items` | `q`, `type`, `tag`, `rating`, `color`, `folder`, `smart`, `sort`, `order`, `limit`, `offset` |
| GET | `/api/items/:id` | one item, with absolute `file` and `thumbnail` paths |
| GET | `/api/items/:id/thumbnail` | the thumbnail image |
| PATCH | `/api/items/:id` | `name`, `description`, `notes`, `url`, `rating`, `tags`, `addTags`, `removeTags`, `folders`, `addFolders`, `removeFolders` |
| DELETE | `/api/items/:id` | move to trash |
| GET | `/api/folders`, `/api/smart-folders`, `/api/tags` | |
| POST | `/api/folders` | `name`, `parent`, `autoTags`, `description` |
| POST | `/api/save` | `kind`: `image`, `video` or `file` (with `data` as base64, `srcUrl` or `path`), `page` or `link` (with `url` and an optional `screenshot`), or `note` (with `text`). Optional for every kind: `name`, `description`, `tags`, `folders`, `rating`. |
| POST | `/api/import` | `paths`: files or folders on this PC |

## Configuration

| Variable | |
| --- | --- |
| `KEPT_LIBRARY` | library folder to open (overrides the saved choice) |
| `KEPT_CONFIG_DIR` | where `settings.json` lives (default `%APPDATA%\Kept`) |

The default library is `Documents\Kept Library`.
