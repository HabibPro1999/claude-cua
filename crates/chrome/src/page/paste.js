// Paste into the focused element. "handled": the page took the event; "inserted": the browser
// inserted the content; "ignored": nothing there takes text.
function (text, html) {
  const target = focused();
  const doc = target.ownerDocument;
  const view = doc.defaultView;
  const data = new view.DataTransfer();
  data.setData("text/plain", text);
  if (html) data.setData("text/html", html);
  const event = new view.ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true, composed: true });
  if (!target.dispatchEvent(event)) return "handled";
  const inserted = html && target.isContentEditable ? doc.execCommand("insertHTML", false, html) : doc.execCommand("insertText", false, text);
  return inserted || text === "" ? "inserted" : "ignored";
}
