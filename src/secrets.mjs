// States and page text are printed into the conversation and stay in its transcript.
// Keys and tokens that a page shows are therefore masked in what the observation
// methods print and return. Code that needs the value reads it on purpose, with
// locator.inputValue() or tab.evaluate(), and uses it without printing it.

// Formats that are secrets by their shape.
const KNOWN = new RegExp([
  "sk-[A-Za-z0-9_-]{20,}", "re_[A-Za-z0-9_]{20,}", "rnd_[A-Za-z0-9]{20,}", "whsec_[A-Za-z0-9+/=_-]{20,}",
  "gh[pousr]_[A-Za-z0-9]{30,}", "github_pat_[A-Za-z0-9_]{30,}", "glpat-[A-Za-z0-9_-]{20,}", "xox[abprs]-[A-Za-z0-9-]{20,}",
  "AKIA[0-9A-Z]{16}", "AIza[0-9A-Za-z_-]{35}", "eyJ[A-Za-z0-9_-]{15,}\\.eyJ[A-Za-z0-9_-]{15,}\\.[A-Za-z0-9_-]{10,}",
].map(pattern => `\\b${pattern}`).join("|"), "g");
const PRIVATE_KEY = /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----|$)/g;
// user:password@ in a connection string.
const URL_PASSWORD = /(\b[a-z][a-z0-9+.-]*:\/\/[^\s:/@]+:)([^\s@/]{3,})(@)/gi;

const hidden = text => `‹secret hidden: ${text.length} characters›`;

/** Text with keys, tokens, private keys and URL passwords replaced by a note of their length. */
export function maskSecrets(text) {
  if (typeof text !== "string" || text.length < 16) return text;
  return text.replace(PRIVATE_KEY, hidden).replace(KNOWN, hidden).replace(URL_PASSWORD, (_, before, password, after) => `${before}${hidden(password)}${after}`);
}

/**
 * True for the value of a form field that is most likely a key or a token: one long
 * run of letters and digits, mixed, with no spaces. Only for field values: in running
 * text the same shape is often a commit or an id.
 */
export function looksLikeToken(value) {
  const text = String(value ?? "").trim();
  // Not a sentence, a URL, or a path.
  if (text.length < 32 || /\s/.test(text) || /^[a-z][a-z0-9+.-]*:\/\//i.test(text) || /^[/~.]/.test(text)) return false;
  return /^[A-Za-z0-9_\-+/=]+$/.test(text) && /\d/.test(text) && /[a-z]/i.test(text);
}

/** A field value as a state may show it. */
export function maskFieldValue(value) {
  return looksLikeToken(value) ? `‹secret hidden: ${String(value).trim().length} characters; read it with locator.inputValue()›` : maskSecrets(value);
}
