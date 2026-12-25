// Where a text is in the visible text of the page: the match of a regular expression, or the
// line that holds a text, or null.
function (needle, mode, flags) {
  const frameBody = el => { try { return el.contentDocument?.body ?? null; } catch { return null; } };
  const plain = el => {
    let all = String(el?.innerText ?? "");
    for (const frame of el?.querySelectorAll("iframe, frame") ?? []) { const body = frameBody(frame); if (body) all += "\n" + plain(body); }
    return all;
  };
  const text = plain(document.body ?? document.documentElement);
  if (mode === "regex") return new RegExp(needle, flags).exec(text)?.[0] ?? null;
  const at = text.toLowerCase().indexOf(String(needle).toLowerCase());
  if (at < 0) return null;
  const start = text.lastIndexOf("\n", at) + 1;
  const end = text.indexOf("\n", at + needle.length);
  return text.slice(start, end < 0 ? text.length : end).trim().slice(0, 300) || needle;
}
