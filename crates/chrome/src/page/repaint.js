// Change one pixel in a way that nobody sees, so that Chrome draws the page once more.
() => {
  const pixel = document.createElement("i");
  pixel.style.cssText = "all: initial; position: fixed; left: 0; top: 0; width: 1px; height: 1px; background: #00000001; pointer-events: none; z-index: 2147483647";
  document.documentElement.append(pixel);
  setTimeout(() => pixel.remove(), 100);
}
