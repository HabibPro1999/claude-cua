// The table that this element is, is in or holds; the largest one if there are several.
function (maxRows) {
  const SELECTOR = "table, [role=table], [role=grid], [role=treegrid]";
  const scope = this && this.nodeType === 1 ? this : null;
  const found = scope ? (scope.closest(SELECTOR) ? [scope.closest(SELECTOR)] : deepAll(scope, SELECTOR)) : deepAll(document, SELECTOR);
  const tables = found.filter(table => table.getAttribute("role") !== "presentation" && !table.querySelector("table") && table.checkVisibility?.() !== false)
    .map(table => ({ table, rows: tableRows(table) })).filter(entry => entry.rows.length);
  if (!tables.length) throw new Error("No table here. Use getText() or getMarkdown() for content that is not a <table> or an ARIA grid.");
  const size = entry => entry.rows.length * Math.max(...entry.rows.map(row => row.cells.length));
  const best = tables.reduce((a, b) => (size(b) > size(a) ? b : a));
  const headerAt = best.rows.findIndex(row => row.header);
  const body = best.rows.filter((row, i) => i !== headerAt);
  return {
    tables: tables.length,
    caption: String(best.table.caption?.innerText ?? best.table.getAttribute("aria-label") ?? "").replace(/\s+/g, " ").trim(),
    headers: headerAt >= 0 ? best.rows[headerAt].cells.map(cellText) : [],
    rows: body.slice(0, maxRows).map(row => row.cells.map(cellText)),
    totalRows: body.length,
  };
}
