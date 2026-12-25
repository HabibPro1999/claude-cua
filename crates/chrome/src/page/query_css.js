function (selector) {
  return deepAll(this && this.nodeType ? this : document, selector);
}
