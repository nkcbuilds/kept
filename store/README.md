# Publishing the extension

Kept's extension goes on three stores that are free to publish on: **Microsoft Edge Add-ons**,
**Firefox Add-ons** and **Opera add-ons**. People who install it from a store get updates
automatically. The Chrome Web Store charges a one-time US$5 fee, so it waits. Its steps are at
the end of this page.

The listing text, privacy answers and images are in this folder (`listing.md`, `*.png`). The
privacy policy is `docs/privacy.md`.

## The packages

Every GitHub release carries two zips. You can also make them yourself with
`kept.exe pack-extension dist`:

| File | For |
| --- | --- |
| `Kept-extension-<version>.zip` | Edge Add-ons and Opera add-ons (and Chrome, later) |
| `Kept-extension-<version>-firefox.zip` | Firefox Add-ons |

Both are built from `extension/`. Firefox's copy has its own `manifest.json`, which
`kept.exe` writes from the shared one: Firefox runs the background as a page rather than a
service worker, and it needs an add-on id (`kept-extension@nkcbuilds.github.io`, which can't
change once it's on the store) and a statement on data collection (none).

Before you upload, check the Firefox zip with Mozilla's linter:

```
npx web-ext lint --source-dir "%LOCALAPPDATA%\Kept\extension-firefox"
```

## Microsoft Edge Add-ons (about 20 minutes, then up to 7 business days of review)

1. **Register.** Open [Partner Center](https://partner.microsoft.com/dashboard/microsoftedge/overview)
   with the Microsoft account that will own Kept on the store, and enrol in the Microsoft Edge
   program. It's free. Choose an individual account and set the publisher name to "Kept".
2. **Create the extension.** Click **Create new extension** and upload
   `Kept-extension-<version>.zip`.
3. **Availability.** Public, all markets.
4. **Properties.** Category: Productivity. Privacy policy URL, website and support from
   `listing.md`. It doesn't take payments, and it has no mature content.
5. **Store listing (English).** Description from `listing.md`. Logo: `../assets/kept.png`
   (256 × 256). Small promo tile: `promo-small.png`. Screenshots: `screenshot-1.png` to
   `screenshot-5.png`. Large promo tile (optional): `promo-marquee.png`.
6. **Submit.** Paste the reviewer note from `listing.md` into **Notes for certification**.
   Microsoft emails you when the review finishes, which takes up to 7 business days.

**Updates:** raise `version` in `extension/manifest.json`, then upload the new zip in Partner
Center under **Extension › Packages**. Edge updates everyone's copy in the background.

## Firefox Add-ons (about 20 minutes; usually listed within a day)

1. **Sign in.** Open the [Developer Hub](https://addons.mozilla.org/developers/) with a
   Mozilla account. It's free. Submitting needs two-step authentication turned on.
2. **Submit a New Add-on.** Choose **On this site**, so Firefox Add-ons lists it and updates
   it. Upload `Kept-extension-<version>-firefox.zip`. The validator runs at once; it should
   report no errors.
3. **Source code.** Answer **No**: nothing in the package is minified, bundled or generated.
4. **Describe it.** Name, summary and description from `listing.md`. Categories:
   **Photos, Music & Videos** and **Download Management**. Homepage, support site and
   support email from `listing.md`. License: **MIT**. Privacy policy: paste the text of
   `docs/privacy.md`. Add the screenshots from this folder.
5. **Notes to reviewer.** Paste the reviewer note from `listing.md`.
6. **Submit.** Firefox Add-ons signs it within minutes and usually lists it within a day. A
   person may review it again later; you'll get an email if they need anything.

**Updates:** raise the version, then **Upload New Version** with the new Firefox zip.

To give someone a signed copy without listing it, choose **On your own** in step 2 instead.
Firefox Add-ons signs the zip and gives back an `.xpi` that installs by dropping it on
Firefox. Copies installed that way don't update themselves.

## Opera add-ons (about 15 minutes; reviews can take a few weeks)

1. **Sign in.** Open the [Opera add-ons developer page](https://addons.opera.com/developer/)
   with an Opera account and accept the terms. It's free.
2. **Upload.** Choose **Upload package** and pick `Kept-extension-<version>.zip`, the same
   file Edge takes.
3. **Describe it.** Category: Productivity. Summary, description, homepage, support and
   privacy policy from `listing.md`. Icon: `../extension/icons/icon128.png`. Add the
   screenshots from this folder.
4. **Submit for moderation.** Opera's moderators test by hand, so put the reviewer note from
   `listing.md` in the notes. It can take a few weeks.

**Updates:** upload the new zip as a new version of the same add-on.

## Until the stores list it

- **Edge, Opera, Chrome and Brave:** Settings › Extension in Kept shows the folder to load
  with **Load unpacked**. Developer mode has to stay on.
- **Firefox:** open `about:debugging#/runtime/this-firefox`, choose **Load Temporary
  Add-on…** and pick `manifest.json` in `%LOCALAPPDATA%\Kept\extension-firefox`. It stays
  until Firefox closes.

## Chrome Web Store (later)

It needs a one-time US$5 registration fee. The listing in `listing.md` works there as well,
and the release workflow can upload new versions automatically.

1. **Register** at the [Developer Dashboard](https://chrome.google.com/webstore/devconsole)
   (2-Step Verification on, pay the fee, publisher name "Kept", non-trader).
2. **New item:** upload `Kept-extension-<version>.zip`, then fill in the Store listing,
   Privacy, Distribution and Test instructions tabs from `listing.md`. The first review takes
   one to three weeks.
3. **Automatic updates:** in Google Cloud Console, enable the Chrome Web Store API, create a
   service account with a JSON key, and add the service account's email address under
   Account in the dashboard. Then set three repository secrets:

   ```
   gh secret set CWS_SERVICE_ACCOUNT < path\to\key.json
   gh secret set CWS_PUBLISHER_ID      # Dashboard > Account > Publisher ID
   gh secret set CWS_EXTENSION_ID      # the 32-letter ID on the item's page
   ```

   From then on, each release that changes `extension/` (with a higher version) is uploaded
   and submitted by GitHub Actions.
