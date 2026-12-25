// Scroll with DOM operations, for tabs in the background: first a wheel event, for pages that
// handle it themselves, and then the nearest element around that can scroll.
function (dx, dy, x, y) {
  let el = this && this.nodeType === 1 ? this : document.elementFromPoint(x, y);
  const canScroll = node => {
    if (!node || node === document.body || node === document.documentElement) return false;
    const style = getComputedStyle(node);
    return (/(auto|scroll|overlay)/.test(style.overflowY) && node.scrollHeight > node.clientHeight + 1)
      || (/(auto|scroll|overlay)/.test(style.overflowX) && node.scrollWidth > node.clientWidth + 1);
  };
  const wheel = new WheelEvent("wheel", { deltaX: dx, deltaY: dy, deltaMode: 0, clientX: x, clientY: y, bubbles: true, cancelable: true, composed: true });
  const notHandled = (el ?? document.documentElement).dispatchEvent(wheel);
  if (!notHandled) return "handled by page";
  while (el && !canScroll(el)) el = el.parentElement;
  const target = el ?? document.scrollingElement ?? document.documentElement;
  const before = [target.scrollLeft, target.scrollTop];
  target.scrollBy({ left: dx, top: dy, behavior: "instant" });
  return [Math.round(target.scrollLeft - before[0]), Math.round(target.scrollTop - before[1])];
}
