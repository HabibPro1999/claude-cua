# Third-party notices

## open-computer-use

On macOS, claude-cua starts the Open Computer Use runtime, which is installed separately. The
JavaScript session in `crates/repl` and the list of apps in `crates/mac/src/apps.rs` follow
the design of its Node.js adapter.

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

claude-cua talks to the Open Browser Use Chrome extension and native host over their
documented socket protocol (MIT, https://github.com/iFurySt/open-browser-use, Copyright (c)
2026 Leo, same license text as above).

`crates/chrome/src/profiles.rs` adapts the profile lookup of the `open-browser-use` CLI
(`resolveProfileForInstanceID`: find the instance id of the extension in the extension
storage of each profile) to Rust.
