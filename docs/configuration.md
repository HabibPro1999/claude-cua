# Configuration and measuring

## Settings

| Variable | Effect |
|---|---|
| `CLAUDE_CUA_VISUAL_CURSOR=1` | macOS: show the gliding cursor for app clicks (adds about 1.6 s per click) |
| `CLAUDE_CUA_OBU_SOCKET` | Use only this Open Browser Use socket (one profile) |
| `CLAUDE_CUA_OBU_SOCKET_DIR` | Look for host sockets in this directory instead of `/tmp/open-browser-use` |
| `CLAUDE_CUA_NATIVE_COMMAND` | macOS: use a different Open Computer Use program |
| `CLAUDE_CUA_NOTES_DIR` | Keep learned notes in this directory instead of `~/.config/claude-cua/notes` |
| `CLAUDE_CUA_NOTES=0` | Do not print or save notes |
| `CLAUDE_CUA_STATE_DIR` | Keep the session records in this directory instead of `~/.config/claude-cua/sessions` |
| `CLAUDE_CUA_LOG=0` | Do not write the call log |
| `CLAUDE_CUA_LOG_DIR` | Keep the call log in this directory instead of `~/.config/claude-cua/log` |
| `CLAUDE_CUA_LOG_CODE=1` | Also log the code of each call (the evals use this) |

## Measuring

Every `js` call leaves one line in `~/.config/claude-cua/log/calls.jsonl`: duration,
characters printed, images, the first line of an error, and counts of sleeps,
`evaluate` calls, coordinate clicks and waits, plus the hosts and apps it showed. It
holds no code and no page content. `claude-cua stats --days 7` prints a summary: time
per call, output per call, error rate, the share of time spent sleeping, and the most
frequent errors.

## Evals

```sh
cargo build --release && cargo run --release -p cua-evals -- --only read-table --show
```

This lets a real headless Claude Code (`claude -p`) do small tasks on the local test pages and,
on macOS, in Calculator, with the claude-cua that was just built. Each task is graded from the
answer and measured from the call log (js calls against a budget, seconds, characters printed,
errors). Results go to `crates/evals/results/`. It spends model tokens: one short conversation
for each task. `crates/evals/routing-check.md` is a plan-only check of the skill's guidance.
