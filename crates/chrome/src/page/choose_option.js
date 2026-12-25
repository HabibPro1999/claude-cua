// Choose an <option>. In a closed <select> it has no box, so it cannot be clicked, and choosing
// it is what a click on it means.
function () {
  const select = this.tagName === "OPTION" ? this.closest("select") : null;
  if (!select || this.disabled || select.disabled) return false;
  if (select.multiple) this.selected = !this.selected;
  else if (!this.selected) this.selected = true;
  else return true;
  select.dispatchEvent(new Event("input", { bubbles: true }));
  select.dispatchEvent(new Event("change", { bubbles: true }));
  return true;
}
