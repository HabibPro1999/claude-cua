// The visible text of an element or the page, as plain text or Markdown, one part at a time.
function (format, offset, maxChars, withLinks) {
  const isFrame = el => el.tagName === "IFRAME" || el.tagName === "FRAME";
  const frameBody = el => { try { return el.contentDocument?.body ?? null; } catch { return null; } };
  // A frame element as the target means its content.
  const start = this && this.nodeType === 1 ? this : document.body ?? document.documentElement;
  const root = isFrame(start) ? frameBody(start) ?? start : start;
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "HEAD", "SVG", "CANVAS", "VIDEO", "AUDIO", "OBJECT", "TEXTAREA"]);
  // A frame of another site cannot be read from here; the tab adds its text.
  const frameMark = el => "\n\n" + frameLine(el) + "\n\n";
  // Plain text of an element, with the text of the frames in it.
  const plain = el => {
    let text = String(el.innerText ?? el.textContent ?? "");
    for (const frame of el.querySelectorAll("iframe, frame")) {
      if (frame.checkVisibility?.() === false) continue;
      const body = frameBody(frame);
      text += body ? "\n\n" + plain(body) : frameMark(frame);
    }
    return text;
  };
  const PARAGRAPH = new Set(["P", "UL", "OL", "DL", "TABLE", "PRE", "BLOCKQUOTE", "FIGURE", "ARTICLE", "SECTION", "DETAILS"]);
  // Spaces that must survive the clean-up at the end (code blocks, list indentation).
  const KEEP = "\u0001";
  const flat = text => text.replace(/\s+/g, " ").trim();
  const tidy = text => text.replace(/[ \t]+\n/g, "\n").replace(/\n[ \t]+\n/g, "\n\n").replace(/\n{3,}/g, "\n\n").trim();
  const absolute = (href, node) => { try { return new URL(href, node.baseURI).href; } catch { return href; } };
  const childrenOf = el => el.shadowRoot ? el.shadowRoot.childNodes : el.tagName === "SLOT" && el.assignedNodes().length ? el.assignedNodes({ flatten: true }) : el.childNodes;
  const isDataTable = table => !table.querySelector("table") && table.getAttribute("role") !== "presentation" && Boolean(table.querySelector("th") || table.tHead);

  function render(node, pre) {
    if (node.nodeType === 3) return pre ? node.data : node.data.replace(/\s+/g, " ");
    if (node.nodeType !== 1) return "";
    const tag = node.tagName.toUpperCase();
    if (SKIP.has(tag) || node.getAttribute("aria-hidden") === "true") return "";
    const style = (node.ownerDocument.defaultView ?? window).getComputedStyle(node);
    if (style.display === "none" || style.visibility === "hidden") return "";
    const inner = () => { let out = ""; for (const child of childrenOf(node)) out += render(child, pre); return out; };
    switch (tag) {
      case "IFRAME": case "FRAME": {
        const body = frameBody(node);
        return body ? "\n\n" + render(body, false) + "\n\n" : frameMark(node);
      }
      case "BR": return "\n";
      case "HR": return "\n\n---\n\n";
      case "H1": case "H2": case "H3": case "H4": case "H5": case "H6": {
        const text = flat(inner());
        return text ? "\n\n" + "#".repeat(Number(tag[1])) + " " + text + "\n\n" : "";
      }
      case "A": {
        const text = flat(inner());
        const href = node.getAttribute("href");
        if (!text) return "";
        return withLinks && href && !/^(javascript:|#)/i.test(href) ? "[" + text + "](" + absolute(href, node) + ")" : text;
      }
      case "IMG": { const alt = flat(node.getAttribute("alt") ?? ""); return alt ? "![" + alt + "]" : ""; }
      case "STRONG": case "B": { const text = inner(); return text.trim() ? "**" + text.trim() + "**" : text; }
      case "EM": case "I": { const text = inner(); return text.trim() ? "*" + text.trim() + "*" : text; }
      case "CODE": { if (pre) return inner(); const text = inner(); return text.trim() ? "`" + text.trim() + "`" : text; }
      case "PRE": return "\n\n```\n" + String(node.innerText ?? node.textContent).replace(/\n+$/, "").replace(/ /g, KEEP) + "\n```\n\n";
      case "BLOCKQUOTE": return "\n\n" + tidy(inner()).split("\n").map(line => "> " + line).join("\n") + "\n\n";
      case "UL": case "OL": {
        let out = "";
        let number = Number(node.getAttribute("start")) || 1;
        for (const child of childrenOf(node)) {
          if (child.nodeType !== 1 || child.tagName !== "LI") { out += render(child, pre); continue; }
          const lines = tidy(render(child, pre)).split("\n").filter(Boolean);
          if (!lines.length) continue;
          const marker = tag === "OL" ? number++ + ". " : "- ";
          out += "\n" + marker + lines.join("\n" + KEEP.repeat(marker.length));
        }
        return "\n\n" + out + "\n\n";
      }
      // A checkbox that is styled away (a CSS-only toggle) is not content.
      case "INPUT": return (node.type === "checkbox" || node.type === "radio") && style.opacity !== "0" ? (node.checked ? "[x] " : "[ ] ") : "";
      case "SELECT": return flat(node.selectedOptions?.[0]?.text ?? "");
      case "TABLE": {
        if (!isDataTable(node)) break;
        const rows = tableRows(node).map(row => row.cells.map(cell => flat(render(cell, false)).replace(/\|/g, "\\|")));
        if (!rows.length) return "";
        const width = Math.max(...rows.map(row => row.length));
        const line = row => "| " + Array.from({ length: width }, (_, i) => row[i] ?? "").join(" | ") + " |";
        return "\n\n" + [line(rows[0]), line(Array(width).fill("---")), ...rows.slice(1).map(line)].join("\n") + "\n\n";
      }
      default:
    }
    const text = inner();
    if (style.display.startsWith("inline") || style.display === "contents") return text;
    if (style.display === "table-cell") return text + " ";
    return PARAGRAPH.has(tag) ? "\n\n" + text + "\n\n" : "\n" + text + "\n";
  }

  let text;
  if (root.tagName === "INPUT" || root.tagName === "TEXTAREA") text = root.type === "password" ? "" : String(root.value ?? "");
  else if (format === "markdown") text = tidy(render(root, false).replace(/ {2,}/g, " ").replace(/\n /g, "\n")).replaceAll(KEEP, " ");
  else text = tidy(isFrame(root) ? frameMark(root) : plain(root));
  const end = Math.min(offset + maxChars, text.length);
  return { text: text.slice(offset, end), end, total: text.length };
}
