function () {
  const el = this.nodeType === 1 ? this : this.parentElement;
  const rect = el.getBoundingClientRect();
  return {
    tag: el.tagName.toLowerCase(),
    visible: el.checkVisibility ? el.checkVisibility() && rect.width > 0 && rect.height > 0 : rect.width > 0 && rect.height > 0,
    enabled: !el.disabled && el.getAttribute("aria-disabled") !== "true",
    checked: el.checked ?? (el.getAttribute("aria-checked") === "true"),
    value: typeof el.value === "string" ? el.value : null,
    text: String(el.innerText ?? el.textContent ?? ""),
    box: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
    isFileInput: el.tagName === "INPUT" && el.type === "file",
  };
}
