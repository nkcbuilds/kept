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

Nothing is sent to us or to any other server. Kept has no accounts, analytics, tracking or ads.
To save an image or video, the file is downloaded from the site that hosts it, just as your
browser would download it. When you save a link, Kept loads that page to get its title and
preview image. Kept's update check asks GitHub whether a newer version of the app
exists.

## Sharing and selling

We don't collect your data, so we don't sell it, share it or use it for anything else.

## Contact

Questions or concerns: open an issue at <https://github.com/nkcbuilds/kept/issues>.

Last updated: 25 December 2026.
