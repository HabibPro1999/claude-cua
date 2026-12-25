function (needle, mode, flags, keep) {
  const normalize = s => String(s ?? "").replace(/\s+/g, " ").trim();
  const text = normalize(this.innerText ?? this.textContent);
  const hit = mode === "regex" ? new RegExp(needle, flags).test(text) : text.toLowerCase().includes(normalize(needle).toLowerCase());
  return hit === keep;
}
