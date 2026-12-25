// The offsets of what would scroll at a point, and of the page.
function (x, y) {
  let el = document.elementFromPoint(x, y);
  const canScroll = node => {
    if (!node || node === document.body || node === document.documentElement) return false;
    const style = getComputedStyle(node);
    return (/(auto|scroll|overlay)/.test(style.overflowY) && node.scrollHeight > node.clientHeight + 1)
      || (/(auto|scroll|overlay)/.test(style.overflowX) && node.scrollWidth > node.clientWidth + 1);
  };
  while (el && !canScroll(el)) el = el.parentElement;
  const target = el ?? document.scrollingElement ?? document.documentElement;
  return [Math.round(target.scrollLeft), Math.round(target.scrollTop), Math.round(scrollX), Math.round(scrollY)].join(",");
}
