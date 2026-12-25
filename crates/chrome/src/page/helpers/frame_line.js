// The line that stands for a frame of another site in the text of a page.
const frameLine = el => "[frame: " + (el.getAttribute("title") || el.getAttribute("name") || el.src || "no name").slice(0, 120) + "]";
