# Privacy policy

Kept and the Kept browser extension keep everything on your own computer.

## What the extension does with your data

When you ask it to save something (with the Save button, the right-click menu, a shortcut, the
element picker or the popup), the extension sends that item to the Kept app running on the same
computer, at `http://127.0.0.1`. That can include:

- the image, video or file you chose, or a screenshot of the area or element you picked;
- the address and title of the page it came from;
- a name, tags, a collection and a description, if you add them in the popup.

The extension reads pages only to find what you point at (for example, the full-size file behind
an image or the best version of a video) and to draw its Save button, picker and notices. It does
nothing with a page until you ask it to save.

To download a video that streams (it has no file of its own), Kept runs yt-dlp on the page
on your computer. The extension gives Kept that site's cookies for the download, so it can
reach posts you can see while signed in; they're written to a temporary file on your
computer, used only for that download and deleted straight after. The first time, Kept
downloads yt-dlp, and ffmpeg and deno if they aren't installed, from their official GitHub
releases, and it checks for a newer yt-dlp once a day.

To check whether the current page is already in your library, the popup asks the Kept app on your
computer. It stores its own settings (such as which shortcuts are on and your default collection)
in your browser's extension storage.

## What leaves your computer

Nothing is sent to us. Kept has no accounts, analytics, tracking or ads.
To save an image or video, the file is downloaded from the site that hosts it, just as your
browser would download it. When you save a link, Kept loads that page to get its title and
preview image. Kept's update check asks GitHub whether a newer version of the app
exists.

## Describing and tagging with AI (off unless you turn it on)

Kept can ask a model to name, describe and tag what you save. Nothing is sent anywhere until
you choose a provider in Settings › AI, and then it goes only to the one you chose:

- **Claude Code** or **Codex**: Kept runs the app you installed, signed in with your own
  account, and it sends the item to Anthropic or OpenAI under that account's terms.
- **An API key** (Anthropic, OpenAI or Google Gemini): Kept sends the item to that company's
  API with your key, under your agreement with them. The key is kept in Windows Credential
  Manager on your computer, not in a file.
- **A local model** (Ollama, LM Studio): Kept sends the item to the address you set, which is
  normally this computer, so nothing leaves it.

For each item it sends the picture (at most 1280 pixels across; for a video, a frame and a
strip of frames), its name, the page it came from, your notes on it, the text read from it,
and the most used tags in your library. It does this when you ask (Describe and tag with
AI) or, if you turn on automatic tagging, for each item you save after that.

## Sharing and selling

We don't collect your data, so we don't sell it, share it or use it for anything else.

## Contact

Questions or concerns: open an issue at <https://github.com/nkcbuilds/kept/issues>.

Last updated: 25 December 2026.
