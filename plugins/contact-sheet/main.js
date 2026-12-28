// Kept plugin (macOS, JavaScript for Automation): tiles the selected images (their thumbnails)
// into one PNG, then imports it through Kept's local API.
ObjC.import("Foundation");
ObjC.import("AppKit");
ObjC.import("stdlib");

function readStdin() {
  const data = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
  return $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding).js || "[]";
}

function fail(message) {
  $.NSFileHandle.fileHandleWithStandardError.writeData($(message + "\n").dataUsingEncoding($.NSUTF8StringEncoding));
  $.exit(1);
}

function quote(s) {
  return "'" + String(s).replace(/'/g, "'\\''") + "'";
}

function run() {
  const items = JSON.parse(readStdin()).filter((it) => it.thumbnail || (it.type === "image" && it.file));
  if (items.length < 2) fail("Select at least two images.");
  const api = $.NSProcessInfo.processInfo.environment.objectForKey("KEPT_API").js;
  if (!api) fail("Kept's local API isn't running.");

  const cols = Math.ceil(Math.sqrt(items.length));
  const rows = Math.ceil(items.length / cols);
  const cell = 360, gap = 16;
  const w = cols * cell + (cols + 1) * gap;
  const h = rows * cell + (rows + 1) * gap;
  const rep = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(
    null, w, h, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
  $.NSGraphicsContext.saveGraphicsState;
  const ctx = $.NSGraphicsContext.graphicsContextWithBitmapImageRep(rep);
  $.NSGraphicsContext.currentContext = ctx;
  ctx.imageInterpolation = $.NSImageInterpolationHigh;
  $.NSColor.colorWithSRGBRedGreenBlueAlpha(27 / 255, 27 / 255, 27 / 255, 1).setFill;
  $.NSRectFill($.NSMakeRect(0, 0, w, h));

  let i = 0, drawn = 0;
  for (const it of items) {
    const img = $.NSImage.alloc.initWithContentsOfFile(it.thumbnail || it.file);
    if (img.isNil()) { i++; continue; }
    const size = img.size;
    const k = Math.min(cell / size.width, cell / size.height);
    const dw = Math.round(size.width * k), dh = Math.round(size.height * k);
    const x = gap + (i % cols) * (cell + gap) + Math.round((cell - dw) / 2);
    const top = gap + Math.floor(i / cols) * (cell + gap) + Math.round((cell - dh) / 2);
    // The bitmap's origin is at the bottom left.
    img.drawInRectFromRectOperationFraction($.NSMakeRect(x, h - top - dh, dw, dh), $.NSZeroRect, $.NSCompositingOperationSourceOver, 1);
    i++; drawn++;
  }
  $.NSGraphicsContext.restoreGraphicsState;

  const stamp = new Date().toISOString().replace("T", " ").replace(/:/g, "").slice(0, 17);
  const out = `${$.NSTemporaryDirectory().js}Contact sheet ${stamp}.png`;
  const png = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $());
  if (!png.writeToFileAtomically(out, true)) fail("Couldn't write the contact sheet.");

  const body = `${$.NSTemporaryDirectory().js}kept-contact-sheet.json`;
  $(JSON.stringify({ paths: [out] })).writeToFileAtomicallyEncodingError(body, true, $.NSUTF8StringEncoding, null);
  const app = Application.currentApplication();
  app.includeStandardAdditions = true;
  try {
    app.doShellScript(`curl -sf -X POST -H 'Content-Type: application/json' --data-binary @${quote(body)} ${quote(api + "/import")}`);
  } catch (e) {
    fail("Kept didn't take the contact sheet: " + e.message);
  } finally {
    $.NSFileManager.defaultManager.removeItemAtPathError(body, null);
  }
  $.NSFileManager.defaultManager.removeItemAtPathError(out, null);
  return `Added a contact sheet of ${drawn} images`;
}
