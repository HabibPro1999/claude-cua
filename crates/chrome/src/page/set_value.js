// Set the value of a form field, or of the one inside this element.
function (value) {
  let el = this;
  const editable = node => node && (node.tagName === "INPUT" || node.tagName === "TEXTAREA" || node.tagName === "SELECT" || node.isContentEditable);
  if (!editable(el)) el = el.querySelector?.("input, textarea, select, [contenteditable=''], [contenteditable='true']") ?? el;
  const fire = () => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const tag = el.tagName;
  if (tag === "SELECT") {
    const options = [...el.options];
    const wanted = String(value);
    const option = options.find(o => o.value === wanted) ?? options.find(o => o.text.trim() === wanted)
      ?? options.find(o => o.text.trim().toLowerCase().includes(wanted.toLowerCase()));
    if (!option) throw new Error("No option matches " + JSON.stringify(wanted) + ". Options: " + options.map(o => o.text.trim()).slice(0, 30).join(" | "));
    el.value = option.value;
    fire();
    return option.text.trim();
  }
  if (tag === "INPUT" && (el.type === "checkbox" || el.type === "radio")) {
    const want = /^(true|1|on|yes|checked)$/i.test(String(value));
    if (el.checked !== want) el.click();
    return el.checked;
  }
  if (tag === "INPUT" || tag === "TEXTAREA") {
    el.focus();
    const proto = tag === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, String(value));
    fire();
    return el.value;
  }
  if (el.isContentEditable) {
    el.focus();
    document.execCommand("selectAll");
    document.execCommand("insertText", false, String(value));
    return el.textContent;
  }
  throw new Error("setValue works on input, textarea, select, and contenteditable elements; this element is <" + tag.toLowerCase() + ">");
}
