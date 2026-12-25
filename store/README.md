# Publishing the extension to the Chrome Web Store

The listing text, privacy answers and images are in this folder (`listing.md`, `*.png`). The
privacy policy is `docs/privacy.md`. After the first version is approved, every release that
changes `extension/` is sent to the store by GitHub Actions.

## The first time (by hand, about 30 minutes)

1. **Register.** Open the [Developer Dashboard](https://chrome.google.com/webstore/devconsole)
   with the Google account that will own Kept on the store. It needs 2-Step Verification on.
   Accept the agreement and pay the one-time US$5 fee. Set a publisher name ("Kept") and
   verify the contact email. When it asks about trader status (an EU rule), Kept is free, so
   non-trader is the usual answer.
2. **Upload.** Click **New item** and upload `Kept-extension-<version>.zip` from the latest
   [GitHub release](https://github.com/nkcbuilds/kept/releases/latest).
3. **Fill in the tabs** from `listing.md`: Store listing (description, category, images),
   Privacy (single purpose, one line per permission, data usage, privacy policy URL),
   Distribution (public, all regions, free) and Test instructions.
4. **Submit for review.** Most reviews finish within a few days. Google says it can take a few
   weeks, and extensions that can read every site (`<all_urls>`, which Kept needs) are looked
   at more closely, so plan on one to three weeks for the first one. You'll get an email.
   Choose to publish automatically once it passes.

## Automatic updates from then on (about 15 minutes, once)

1. In [Google Cloud Console](https://console.cloud.google.com), create a project and enable
   the **Chrome Web Store API**.
2. Under **IAM & Admin → Service accounts**, create a service account (no roles needed),
   then **Keys → Add key → JSON** and download the file.
3. In the Developer Dashboard, **Account** → add the service account's email address.
4. Add three repository secrets (Settings → Secrets and variables → Actions, or the `gh` CLI):

   ```
   gh secret set CWS_SERVICE_ACCOUNT < path\to\key.json
   gh secret set CWS_PUBLISHER_ID      # Dashboard > Account > Publisher ID
   gh secret set CWS_EXTENSION_ID      # the 32-letter ID on the item's page
   ```

   Then delete the downloaded key file.

## Shipping an update

1. Change the extension and raise `version` in `extension/manifest.json` (the store rejects
   an upload whose version isn't higher).
2. Tag a release as usual (`vX.Y.Z`). The release workflow notices that `extension/` changed,
   uploads the zip and submits it for review. It stops with an error if the version wasn't
   raised. To send just the extension, run **Actions → Publish the extension**.
3. After review (usually a day or two for updates), Chrome updates everyone's copy in the
   background, normally within a few hours, with no prompt. A new permission is the
   exception: Chrome then turns the extension off until the user accepts it, so add
   permissions sparingly.

## Edge

Edge can install straight from the Chrome Web Store. A listing in Microsoft's own store is
optional and free: [Partner Center](https://partner.microsoft.com/dashboard/microsoftedge)
takes the same zip.
