// What the session offers besides JavaScript itself: output, timers, console, and the parts
// of Node.js that scripts for files use. `host` holds the functions that Rust provides.
host => {
  const define = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: false, writable: false, enumerable: false });
  const { inspect, write, image, sleep, files } = host;

  async function emitImage(value) {
    value = await value;
    if (typeof value === "string") {
      const match = /^data:image\/[^;,]+;base64,(.*)$/s.exec(value);
      if (!match) throw new Error("nodeRepl.emitImage accepts image bytes or a base64 image data URL");
      return image(match[1]);
    }
    const bytes = value?.bytes ?? value;
    if (!(bytes instanceof Uint8Array || bytes instanceof ArrayBuffer)) throw new Error("nodeRepl.emitImage received an unsupported value");
    image(new Uint8Array(bytes).toBase64());
  }
  const print = (...values) => write(values.map(value => inspect(value)).join(" "));
  define("nodeRepl", Object.freeze({ write: value => print(value), emitImage, cwd: host.directory, homeDir: host.home, tmpDir: host.temporary }));
  define("console", Object.freeze(Object.fromEntries(["log", "info", "warn", "error", "debug"].map(name => [name, print]))));

  // A timer ends with the call that is stopped, like every other wait.
  const timers = new Set();
  let nextTimer = 1;
  const start = (callback, delay, args, repeats) => {
    const id = nextTimer++;
    timers.add(id);
    const tick = async () => {
      do {
        try { await sleep(Math.max(0, Number(delay) || 0)); } catch { timers.delete(id); }
        if (!timers.has(id)) return;
        if (!repeats) timers.delete(id);
        await callback(...args);
      } while (repeats);
    };
    void tick();
    return id;
  };
  const stop = id => { timers.delete(id); };
  globalThis.setTimeout = (callback, delay, ...args) => start(callback, delay, args, false);
  globalThis.setInterval = (callback, delay, ...args) => start(callback, Math.max(1, Number(delay) || 0), args, true);
  globalThis.setImmediate = (callback, ...args) => start(callback, 0, args, false);
  globalThis.clearTimeout = globalThis.clearInterval = globalThis.clearImmediate = stop;

  const text = path => String(path?.href ? decodeURIComponent(path.pathname) : path);
  const encoding = options => (typeof options === "string" ? options : options?.encoding);
  const save = (path, content, append) =>
    ArrayBuffer.isView(content)
      ? files.writeBytes(text(path), new Uint8Array(content.buffer, content.byteOffset, content.byteLength).toBase64(), append)
      : files.writeText(text(path), String(content), append);
  const sync = {
    readFile(path, options) {
      const wanted = encoding(options);
      if (!wanted) return files.read(text(path));
      if (wanted === "base64") return files.read(text(path)).toBase64();
      if (!/^utf-?8$/i.test(wanted)) throw new Error(`Encoding ${wanted} is not available here. Use "utf8", "base64", or none for bytes.`);
      return files.readText(text(path));
    },
    writeFile: (path, content, options) => save(path, content, options?.flag === "a"),
    appendFile: (path, content) => save(path, content, true),
    mkdir: (path, options) => files.makeDirectory(text(path), Boolean(options?.recursive)),
    readdir: path => files.list(text(path)),
    stat(path) {
      const { size, mtimeMs, isDirectory } = files.status(text(path));
      return { size, mtimeMs, mtime: new Date(mtimeMs), isDirectory: () => isDirectory, isFile: () => !isDirectory };
    },
    unlink: path => files.remove(text(path), false, false),
    rm: (path, options) => files.remove(text(path), Boolean(options?.recursive), Boolean(options?.force)),
    copyFile: (from, to) => files.copy(text(from), text(to)),
    rename: (from, to) => files.rename(text(from), text(to)),
  };
  const promises = Object.fromEntries(Object.entries(sync).map(([name, run]) => [name, async (...args) => run(...args)]));
  promises.access = async path => { files.status(text(path)); };
  const fs = { ...Object.fromEntries(Object.entries(sync).map(([name, run]) => [`${name}Sync`, run])), existsSync: path => files.exists(text(path)), promises };

  const normalize = path => {
    const parts = [];
    for (const part of path.split("/")) {
      if (part === ".." && parts.length && parts.at(-1) !== "..") parts.pop();
      else if (part === ".." ? !path.startsWith("/") : part && part !== ".") parts.push(part);
    }
    return (path.startsWith("/") ? "/" : "") + parts.join("/") || ".";
  };
  const basename = (path, extension = "") => {
    const name = path.replace(/\/+$/, "").split("/").at(-1);
    return extension && name !== extension && name.endsWith(extension) ? name.slice(0, -extension.length) : name;
  };
  const path = {
    sep: "/", normalize, basename,
    join: (...parts) => normalize(parts.filter(Boolean).join("/")),
    resolve: (...parts) => normalize(parts.reduce((base, part) => (part.startsWith("/") ? part : `${base}/${part}`), host.directory)),
    dirname: path => path.replace(/\/+$/, "").replace(/\/?[^/]*$/, "") || (path.startsWith("/") ? "/" : "."),
    extname: path => /[^/](\.[^./]*)$/.exec(path)?.[1] ?? "",
    isAbsolute: path => path.startsWith("/"),
  };
  const os = { homedir: () => host.home, tmpdir: () => host.temporary, EOL: "\n" };

  const modules = { fs, "fs/promises": promises, path, os };
  define("require", name => {
    const found = modules[String(name).replace(/^node:/, "")];
    if (!found) throw new Error(`The module ${JSON.stringify(name)} is not available here. There are: ${Object.keys(modules).join(", ")}. Use the shell for anything else.`);
    return found;
  });
}
