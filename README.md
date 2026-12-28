<p align="center"><img src="assets/kept.png" width="112" alt="Kept"></p>

<h1 align="center">Kept</h1>

<p align="center">
  <b>A home for everything that inspires you.</b><br>
  Save images, pages, video, type and colour from anywhere, find any of it in seconds,<br>
  and let your AI tools use it too.
</p>

<p align="center">
  <a href="https://github.com/nkcbuilds/kept/releases/latest/download/Kept-Setup.exe"><img src="docs/download.svg" alt="Download Kept for Windows" height="52"></a>
</p>

<p align="center"><sub>Free · Windows 10 and 11 · <a href="#on-a-mac">Mac (Apple silicon)</a> · No account · Your files stay on your computer</sub></p>

<br>

<img src="docs/images/hero.jpg" alt="Kept showing a moodboard in the masonry layout">

<br>

## Save from anywhere

Keep the thing the moment you see it, without breaking your flow.

- **From the browser.** Right-click anything and Kept saves the real file underneath (the full-size image, or the 1440p video instead of its preview), even through links and overlays. Point and click to save any element, hover to hit **Save**, or drag onto a collection. Capture an area or the whole scrolling page, or pick dozens of images and videos from a board or feed at once. [About the extension →](docs/extension.md)
- **From any app.** <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>A</kbd> captures an area of the screen, <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> the whole screen, and <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>V</kbd> whatever is on the clipboard, even while Kept sits in the tray.
- **From your desktop.** Drop files and folders on the window, paste images and links, or jot a note.

<img src="docs/images/extension.jpg" alt="The Kept extension saving images from a web page">

## Find it again in seconds

- **Collections** with their own colour and icon, nested as deep as you like. One item can live in several.
- **Tags, ratings and likes**, and **smart folders** that fill themselves from rules.
- **Search** by name, notes, link, tag (`#poster -draft`) or the text in a picture, then narrow by **colour**, shape, type, format, rating or date.
- **Describe and tag with AI**: a model you choose names, describes and tags what you save, by hand or automatically. Use the Claude Code or Codex you already have, your own Anthropic, OpenAI or Gemini key, or a local model in Ollama or LM Studio (Settings → AI). Nothing is sent anywhere until you pick one.
- **Find similar** shows pictures that look alike, even recoloured or cropped. **Duplicates** finds the copies you already have.
- Four ways to look: **Grid**, **Masonry**, **Tiles**, or a sortable **List**.

<img src="docs/images/grid.jpg" alt="Kept's grid layout">

<img src="docs/images/list.jpg" alt="Kept's list layout, sorted by column">

## Look closer, and leave notes

Press <kbd>Space</kbd> for Quick Look: big previews, video and audio that play, PDFs and design files at full size. Press <kbd>C</kbd> to pin a comment to a spot or an area of the picture.

<img src="docs/images/comments.jpg" alt="Comments pinned to areas of a dashboard design">

Kept opens far more than JPEGs: **PSD**, **RAW** photos, **HEIC**, **SVG**, **PDF** and **Illustrator**, **Sketch**, **Procreate** and **Office** files, **fonts**, **video** and **audio**. Each one gets a real thumbnail and its colour palette.

## Built for your AI tools

Give any item a **description for agents**, and Claude or any other MCP client can search your library, look at the pictures, read your comments and save new finds for you.

```powershell
claude mcp add kept -- "$env:LOCALAPPDATA\Programs\Kept\kept.exe" mcp
```

Settings → Agents shows the exact line for your PC. Scripts can use the local API too.

## Fast with huge libraries

Kept is a native app drawn on the GPU, not a web page in a wrapper. It stays smooth with **100,000 items**, starts in a moment, and uses no CPU while it waits in the tray.

## Coming from Eagle?

**Add → Import an Eagle library** brings over your folders, tags, notes, links, ratings, comments and dates.

## And more

- **Plugins** for your own actions. Copy as Markdown, Make a contact sheet and Export files come built in.
- **Batch rename** with `{name}`, `{n}` and `{date}`.
- **Drag out** to Figma, Slack, Explorer or anywhere else.
- **Several libraries**, each one a plain folder of files that you own.
- **Updates** arrive by themselves, and never install without you saying so.

## Get started

1. [Download **Kept-Setup.exe**](https://github.com/nkcbuilds/kept/releases/latest/download/Kept-Setup.exe) and open it. Kept installs and opens in a few seconds, with no admin rights and nothing to click through. Uninstall it any time from Windows Settings → Apps.
2. If Windows says it protected your PC, click **More info**, then **Run anyway**. Kept isn't code-signed yet, so Windows doesn't recognise it.
3. Add the [browser extension](docs/extension.md) for Edge, Firefox, Opera, Chrome or Brave.

### On a Mac

Kept also runs on Macs with Apple silicon (M1 or later, macOS 12 or newer).

1. Download **Kept-*version*-macos-arm64.zip** from the [latest release](https://github.com/nkcbuilds/kept/releases/latest), open it, and drag **Kept** into Applications.
2. The first time, macOS says it can't check Kept for malicious software, because Kept isn't notarized by Apple yet. Click **Done**, then open **System Settings › Privacy & Security**, scroll down and click **Open Anyway** next to Kept.
3. Add the [browser extension](docs/extension.md). Settings › Extension in Kept shows the folder to load. In the browser's folder picker, press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>G</kbd> and paste the path.

Shortcuts use <kbd>⌘</kbd> where Windows uses <kbd>Ctrl</kbd>; the capture shortcuts are <kbd>⌃</kbd><kbd>⌥</kbd><kbd>A</kbd>, <kbd>S</kbd> and <kbd>V</kbd>. The first screen capture asks for Screen Recording permission. Keys go in the Keychain, the text in pictures is read by macOS's own Vision, and Quick Look supplies previews for fonts, Office, Keynote and other documents.

The Mac version is new, and it was built without a Mac on hand: every change is built, tested and screenshotted on GitHub's Apple silicon machines, but nobody has used it day to day yet. If something doesn't work on your Mac, please [open an issue](https://github.com/nkcbuilds/kept/issues) or send a pull request.

<details>
<summary><b>Keyboard shortcuts</b></summary>
<br>

| Key | |
| --- | --- |
| <kbd>Space</kbd> | Quick Look |
| <kbd>C</kbd> | Comment (in Quick Look) |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Search |
| <kbd>F</kbd> | Filters |
| <kbd>I</kbd> | Inspector |
| <kbd>0</kbd>–<kbd>5</kbd> | Rate |
| <kbd>T</kbd> | Tag |
| <kbd>L</kbd> | Like |
| <kbd>Delete</kbd> | Move to trash |
| <kbd>Ctrl</kbd>+<kbd>V</kbd> | Paste |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> | Add a link |
| <kbd>Ctrl</kbd>+<kbd>N</kbd> | New note |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd> | New collection |
| <kbd>Ctrl</kbd>+<kbd>\\</kbd> | Show or hide the sidebar |
| <kbd>Ctrl</kbd>+wheel | Thumbnail size |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>A</kbd> / <kbd>S</kbd> / <kbd>V</kbd> | Capture an area / the screen / the clipboard, from any app |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>K</kbd> | Show Kept, from any app |

</details>

## For developers

Kept is written in Rust on [Rune](https://github.com/anomalyco/rune). Building it, the MCP tools, plugins, the HTTP API and the command line are in [docs/developers.md](docs/developers.md).

## License

Kept is open source under the [MIT license](LICENSE). The video downloader it fetches on first use, [yt-dlp](https://github.com/yt-dlp/yt-dlp), and [ffmpeg](https://ffmpeg.org) are separate programs under their own licenses.
