// The element that has the focus, through open shadow roots and the frames this page may
// read. When the focus is in a frame of another site, this is the frame's element.
const focused = () => {
  let el = document.activeElement;
  for (;;) {
    let inner = el?.shadowRoot?.activeElement ?? null;
    if (!inner && (el?.tagName === "IFRAME" || el?.tagName === "FRAME")) { try { inner = el.contentDocument?.activeElement ?? null; } catch { /* another site */ } }
    if (!inner) return el ?? document.body;
    el = inner;
  }
};
