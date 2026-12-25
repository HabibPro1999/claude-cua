// `URL` and `URLSearchParams`, as browsers have them. Rust takes addresses and queries apart.
({ url: host }) => {
  class URLSearchParams {
    #pairs;
    #changed = () => {};
    constructor(from = "", changed) {
      if (typeof from === "string") this.#pairs = host.readQuery(from.replace(/^\?/, ""));
      else this.#pairs = (from[Symbol.iterator] ? [...from] : Object.entries(from)).map(pair => [...pair].map(String));
      if (changed) this.#changed = changed;
    }
    get size() { return this.#pairs.length; }
    get(name) { return this.#pairs.find(([key]) => key === String(name))?.[1] ?? null; }
    getAll(name) { return this.#pairs.filter(([key]) => key === String(name)).map(([, value]) => value); }
    has(name) { return this.#pairs.some(([key]) => key === String(name)); }
    append(name, value) { this.#replace([...this.#pairs, [String(name), String(value)]]); }
    delete(name) { this.#replace(this.#pairs.filter(([key]) => key !== String(name))); }
    set(name, value) {
      const first = this.#pairs.findIndex(([key]) => key === String(name));
      if (first < 0) return this.append(name, value);
      const kept = this.#pairs.filter(([key], at) => at <= first || key !== String(name));
      this.#replace(kept.with(first, [String(name), String(value)]));
    }
    sort() { this.#replace(this.#pairs.toSorted(([a], [b]) => (a < b ? -1 : Number(a > b)))); }
    forEach(callback) { for (const [name, value] of this) callback(value, name, this); }
    keys() { return this.#pairs.map(([name]) => name).values(); }
    values() { return this.#pairs.map(([, value]) => value).values(); }
    entries() { return this.#pairs.map(pair => [...pair]).values(); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return host.writeQuery(this.#pairs); }
    #replace(pairs) {
      this.#pairs = pairs;
      this.#changed(this.toString());
    }
  }

  class URL {
    #parts;
    #query;
    constructor(address, base) { this.#take(host.parse(String(address), base === undefined ? null : String(base))); }
    static canParse(address, base) { return URL.parse(address, base) !== null; }
    static parse(address, base) {
      try { return new URL(address, base); } catch { return null; }
    }
    get searchParams() { return this.#query; }
    toString() { return this.href; }
    toJSON() { return this.href; }
    #take(parts) {
      this.#parts = parts;
      this.#query = new URLSearchParams(parts.search, query => { this.#parts = host.change(this.#parts.href, "search", query); });
    }
    static {
      for (const name of ["href", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"]) {
        Object.defineProperty(URL.prototype, name, {
          get() { return this.#parts[name]; },
          set(value) { this.#take(host.change(this.#parts.href, name, String(value))); },
        });
      }
      Object.defineProperty(URL.prototype, "origin", { get() { return this.#parts.origin; } });
    }
  }

  for (const [name, value] of Object.entries({ URL, URLSearchParams })) Object.defineProperty(globalThis, name, { value });
}
