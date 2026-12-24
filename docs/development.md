# Development

```sh
npm test            # unit tests
npm run e2e         # end-to-end through MCP: a local site in Chrome, plus Calculator on macOS
                    # (-- --only name,name  --no-apps  --show to print each step's output)
npm run e2e:background  # works in a Zenity dialog on a hidden workspace; you keep the focus
npm run e2e:omarchy   # takes focus in a temporary Zenity dialog, no Chrome needed
npm run e2e:takeover  # tab ownership between sessions, against the real extension
npm run e2e:shutdown  # session-end cleanup, against the real extension
npm run evals         # real model on the test pages (spends tokens; -- --only id --show)
```

GitHub Actions runs the unit tests on Linux and macOS. The other tests need a desktop.
To run `e2e:omarchy` without losing the focus, start a second `Hyprland` in a window, give it
a monitor with `hyprctl output create headless`, and pass its `HYPRLAND_INSTANCE_SIGNATURE`
and `WAYLAND_DISPLAY`.

The end-to-end test runs with Chrome in the background, which is the normal
condition for an agent.
