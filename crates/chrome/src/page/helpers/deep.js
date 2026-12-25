// Every tree that a query must look in: the start node, the open shadow roots under it, and
// the documents of the frames under it that this page may read. Frames of another site run in
// other processes, and the query runs there by itself.
const frameDocument = el => { try { return el.contentDocument ?? null; } catch { return null; } };
const rootsOf = start => {
  const roots = [start];
  for (let i = 0; i < roots.length && roots.length < 300; i++) {
    const root = roots[i];
    const walker = (root.ownerDocument ?? root).createTreeWalker(root, 1);
    for (let el = root.nodeType === 1 ? root : walker.nextNode(); el; el = walker.nextNode()) {
      if (el.shadowRoot) roots.push(el.shadowRoot);
      else if (el.tagName === "IFRAME" || el.tagName === "FRAME") { const doc = frameDocument(el); if (doc) roots.push(doc); }
    }
  }
  return roots;
};
const deepAll = (start, selector) => rootsOf(start).flatMap(root => [...root.querySelectorAll(selector)]);
