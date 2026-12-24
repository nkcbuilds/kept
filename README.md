<p align="center"><img src="assets/kept.png" width="96" alt=""></p>

# Kept

A native visual-inspiration library for Windows, built in Rust on the
[Rune](https://github.com/anomalyco/rune) GPU UI framework. Collect images, design files,
videos, audio, fonts, pages, screenshots and notes; organise them with collections, smart
folders, tags, ratings, colour and comments; and let AI agents read and add to the library
through MCP or a local HTTP API.

## What's in it

**App**

- **Layouts:** justified rows (**Grid**), a waterfall of columns (**Masonry**), square **Tiles**, or a **List** with sortable columns for type, dimensions, size, rating and date. Links and notes without a preview show as white cards. Change thumbnail size with the floating zoom button at the bottom right or Ctrl+wheel. Every layout is virtualised and decodes thumbnails at the size shown, so libraries of 100,000 items stay smooth.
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
- **Quick Look** (Space): full-window viewer. Videos and audio play, PDFs and design files show a large preview, and the arrow keys step through items.
- **Comments:** press C in Quick Look, then click a spot or drag over an area of the picture and write. Numbered markers stay on the picture; agents can read and add comments too.
- **Duplicates and similar images:** adding a file that's already in the library files the existing item instead of copying it (Settings → General). The **Duplicates** view lists exact copies already there; right-click → **Find similar** shows pictures that look alike (recolours, crops, resized copies).
- **Batch rename:** select several items, right-click → Rename, with `{name}`, `{n}` and `{date}`.
- **Import:**
  - Drag files or folders onto the window (or onto a folder in the sidebar).
  - Paste images, files or URLs.
  - Add → Import files or Import folder; Add link (Kept reads the page title and preview image); New note.
- **Drag out:** drag items into Figma, Explorer, Slack and other apps. Ctrl+C copies the file and the image.
- **Formats:** thumbnails, colour palettes and Quick Look previews for:
  - **Images:** PNG, JPEG, GIF, WebP, AVIF, BMP, ICO, TIFF, SVG and PSD/PSB. RAW photos (CR2, CR3, NEF, ARW, DNG, ORF, RW2, RAF and more) use the preview inside the file. HEIC and JPEG XR work through Windows' codecs.
  - **Design and documents:** PDF and Illustrator (`.ai`) through Windows' PDF renderer, with page counts. Sketch, Krita, Procreate, Keynote, Pages, Numbers, Office and 3MF use the preview stored inside the file.
  - **Fonts:** TTF, OTF and TTC get a specimen card.
  - **Video:** MP4, MOV, M4V, WMV, AVI, MKV, WebM and more, through Windows' own decoders; `ffmpeg` on PATH is a fallback.
  - **Audio:** MP3, WAV, FLAC, M4A, AAC, OGG, Opus and AIFF get a waveform, length and playback.
  - **Anything else:** the thumbnail Explorer would show (3D models, Office files and formats with an installed preview handler).
- **Screenshots:** from any app, even while Kept is in the tray. **Ctrl+Alt+A** captures an area with Windows' snipping overlay; **Ctrl+Alt+S** captures the whole screen; **Ctrl+Alt+V** saves what's on the clipboard; **Ctrl+Alt+K** shows Kept. Captures go to the collection you have open. Turn the shortcuts off in Settings → Capture. To bind captures to another hotkey tool, run `kept capture screen` or `kept capture clipboard`.
- **Import:** an **Eagle library** (`.library` folder) with its folder tree, tags, notes, links, ratings, comments and dates (Add → Import an Eagle library, or `kept import-eagle <path>` while Kept is closed). Or a folder on disk **as collections**, its subfolders becoming nested collections.
- **Plugins:** right-click items → Plugins. Kept ships with **Copy as Markdown**, **Make a contact sheet** and **Export files to a folder**. A plugin is a folder with a `plugin.json` and a script; it gets the selected items as JSON and can change the library through the local API. See [Plugins](#plugins).
- **Tray:** closing the window leaves Kept in the notification area, so the extension and agents can keep saving. It uses no CPU while it waits. Click the icon to open Kept; its menu has **Start with Windows** and **Quit**. Turn **Start with Windows** on there or in Settings → General, and Kept starts in the tray when you sign in, with no window (`kept --hidden`). If you'd rather closing the window quit Kept, turn off **Keep Kept in the tray when closed** in Settings → General.
- **Libraries:** stored as plain files (`files/`, `thumbs/` and `library.json`). Switch, open or create libraries from the library name at the bottom of the sidebar.
- **Shortcuts:** Space Quick Look · C comments (in Quick Look) · Ctrl+F search · F filters · I inspector · 0–5 rate · T tag · L like · Delete trash · Ctrl+V paste · Ctrl+L add link · Ctrl+N new note · Ctrl+Shift+N new collection · Ctrl+\ sidebar · Ctrl+wheel thumbnail size.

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
- **Batch save:** pick images on the page, filtered by size, and save them to a collection. **Load more** scrolls the page for you and keeps collecting, so a whole board, feed or search result can be saved at once.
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
  - `search_library`, `get_item` (which can return the image itself), `find_similar`, `list_duplicates`
  - `add_comment`
  - `list_folders`, `list_tags`, `list_smart_folders`
  - `save_link`, `save_image`, `save_note`
  - `update_item`, `create_folder`, `trash_item`

  It talks to the running app. When the app is closed, it opens the library itself.
- Local HTTP API on `http://127.0.0.1:47821/api`. If that port is taken, Kept tries the next four. See the API section below.
- `kept serve` runs the API and the media workers with no window and no tray icon, for scripts and headless machines.

## Install

Download `Kept-<version>-windows-x64.zip` from the [releases](https://github.com/nkcbuilds/kept/releases), unzip it, and run **Install Kept.cmd**. Kept installs for your Windows account only (no admin rights) in `%LOCALAPPDATA%\Programs\Kept`, and appears in the Start menu and in Settings → Apps, where you can uninstall it. Your libraries are never touched by installing, updating or uninstalling.

Kept checks GitHub for a new release once a day (Settings → About), or run `kept update`. It never installs one without you.

Releases are built by GitHub Actions: bump `version` in `Cargo.toml`, commit, then push a tag such as `v0.3.1` with the release notes as its message (`git tag -a v0.3.1 -m "…"`).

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

## Plugins

Kept looks for plugins in `plugins\` beside `kept.exe` and in `%APPDATA%\Kept\plugins`. Each plugin is a folder:

```json
{
  "name": "Copy as Markdown",
  "description": "Copies the selection as Markdown.",
  "run": "powershell",
  "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "main.ps1"],
  "for": "items",
  "toast": true
}
```

Kept runs `run` with `args` in the plugin's folder, with no console window. The selected items arrive as a JSON array on stdin, in the same shape the API returns. The environment also carries `KEPT_API`, `KEPT_LIBRARY`, `KEPT_ITEMS` (ids) and `KEPT_FILES` (paths, one per line). With `"toast": true`, the last line the plugin prints shows in the window. `"for": "library"` makes a plugin that needs no selection.

## HTTP API

| Method | Path | |
| --- | --- | --- |
| GET | `/api/ping` | app, version, library, item count |
| GET | `/api/items` | `q`, `type`, `tag`, `rating`, `color`, `folder`, `smart`, `similar` (an item id), `duplicates=1`, `sort`, `order`, `limit`, `offset` |
| GET | `/api/items/:id` | one item, with absolute `file` and `thumbnail` paths |
| GET | `/api/items/:id/thumbnail` | the thumbnail image |
| PATCH | `/api/items/:id` | `name`, `description`, `notes`, `url`, `rating`, `tags`, `addTags`, `removeTags`, `folders`, `addFolders`, `removeFolders` |
| DELETE | `/api/items/:id` | move to trash |
| POST | `/api/items/:id/comments` | `text`, and an optional area `x`, `y`, `w`, `h` in fractions of the picture |
| DELETE | `/api/items/:id/comments/:comment` | |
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
