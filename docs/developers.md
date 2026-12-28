# Kept for developers

Kept is written in Rust on the [Rune](https://github.com/anomalyco/rune) GPU UI framework. This page
covers building it, connecting agents, writing plugins, the local HTTP API and releases.

- [Build](#build)
- [Command line](#command-line)
- [Agents (MCP)](#agents-mcp)
- [Plugins](#plugins)
- [HTTP API](#http-api)
- [Configuration](#configuration)
- [Releases](#releases)

## Build

You need Windows 10 or 11, the Rust toolchain from `rust-toolchain.toml` (rustup installs it),
and the MSVC build tools with a Windows SDK, whose `rc.exe` embeds the icon. Cargo fetches Rune
from GitHub at the revision pinned in `Cargo.toml`. A release build needs a few GB for `target\`.

```powershell
cargo build --release
.\package.ps1 -Zip     # dist\Kept-Setup.exe, dist\Kept, and the app and extension zips
```

`cargo run` starts the app. Headless snapshots of the UI use the scenes listed by
`kept --list-scenes` (build with `--features snap` for release snapshots):

```powershell
$env:KEPT_LIBRARY = "C:\path\to\a\library"
kept.exe --snap out.png --scene masonry --settle --size 1380x860
```

### On a Mac

On a Mac with Apple silicon you need the same Rust toolchain and Xcode's command line tools
(`xcode-select --install`), whose `swiftc` builds `macos/kept-helper.swift`. That small helper
reaches the macOS frameworks Kept uses: ImageIO for HEIC, AVIF and RAW, Quick Look thumbnails,
PDFKit, Vision for the text in pictures, and the pasteboard. Without `swiftc`, Kept builds
without those.

```sh
cargo build --release
sh .github/macos/bundle.sh target/release/kept 0.0.0 dist   # dist/Kept.app, ad-hoc signed
```

`src/os.rs` holds what differs in words and places between the two (⌘ or Ctrl, Finder or
Explorer, where settings live), and `src/macos.rs` what Windows does through `win*.rs`. The
[macOS workflow](../.github/workflows/macos.yml) builds every push to the `macos` branch on
GitHub's Apple silicon runners, runs the tests (including ones against the real frameworks),
tries the plugins, and uploads Kept.app and screenshots of every scene and of the real window.

## Command line

| Command | |
| --- | --- |
| `kept` | Start the app (or bring the running one forward) |
| `kept --hidden` | Start in the tray with no window |
| `kept serve` | The API and media workers with no window, for scripts and servers |
| `kept mcp` | MCP server on stdio |
| `kept capture screen` / `kept capture clipboard` | Save the screen or the clipboard's image |
| `kept import-eagle <path>` | Import an Eagle `.library` (with Kept closed) |
| `kept install` / `kept uninstall` | Install for this Windows account, or remove it |
| `kept update` | Install the latest release |

## Agents (MCP)

Claude Code:

```powershell
claude mcp add kept -- "C:\path\to\Kept\kept.exe" mcp
```

Any MCP client:

```json
{ "mcpServers": { "kept": { "command": "C:\\path\\to\\Kept\\kept.exe", "args": ["mcp"] } } }
```

Settings → Agents in the app shows both with the right path filled in. The MCP server talks to
the running app (automatically reconnecting if Kept opens, closes or restarts), or opens the
library itself when the app is closed and processes thumbnails/metadata inline. Its tools:

- `get_current_context` (live view, search and selected items from the open window, with optional labeled thumbnails)
- `get_library_stats` (counts by type, inbox/untagged/liked/duplicates, total size, top tags)
- `search_library` (supports `"quoted phrases"`, `#tag`, `-#tag`, `type:`, `ext:`, `rating:4+`, `is:liked|untagged|inbox`, plus `include_images` for top 4 hits), `inspect_items` (batch fetch up to 6 items + images), `get_item`, `find_similar`, `list_duplicates`
- `add_comment`, `delete_comment`
- `list_folders`, `list_tags`, `list_smart_folders`
- `save_link`, `save_image`, `save_note`
- `update_item`, `batch_update_items`, `create_folder`, `update_folder`, `trash_item`, `restore_item`

MCP resources (`kept://context`, `kept://stats`, `kept://folders`, `kept://tags`, `kept://item/{id}`) and prompts (`use-selected-references`, `organize-inbox`, `design-brief-from-collection`) are also exposed.

## Plugins

Kept looks for plugins in `plugins\` beside `kept.exe` (`Kept.app/Contents/Resources/plugins`
on a Mac) and in `plugins` in Kept's settings folder (`%APPDATA%\Kept`, or
`~/Library/Application Support/Kept` on a Mac). A plugin is a folder with a `plugin.json` and a
script:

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

Kept runs `run` with `args` in the plugin's folder, with no console window. The selected items
arrive as a JSON array on stdin, in the same shape the API returns. The environment carries
`KEPT_API`, `KEPT_LIBRARY`, `KEPT_ITEMS` (ids) and `KEPT_FILES` (paths, one per line). With
`"toast": true` the last line the plugin prints shows in the window. `"for": "library"` makes a
plugin that needs no selection. See the three in [`plugins/`](../plugins).

On a Mac, a `"mac"` entry takes the place of `run` and `args`; the built-in plugins use
JavaScript for Automation, which every Mac has, and a plugin with only a PowerShell version
isn't listed there:

```json
"mac": { "run": "osascript", "args": ["-l", "JavaScript", "main.js"] }
```

## HTTP API

The app listens on `http://127.0.0.1:47821/api` (or the next free port of the four after it). It
accepts local tools and browser extensions, never ordinary web pages.

| Method | Path | |
| --- | --- | --- |
| GET | `/api/ping` | app, version, library, item count |
| GET | `/api/context` | live UI view, search query and currently selected items |
| GET | `/api/stats` | library totals, counts by type, inbox/untagged/liked/duplicates, top tags |
| GET | `/api/items` | `q`, `url` (exact URL check), `type`, `tag`, `rating`, `color`, `folder`, `smart`, `liked=1`, `untagged=1`, `uncategorized=1`, `hasNotes=1`, `hasUrl=1`, `similar` (an item id), `duplicates=1`, `sort`, `order`, `limit`, `offset` |
| GET | `/api/items/:id` | one item, with absolute `file` and `thumbnail` paths |
| GET | `/api/items/:id/thumbnail` | the thumbnail image |
| PATCH | `/api/items/:id` | `name`, `description`, `notes`, `url`, `rating`, `liked`, `tags`, `addTags`, `removeTags`, `folders`, `addFolders`, `removeFolders` |
| POST | `/api/items/batch` | `ids`: item ids to update with any `PATCH` fields in one atomic edit |
| POST | `/api/items/:id/restore` | restore a trashed item |
| DELETE | `/api/items/:id` | move to trash |
| POST | `/api/items/:id/comments` | `text`, and an optional area `x`, `y`, `w`, `h` in fractions of the picture |
| DELETE | `/api/items/:id/comments/:comment` | |
| GET | `/api/folders`, `/api/smart-folders`, `/api/tags` | |
| POST | `/api/folders` | `name`, `parent`, `autoTags`, `description` |
| PATCH | `/api/folders/:id` | `name`, `parent`, `autoTags`, `description`, `color`, `icon` |
| POST | `/api/save` | `kind`: `image`, `video` or `file` (with `data` as base64, `srcUrl` or `path`), `page` or `link` (with `url` and an optional `screenshot`), or `note` (with `text`). Optional for every kind: `name`, `description`, `tags`, `folders`, `rating`. |
| POST | `/api/import` | `paths`: files or folders on this PC; optional `allowDuplicate` |

## Configuration

| Variable | |
| --- | --- |
| `KEPT_LIBRARY` | library folder to open (overrides the saved choice) |
| `KEPT_CONFIG_DIR` | where `settings.json` lives (default `%APPDATA%\Kept`, or `~/Library/Application Support/Kept` on a Mac) |
| `KEPT_TIMING` | log query, layout and save timings, and how long each imported file took to preview and hash, to stderr |
| `KEPT_MEDIA_WORKERS` | how many files are previewed at once (default: CPU threads − 2, between 2 and 6) |
| `KEPT_DEBUG` | log global shortcut registration and captures |
| `KEPT_UPDATE_FEED` | a release feed in GitHub's format, to test updates |

A library is plain files, and safe to keep in Dropbox, OneDrive or iCloud Drive. The default is
`Documents\Kept Library`.

| Path | What's in it |
| --- | --- |
| `library.json` | the library's name, collections and smart folders |
| `items\<id>.json` | one item each: name, tags, notes, rating, the text read from the picture (`ocr`) and the rest |
| `files\` | the originals |
| `thumbs\` | thumbnails and previews (Kept rebuilds them) |

Kept rewrites only the item files that changed, so two computers syncing the folder rarely
touch the same file. When a sync service leaves a conflicted copy (`<id> (1).json`), Kept keeps
the version edited most recently and moves the other to `items\.conflicts\`. Libraries from
before 0.3.9 kept every item inside `library.json`; they move into `items\` the first time they
open, after a copy is saved as `library.v2-backup.json`.

## Releases

GitHub Actions builds releases ([`.github/workflows/release.yml`](../.github/workflows/release.yml)).
Bump `version` in `Cargo.toml`, commit, and push a tag with the release notes as its message:

```powershell
git tag -a v0.3.1 -m "What changed"
git push origin v0.3.1
```

The workflow tests, packages and publishes `Kept-Setup.exe` (what people download),
`Kept-<version>-windows-x64.zip` (what the in-app updater downloads) and
`Kept-extension-<version>.zip` (for the browser stores). A second job builds Kept.app on Apple
silicon and adds `Kept-<version>-macos-arm64.zip`, which the Mac's updater downloads: its
Kept.app takes the place of the running one.

`Kept-Setup.exe` is kept.exe under another name. kept.exe carries the extension and plugins
inside it, and when it is opened as `Kept-Setup.exe` it installs itself into
`%LOCALAPPDATA%\Programs\Kept` and starts the installed copy.

## Chrome Web Store

The store listing, images and the publishing steps are in [`store/`](../store/README.md). Once the
store secrets are set, a release that changes `extension/` submits it to the store automatically.
