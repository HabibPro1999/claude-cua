# Third-party notices

## open-computer-use

claude-cua depends on the `open-computer-use` npm package for its Linux and macOS
runtimes, and adapts parts of its Node adapter:

- `src/repl/session.mjs` — `PersistentJavaScriptSession` and output helpers
- `src/repl/worker-session.mjs` — `WorkerJavaScriptSession`
- `src/backends/native.mjs` — `JsonLinePeer`
- `src/apps/app.mjs` — `parseListApps`

Source: https://github.com/iFurySt/open-codex-computer-use

```
MIT License

Copyright (c) 2026 Leo

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## open-browser-use

claude-cua talks to the Open Browser Use Chrome extension and native host over
their documented socket protocol (MIT, https://github.com/iFurySt/open-browser-use,
Copyright (c) 2026 Leo, same license text as above). The `open-browser-use-sdk`
dependency was removed; the socket client in `src/backends/browser.mjs` is original.

`src/backends/profiles.mjs` adapts the profile lookup of the `open-browser-use` CLI
(`resolveProfileForInstanceID`: find the extension instance id in each profile's
extension storage) to JavaScript.
