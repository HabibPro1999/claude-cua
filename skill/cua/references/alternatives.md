# Interfaces that beat the UI

Read this when a task names a web product or a desktop app and you have not yet opened it.
The question is always the same: is there a way to do this without a screen?

## Web products

- **The product has an API or a CLI** (GitHub, Render, Resend, Cloudflare, OVH, Stripe,
  most developer tools). Use it when a key or a logged-in CLI is already there: look in
  the project's `.env`, the shell environment, and `gh auth status` style commands. It
  is the better way for reads, lists, bulk changes and anything you repeat.
- **Use the UI for what an API does not give**: first-time setup, creating the API key
  itself, billing pages, settings that exist only in the dashboard, and anything the
  user wants to watch.
- **A public page**: fetch it (the web fetch tool, or `curl -sL url`). Open it in Chrome
  only when it needs a login, needs JavaScript to show its content, or blocks fetches.
- **A page behind the user's login, read only**: bind the tab and read it with
  `tab.getMarkdown()` or `tab.getTable()`. That is one call, and no clicking.
- **The site's own JSON, from inside the logged-in tab.** Many dashboards load their
  data from a JSON endpoint. A `fetch` inside the page uses the user's session:
  `await tab.evaluate(() => fetch("/api/v1/services").then(r => r.json()))`.
  `tab.requests()` shows which endpoints the page itself calls, and `tab.responseBody(id)`
  returns what one of them answered, so the endpoint does not have to be guessed.
  Use it for reading only. A request that changes something is the same as clicking the
  button: it needs the user's consent first.

Do not look for an API key in the UI to avoid a few clicks. Creating or revealing a
key is an action with consequences; ask.

## Omarchy desktop

Use the app's own command or an Omarchy command when it covers the task.
Use `omarchy commands` or the relevant group's `--help` to check installed options.

| Task | Command |
|---|---|
| Open a file or directory | `xdg-open "$path"` |
| Launch the file manager or editor | `omarchy launch files` or `omarchy launch editor` |
| Inspect windows or the active window | `hyprctl -j clients` or `hyprctl -j activewindow` |
| Find files | `fd report` or `rg --files` |
| Clipboard text, when requested | `wl-paste --no-newline` or `printf '%s' "$text" \| wl-copy` |
| Set a reminder in 15 minutes | `omarchy reminder 15 "Call the accountant"` |
| Save a full-screen screenshot | `omarchy capture screenshot fullscreen save` |
| Read audio volume | `wpctl get-volume @DEFAULT_AUDIO_SINK@` |

For just one app use `app.getScreenshot()`. For a Chrome tab use `tab.getScreenshot()`.
The Chrome extension works independently of the desktop integration.

## macOS only

Many Apple apps and some others can be scripted. A script is one shell command, needs no
window, and does not take the user's focus. The first time a script controls an app,
macOS asks the user to allow it; tell the user to expect that prompt.

| Task | Command |
|---|---|
| Open a file, folder, URL or app | `open path`, `open -a "App Name"`, `open -R path` (show in Finder) |
| Find files | `mdfind -name "report"`, `mdfind "kMDItemContentType == com.adobe.pdf"`, `mdls path` |
| Clipboard | `pbpaste`, `printf '%s' "text" \| pbcopy` |
| Run a Shortcut | `shortcuts list`, `shortcuts run "Name" -i input.txt -o out.txt` |
| A notification | `osascript -e 'display notification "Done" with title "Build"'` |
| Volume | `osascript -e 'set volume output volume 30'` |
| Settings values | `defaults read com.apple.dock`, `defaults write …` (ask before writing) |
| New note | `osascript -e 'tell application "Notes" to make new note with properties {name:"Title", body:"<p>Text</p>"}'` |
| Read a note | `osascript -e 'tell application "Notes" to get plaintext of note "Title"'` |
| New reminder | `osascript -e 'tell application "Reminders" to make new reminder with properties {name:"Call the bank"}'` |
| Open reminders | `osascript -e 'tell application "Reminders" to get name of reminders whose completed is false'` |
| Mail draft (not sent) | `osascript -e 'tell application "Mail" to make new outgoing message with properties {subject:"Hi", content:"Text", visible:true}'` |
| Music | `osascript -e 'tell application "Music" to playpause'`, `… to get name of current track` |
| The page the user is looking at | `osascript -e 'tell application "Google Chrome" to get URL of active tab of front window'`, then `cua.getTab({ url })` |
| A screenshot of the whole screen | `screencapture -x /tmp/screen.png` |

Notes on these:

- Dates in AppleScript depend on the Mac's language. Build them from `current date`
  (`(current date) + 2 * days`) instead of writing a date string.
- A long script is easier in JavaScript: `osascript -l JavaScript -e '…'`.
- To see what an app can do, open its dictionary: `sdef /System/Applications/Notes.app | head -100`.
- AppleScript on large stores (all mails, all events) can take minutes. Narrow it with
  `whose`, or use the UI for one item.
- Sending a mail or a message from a script is still sending: ask first.
- Do not drive Chrome with AppleScript beyond reading the active tab's URL. `tab` is
  faster and works in the background.

## When the UI is the right choice anyway

- The app has no script interface, or the script interface does not reach the feature
  (most Electron apps, Xcode's UI, System Settings panes, third-party apps).
- The user wants to see it happen, or asked for it by name.
- You need to check how something looks.
- One small action in an app that is already open: a click can be simpler than a script.
