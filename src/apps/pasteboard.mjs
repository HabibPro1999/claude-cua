// macOS pasteboard helpers for app paste: save every item and type, put the new
// content on the pasteboard, and restore the saved items after the paste.
// Uses JXA (osascript -l JavaScript) so no native helper is needed.

import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

const SAVE_AND_SET = `
ObjC.import("AppKit");
function run(argv) {
  const [savePath, content, format, plain] = argv;
  const pb = $.NSPasteboard.generalPasteboard;
  const saved = [];
  const items = pb.pasteboardItems;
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
  $(JSON.stringify(saved)).writeToFileAtomicallyEncodingError(savePath, true, $.NSUTF8StringEncoding, null);
  pb.clearContents;
  if (format === "html") {
    pb.setStringForType($(content), $("public.html"));
    pb.setStringForType($(plain), $("public.utf8-plain-text"));
  } else {
    pb.setStringForType($(content), $("public.utf8-plain-text"));
  }
  return "ok";
}`;

const RESTORE = `
ObjC.import("AppKit");
function run(argv) {
  const text = $.NSString.stringWithContentsOfFileEncodingError(argv[0], $.NSUTF8StringEncoding, null);
  const saved = JSON.parse(ObjC.unwrap(text));
  const pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  const objects = $.NSMutableArray.array;
  for (const entry of saved) {
    const item = $.NSPasteboardItem.alloc.init;
    for (const [type, base64] of entry) item.setDataForType($.NSData.alloc.initWithBase64EncodedStringOptions($(base64), 0), $(type));
    objects.addObject(item);
  }
  if (objects.count > 0) pb.writeObjects(objects);
  return "ok";
}`;

function jxa(script, args) {
  return new Promise((resolve, reject) => {
    execFile("osascript", ["-l", "JavaScript", "-e", script, ...args], { timeout: 10_000 }, (error, stdout, stderr) => {
      if (error) reject(new Error(`pasteboard helper failed: ${stderr.trim() || error.message}`));
      else resolve(stdout.trim());
    });
  });
}

function htmlToPlain(html) {
  return html.replace(/<(br|\/p|\/div|\/li|\/h[1-6])\s*\/?>/gi, "\n").replace(/<[^>]+>/g, "").replace(/&nbsp;/g, " ").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
}

/**
 * Put `content` on the pasteboard, run `sendPaste`, then restore the user's pasteboard.
 * @param {string} content
 * @param {"text" | "md" | "html"} format  `md` is pasted as plain text (Markdown source)
 * @param {() => Promise<void>} sendPaste
 */
export async function withPasteboard(content, format, sendPaste) {
  if (process.platform !== "darwin") throw new Error("app paste is only available on macOS");
  const dir = await mkdtemp(path.join(tmpdir(), "claude-cua-pb-"));
  const savePath = path.join(dir, "saved.json");
  try {
    await jxa(SAVE_AND_SET, [savePath, content, format === "html" ? "html" : "text", format === "html" ? htmlToPlain(content) : content]);
    try {
      await sendPaste();
      // Give the target app time to read the pasteboard before it is restored.
      await new Promise(resolve => setTimeout(resolve, 350));
    } finally {
      await jxa(RESTORE, [savePath]);
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}
