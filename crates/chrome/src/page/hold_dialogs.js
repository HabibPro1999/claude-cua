// Answer alert, confirm and prompt without a dialog. Chrome shows no dialog of a tab in the
// background, so a real one would freeze the page until the user opens the tab. Each one is
// logged, and answered with the next decision in the queue or dismissed.
//
// The answers are the agent's, so they end at a time (in ms since the epoch) that moves on while
// the agent works in the page. After it the browser's own dialogs are back: the user must never
// click Delete in a tab that the agent used, and have a silent "no" for an answer.
function (until) {
  const known = window.__claudeCuaDialogs;
  if (known) { known.hold(until); return; }
  const native = { alert: window.alert, confirm: window.confirm, prompt: window.prompt };
  const state = { log: [], next: [], until: 0 };
  // A frame that this page may read follows the page's own time limit.
  const limit = () => { try { return Math.max(state.until, window.top.__claudeCuaDialogs?.until ?? 0); } catch { return state.until; } };
  const decide = (type, args) => {
    if (Date.now() > limit()) return native[type].apply(window, args);
    const [message, defaultValue] = args;
    const rule = state.next.shift() ?? { accept: false };
    const accept = type === "alert" || Boolean(rule.accept);
    const result = type === "prompt" ? (accept ? String(rule.promptText ?? defaultValue ?? "") : null) : type === "confirm" ? accept : undefined;
    state.log.push({ type, message: String(message ?? ""), accepted: accept, ...(type === "prompt" ? { result } : {}), time: Date.now() });
    if (state.log.length > 50) state.log.shift();
    return result;
  };
  const ours = {
    alert: function alert(...args) { decide("alert", args); },
    confirm: function confirm(...args) { return decide("confirm", args); },
    prompt: function prompt(...args) { return decide("prompt", args); },
  };
  state.hold = time => {
    state.until = time;
    for (const type of Object.keys(ours)) if (window[type] === native[type]) window[type] = ours[type];
  };
  state.release = () => {
    state.until = 0;
    state.log.length = 0;
    state.next.length = 0;
    for (const type of Object.keys(ours)) if (window[type] === ours[type]) window[type] = native[type];
    for (let i = 0; i < window.frames.length; i++) { try { window.frames[i].__claudeCuaDialogs?.release(); } catch { /* another origin: its time limit ends it */ } }
  };
  Object.defineProperty(window, "__claudeCuaDialogs", { value: state });
  state.hold(until);
}
