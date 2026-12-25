// Save every item and type of the pasteboard in a file, and put a text there.
ObjC.import("AppKit");
function run([file, content, format, plain]) {
  const pasteboard = $.NSPasteboard.generalPasteboard;
  const saved = [];
  const items = pasteboard.pasteboardItems;
  for (let i = 0; i < items.count; i++) {
    const item = items.objectAtIndex(i);
    const types = item.types;
    const entry = [];
    for (let j = 0; j < types.count; j++) {
      const type = types.objectAtIndex(j);
      const data = item.dataForType(type);
      if (data && !data.isNil()) entry.push([ObjC.unwrap(type), ObjC.unwrap(data.base64EncodedStringWithOptions(0))]);
    }
    saved.push(entry);
  }
  $(JSON.stringify(saved)).writeToFileAtomicallyEncodingError(file, true, $.NSUTF8StringEncoding, null);
  pasteboard.clearContents;
  if (format === "html") pasteboard.setStringForType($(content), $("public.html"));
  pasteboard.setStringForType($(plain), $("public.utf8-plain-text"));
}
