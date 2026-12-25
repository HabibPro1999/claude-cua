// The visible rows of a <table> or of an ARIA table or grid.
const cellText = el => String(el.innerText ?? el.textContent ?? "").replace(/\s+/g, " ").trim();
const tableRows = table => {
  const native = table.tagName === "TABLE";
  const rows = native ? [...table.rows] : [...table.querySelectorAll("[role=row]")];
  return rows.filter(row => row.checkVisibility?.() !== false).map(row => {
    const cells = native ? [...row.cells] : [...row.querySelectorAll("[role=columnheader], [role=rowheader], [role=gridcell], [role=cell]")];
    return { header: cells.length > 0 && cells.every(cell => cell.tagName === "TH" || cell.getAttribute("role") === "columnheader"), cells };
  }).filter(row => row.cells.length);
};
