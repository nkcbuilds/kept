// Kept plugin (macOS, JavaScript for Automation): the selected items arrive as JSON on stdin.
ObjC.import("Foundation");
ObjC.import("AppKit");

function readStdin() {
  const data = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
  return $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding).js || "[]";
}

function run() {
  const items = JSON.parse(readStdin());
  const lines = items.map((it) => {
    const name = it.name || "Untitled";
    let line;
    if (it.type === "link") line = `[${name}](${it.url})`;
    else if (it.type === "note") line = `**${name}**\n\n${it.content || ""}`;
    else {
      const url = "file://" + encodeURI(it.file || "");
      line = it.type === "image" ? `![${name}](${url})` : `[${name}](${url})`;
    }
    return it.description ? `${line}\n> ${it.description}` : line;
  });
  const pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  pb.setStringForType($(lines.join("\n\n")), $.NSPasteboardTypeString);
  return items.length === 1 ? "Copied 1 item as Markdown" : `Copied ${items.length} items as Markdown`;
}
