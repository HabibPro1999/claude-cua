// Put back what the other script has saved.
ObjC.import("AppKit");
function run([file]) {
  const text = $.NSString.stringWithContentsOfFileEncodingError(file, $.NSUTF8StringEncoding, null);
  const pasteboard = $.NSPasteboard.generalPasteboard;
  pasteboard.clearContents;
  const objects = $.NSMutableArray.array;
  for (const entry of JSON.parse(ObjC.unwrap(text))) {
    const item = $.NSPasteboardItem.alloc.init;
    for (const [type, base64] of entry) item.setDataForType($.NSData.alloc.initWithBase64EncodedStringOptions($(base64), 0), $(type));
    objects.addObject(item);
  }
  if (objects.count > 0) pasteboard.writeObjects(objects);
}
