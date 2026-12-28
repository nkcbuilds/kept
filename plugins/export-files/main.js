// Kept plugin (macOS, JavaScript for Automation): copies the selected originals to a folder,
// with readable names.
ObjC.import("Foundation");
ObjC.import("stdlib");

function readStdin() {
  const data = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
  return $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding).js || "[]";
}

function fail(message) {
  $.NSFileHandle.fileHandleWithStandardError.writeData($(message + "\n").dataUsingEncoding($.NSUTF8StringEncoding));
  $.exit(1);
}

function run() {
  const items = JSON.parse(readStdin()).filter((it) => it.file);
  if (items.length === 0) fail("Nothing selected has a file to export.");
  const app = Application.currentApplication();
  app.includeStandardAdditions = true;
  app.activate();
  let folder;
  try {
    folder = app.chooseFolder({ withPrompt: `Export ${items.length} file(s) to` }).toString();
  } catch (e) {
    return "Export cancelled";
  }
  const fm = $.NSFileManager.defaultManager;
  let n = 0;
  for (const it of items) {
    let stem = (it.name || "").replace(/[\/:]/g, " ").trim() || it.id;
    const dot = it.file.lastIndexOf(".");
    const ext = dot > it.file.lastIndexOf("/") ? it.file.slice(dot) : "";
    let dest = `${folder}/${stem}${ext}`;
    for (let k = 2; fm.fileExistsAtPath(dest); k++) dest = `${folder}/${stem} (${k})${ext}`;
    if (fm.copyItemAtPathToPathError(it.file, dest, null)) n++;
  }
  return `Exported ${n} file(s) to ${folder}`;
}
