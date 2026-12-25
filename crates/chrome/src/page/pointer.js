// Mouse input as DOM events, for tabs in the background: Chrome renders no frames for them,
// and delivers no mouse input of the DevTools protocol.
function (kind, x, y, button, clickCount, modifiers) {
  const el = this.nodeType === 1 ? this : this.parentElement;
  const code = { left: 0, middle: 1, right: 2 }[button] ?? 0;
  const mask = { left: 1, middle: 4, right: 2 }[button] ?? 1;
  const base = { bubbles: true, cancelable: true, composed: true, view: window, clientX: x, clientY: y, screenX: x, screenY: y,
    altKey: Boolean(modifiers & 1), ctrlKey: Boolean(modifiers & 2), metaKey: Boolean(modifiers & 4), shiftKey: Boolean(modifiers & 8) };
  const pointer = (type, extra = {}) => el.dispatchEvent(new PointerEvent(type, { ...base, pointerId: 1, pointerType: "mouse", isPrimary: true, ...extra }));
  const mouse = (type, extra = {}) => el.dispatchEvent(new MouseEvent(type, { ...base, ...extra }));
  pointer("pointerover"); mouse("mouseover");
  pointer("pointerenter", { bubbles: false }); mouse("mouseenter", { bubbles: false });
  pointer("pointermove"); mouse("mousemove");
  if (kind === "hover") return true;
  for (let i = 1; i <= clickCount; i++) {
    const pointerDown = pointer("pointerdown", { button: code, buttons: mask });
    const mouseDown = pointerDown && mouse("mousedown", { button: code, buttons: mask, detail: i });
    if (mouseDown && i === 1) {
      const focusable = el.closest("input, textarea, select, button, a[href], [tabindex], [contenteditable=''], [contenteditable='true']");
      if (focusable) focusable.focus({ preventScroll: true });
      else if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur();
    }
    pointer("pointerup", { button: code, buttons: 0 });
    mouse("mouseup", { button: code, buttons: 0, detail: i });
    if (code === 0) mouse("click", { button: 0, buttons: 0, detail: i });
    else if (code === 2) mouse("contextmenu", { button: 2, buttons: 0, detail: i });
    else mouse("auxclick", { button: 1, buttons: 0, detail: i });
  }
  if (code === 0 && clickCount >= 2) mouse("dblclick", { button: 0, buttons: 0, detail: 2 });
  return true;
}
