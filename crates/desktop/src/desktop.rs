//! Working in the windows of apps while the user keeps the focus.
//!
//! A window without focus gets element actions (AT-SPI), keys (Hyprland) and captures
//! (`grim`) where it is, also on a workspace that is not shown. Only the pointer and the
//! clipboard need the focus, because they are the user's own.

use crate::{
    clipboard::PasteFormat,
    compositor::{Compositor, Window},
    element::{FieldAccess, Point, Scroll, ScrollWith},
    error::{DesktopError, KeyError},
    focus::{FocusGuard, focus},
    keymap::Keymap,
    keys::{Chord, Stroke},
    live::{LiveWindow, Pressed},
    pointer::{Click, Pointer, in_layout},
    reader::{ReadError, Reader},
    session::Session,
    tools::Tools,
    view::View,
};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    time::Duration,
};
use tokio::time::sleep;

const READ_WITHIN: Duration = Duration::from_secs(20);
/// How much of a page one step scrolls, so that some of it stays in view.
const PAGE: f64 = 0.85;
/// `wtype` ends its keyboard at once, and some apps then miss the last key.
const SETTLE_KEYS: [&str; 2] = ["-s", "25"];
const POINTER: &str = "The pointer is the user's own";

/// The user's desktop.
#[derive(Debug)]
pub struct Desktop {
    compositor: Compositor,
    tools: Tools,
    keymap: Keymap,
    reader: Option<Reader>,
    /// The window that each app was last read or focused in, by lowercase class.
    observed: HashMap<String, Observed>,
    /// Hidden windows that Hyprland was asked to keep drawing.
    drawn: HashSet<String>,
}

#[derive(Debug)]
struct Observed {
    address: String,
    pid: i64,
    live: Option<LiveWindow>,
}

/// The window to work in, and where the user is.
struct Target {
    window: Window,
    active: Option<Window>,
}

impl Target {
    fn has_focus(&self) -> bool {
        self.active.as_ref().is_some_and(|active| active.address == self.window.address)
    }

    fn require_focus(&self, why: &'static str) -> Result<(), DesktopError> {
        if self.has_focus() { Ok(()) } else { Err(DesktopError::NotFocused(why)) }
    }
}

/// What a window showed when it was read.
#[derive(Debug)]
pub struct Observation<'a> {
    window: Window,
    others: Vec<String>,
    live: Result<&'a LiveWindow, NoTree>,
}

/// Why there are no elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoTree {
    /// The app does not describe this window.
    Absent,
    /// Accessibility does not work.
    Failed,
}

impl Observation<'_> {
    /// The window's elements, when the app describes them.
    #[must_use]
    pub fn window(&self) -> Option<&LiveWindow> {
        self.live.ok()
    }

    /// The state as the model reads it.
    #[must_use]
    pub fn render(&self, view: View) -> String {
        let Window { class, title, size: [width, height], focus_rank, .. } = &self.window;
        let place = if *focus_rank == 0 { "focused" } else { "background" };
        let mut out = format!("Hyprland {class} [{place}] {width}x{height}");
        if !self.others.is_empty() {
            let some: Vec<_> = self.others.iter().take(5).map(|title| format!("{title:?}")).collect();
            let more = if self.others.len() > 5 { ", …" } else { "" };
            // Writing to a String cannot fail.
            let _ = write!(out, "\nOther windows of this app: {}{more}", some.join(", "));
        }
        let _ = write!(out, "\nWindow: {title:?}, App: {class}.\n");
        match (self.live, view) {
            (Ok(live), View::Full) => out.push_str(&live.tree().render(view)),
            (Ok(live), View::Controls) => {
                out.push_str("(only the controls, under the structure they are in; text is left out)\n");
                out.push_str(&live.tree().render(view));
            }
            (Err(NoTree::Absent), _) => {
                out.push_str("No matching AT-SPI tree. Use app.getScreenshot() and keys; coordinates need app.focusWindow(title).");
            }
            (Err(NoTree::Failed), _) => {
                out.push_str("AT-SPI failed. Run cua.doctor() or use app.getScreenshot() and coordinates.");
            }
        }
        out
    }
}

/// Whether an app means this window by the name it gives it for accessibility.
///
/// Chromium adds to it: "Page - Google Chrome" becomes "Page - Audio playing - Google Chrome
/// - Profile name". Such a name counts only when no other window of the app fits it as well.
fn is_named(name: &str, title: &str, others: &[&str]) -> bool {
    let fits = |title: &str| {
        let Some((page, app)) = title.rfind(" - ").filter(|&cut| cut > 0).map(|cut| title.split_at(cut)) else { return false };
        let Some(rest) = name.strip_prefix(page) else { return false };
        let Some((note, profile)) = rest.rsplit_once(app) else { return false };
        (note.is_empty() || note.starts_with(" - ")) && (profile.is_empty() || profile.starts_with(" - "))
    };
    name == title || fits(title) && !others.iter().any(|other| other.len() >= title.len() && fits(other))
}

/// How often to repeat something that scrolls one page.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the number is between 1 and 100")]
fn whole_pages(pages: f64) -> usize {
    pages.round().clamp(1.0, 100.0) as usize
}

impl Desktop {
    /// The desktop of a session.
    #[must_use]
    pub fn new(session: Session) -> Self {
        Self {
            compositor: Compositor::new(session.clone()),
            tools: Tools::new(session),
            keymap: Keymap::default(),
            reader: None,
            observed: HashMap::new(),
            drawn: HashSet::new(),
        }
    }

    // ---- what is there ----

    /// The classes of the running apps, the most recently used first.
    ///
    /// # Errors
    /// When Hyprland does not answer.
    pub async fn apps(&self) -> Result<Vec<String>, DesktopError> {
        let mut seen = HashSet::new();
        let classes = self.compositor.windows().await?.into_iter().map(|window| window.class);
        Ok(classes.filter(|class| seen.insert(class.clone())).collect())
    }

    /// The windows of an app, the most recently used first.
    ///
    /// # Errors
    /// When the app has none.
    pub async fn windows(&self, app: &str) -> Result<Vec<Window>, DesktopError> {
        let mut windows = self.compositor.windows().await?;
        windows.retain(|window| window.class.eq_ignore_ascii_case(app));
        if windows.is_empty() { Err(DesktopError::NoApp(app.to_owned())) } else { Ok(windows) }
    }

    /// The window that has the focus.
    ///
    /// # Errors
    /// When Hyprland does not answer.
    pub async fn focused(&self) -> Result<Option<Window>, DesktopError> {
        self.compositor.focused().await
    }

    /// Read the most recently used window of an app.
    ///
    /// # Errors
    /// When the app has no window. A window that cannot be read is not an error: it still
    /// takes keys and can be captured.
    pub async fn observe(&mut self, app: &str) -> Result<Observation<'_>, DesktopError> {
        let mut windows = self.windows(app).await?;
        let window = windows.remove(0);
        if window.focus_rank != 0 {
            // An old picture is better than none.
            let _ = self.refresh(&window).await;
        }
        let own: Vec<_> = windows.iter().filter(|other| other.pid == window.pid).map(|other| other.title.as_str()).collect();
        let read = self.read(&window, &own).await;
        let failed = match &read {
            Err(ReadError::NoApp(_) | ReadError::NoWindow(_)) => NoTree::Absent,
            _ => NoTree::Failed,
        };
        let others = windows.into_iter().map(|other| other.title).collect();
        let observed = Observed { address: window.address.clone(), pid: window.pid, live: read.ok() };
        let observed = self.observed.entry(app.to_lowercase()).insert_entry(observed).into_mut();
        Ok(Observation { window, others, live: observed.live.as_ref().ok_or(failed) })
    }

    async fn read(&mut self, window: &Window, others: &[&str]) -> Result<LiveWindow, ReadError> {
        let reader = match self.reader.take() {
            Some(reader) => reader,
            None => Reader::connect().await?,
        };
        let pid = u32::try_from(window.pid).map_err(|_| ReadError::NoApp(0))?;
        let read = reader.read(pid, |name| is_named(name, &window.title, others), READ_WITHIN).await;
        // After a failure of the bus itself, the next read connects again.
        if !matches!(read, Err(ReadError::Bus(_))) {
            self.reader = Some(reader);
        }
        read
    }

    /// A picture of the app's window as PNG. With the focus, its open menus are in it.
    ///
    /// # Errors
    /// When the window is gone or cannot be captured.
    pub async fn screenshot(&mut self, app: &str) -> Result<Vec<u8>, DesktopError> {
        let target = self.target(app).await?;
        let Window { at: [x, y], size: [width, height], stable_id, .. } = &target.window;
        if target.has_focus() {
            return self.tools.run("grim", &["-s", "1", "-g", &format!("{x},{y} {width}x{height}"), "-"], None).await;
        }
        if stable_id.is_empty() {
            return Err(DesktopError::NotFocused("This Hyprland cannot capture a covered window"));
        }
        // An old picture is better than none.
        let _ = self.refresh(&target.window).await;
        self.tools.run("grim", &["-s", "1", "-T", stable_id, "-"], None).await
    }

    /// Have a hidden window draw itself before it is read.
    ///
    /// A window on a workspace that is not shown gets no frames: a web page in it stands
    /// still. Hyprland is asked to keep drawing it, until it closes, and a capture makes it
    /// draw once more now.
    async fn refresh(&mut self, window: &Window) -> Result<(), DesktopError> {
        let monitors = self.compositor.monitors().await?;
        if monitors.iter().any(|monitor| [&monitor.active_workspace, &monitor.special_workspace].contains(&&window.workspace)) {
            return Ok(());
        }
        let Window { address, stable_id, .. } = window;
        if !self.drawn.contains(address) {
            let keep = format!(r#"hl.dsp.window.set_prop({{ prop = "render_unfocused", value = "1", window = "address:{address}" }})"#);
            self.compositor.dispatch(&keep).await?;
            self.drawn.insert(address.clone());
        }
        if !stable_id.is_empty() {
            self.tools.run("grim", &["-s", "0.1", "-t", "ppm", "-T", stable_id, "/dev/null"], None).await?;
        }
        sleep(Duration::from_millis(80)).await;
        Ok(())
    }

    // ---- which window ----

    /// Give a window of an app the focus. This interrupts the user.
    ///
    /// # Errors
    /// When the title fits no window or several.
    pub async fn focus_window(&mut self, app: &str, title: &str) -> Result<String, DesktopError> {
        let windows = self.windows(app).await?;
        let wanted = title.to_lowercase();
        let mut matches: Vec<_> = windows.iter().filter(|window| window.title.to_lowercase() == wanted).collect();
        if matches.is_empty() {
            matches = windows.iter().filter(|window| window.title.to_lowercase().contains(&wanted)).collect();
        }
        let [window] = matches[..] else { return Err(DesktopError::Title { title: title.to_owned(), matches: matches.len() }) };
        self.compositor.dispatch(&focus(&window.address)).await?;
        sleep(Duration::from_millis(300)).await;
        let observed = Observed { address: window.address.clone(), pid: window.pid, live: None };
        self.observed.insert(app.to_lowercase(), observed);
        self.target(app).await?.require_focus(POINTER)?;
        Ok(window.title.clone())
    }

    /// The window that was last observed. An index or a coordinate must not reach another one.
    async fn target(&self, app: &str) -> Result<Target, DesktopError> {
        let windows = self.windows(app).await?;
        let observed = self.observed.get(&app.to_lowercase()).ok_or(DesktopError::Gone)?;
        let window = windows.into_iter().find(|window| window.address == observed.address && window.pid == observed.pid);
        Ok(Target { window: window.ok_or(DesktopError::Gone)?, active: self.compositor.focused().await? })
    }

    fn live(&self, app: &str) -> Result<&LiveWindow, DesktopError> {
        self.observed.get(&app.to_lowercase()).and_then(|observed| observed.live.as_ref()).ok_or(DesktopError::NoTree)
    }

    async fn keep_focus(&self, target: &Target) -> Option<FocusGuard> {
        FocusGuard::new(&self.compositor, &target.window, target.active.as_ref()).await
    }

    // ---- elements ----

    /// Click an element of the last observation.
    ///
    /// # Errors
    /// When the element is gone, or can only be clicked with the pointer and the window does
    /// not have the focus.
    pub async fn click(&mut self, app: &str, index: usize, click: Click) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        let live = self.live(app)?;
        let mut why = "Other buttons and multiple clicks use the pointer";
        if click == Click::default() {
            let _guard = self.keep_focus(&target).await;
            match live.tree().field_access(index) {
                Some(FieldAccess::Focus) => return focus_field(live, index).await,
                Some(FieldAccess::Value) if !target.has_focus() => return Err(DesktopError::FieldClick),
                _ if live.press(index).await? == Pressed::Done => return Ok(()),
                // Some controls have no action for it, such as a GTK 4 check box.
                _ => {
                    why = "This control cannot be pressed through accessibility (the keyboard may reach it: app.pressKey(\"Tab\"), then \"space\")";
                }
            }
        }
        target.require_focus(why)?;
        let monitors = self.compositor.monitors().await?;
        let scale = monitors.iter().find(|monitor| monitor.id == target.window.monitor).map_or(1.0, |monitor| monitor.scale);
        let point = live.tree().visible_center(index, scale).ok_or(DesktopError::NoPlace)?;
        self.point_and_click(target, point, None, click).await
    }

    /// Run an action that an element lists.
    ///
    /// # Errors
    /// When the element does not have it, or the app does not do it.
    pub async fn perform(&mut self, app: &str, index: usize, action: &str) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        let _guard = self.keep_focus(&target).await;
        Ok(self.live(app)?.perform(index, action).await?)
    }

    /// Replace what a field holds, or move a slider.
    ///
    /// # Errors
    /// When the element does not take the value.
    pub async fn set_value(&mut self, app: &str, index: usize, value: &str) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        let live = self.live(app)?;
        if live.tree().field_access(index) != Some(FieldAccess::Focus) {
            let _guard = self.keep_focus(&target).await;
            return Ok(live.set_value(index, value).await?);
        }
        // Chromium takes no text through accessibility, so it is typed over the old one.
        let value = value.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = value.split('\n').collect();
        if !target.has_focus() {
            // Refuses what the keyboard cannot type before the old text is gone.
            self.strokes(&value).await?;
        }
        let _guard = self.keep_focus(&target).await;
        focus_field(self.live(app)?, index).await?;
        self.send_chord(&target, "ctrl+a").await?;
        self.send_chord(&target, "BackSpace").await?;
        for (at, line) in lines.into_iter().enumerate() {
            if at > 0 {
                // A plain Return sends the message in a chat composer.
                self.send_chord(&target, "shift+Return").await?;
            }
            self.send_text(&target, line).await?;
        }
        Ok(())
    }

    /// Scroll at an element by pages.
    ///
    /// # Errors
    /// When nothing there scrolls in that direction.
    pub async fn scroll(&mut self, app: &str, index: usize, direction: Scroll, pages: f64) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        let pages = if pages.is_finite() { pages.max(0.1) } else { 1.0 };
        let live = self.live(app)?;
        match live.tree().scroll_with(index, direction) {
            Some(ScrollWith::Action { index, action }) => {
                for _ in 0..whole_pages(pages) {
                    live.perform(index, action).await?;
                }
                Ok(())
            }
            Some(ScrollWith::Bar { index, value, page }) => {
                let from = live.number(index).await.unwrap_or(value);
                let step = pages * page * PAGE;
                let wanted = if matches!(direction, Scroll::Up | Scroll::Left) { from - step } else { from + step };
                // The bar stops at its ends by itself.
                live.set_number(index, wanted.max(0.0).round()).await?;
                Ok(())
            }
            None if matches!(direction, Scroll::Left | Scroll::Right) => Err(DesktopError::NoSidewaysScroll),
            // The page keys scroll whatever the app has focused.
            None => {
                let key = if direction == Scroll::Up { "Page_Up" } else { "Page_Down" };
                for _ in 0..whole_pages(pages) {
                    self.send_chord(&target, key).await?;
                }
                Ok(())
            }
        }
    }

    // ---- keys ----

    /// Type a text where the app has its cursor.
    ///
    /// # Errors
    /// When the layout lacks a character and the window does not have the focus. Nothing is
    /// typed then.
    pub async fn type_text(&mut self, app: &str, text: &str) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        let _guard = self.keep_focus(&target).await;
        self.send_text(&target, text).await
    }

    /// Press a key or a chord, such as "Return" or "ctrl+s".
    ///
    /// # Errors
    /// When the key does not exist.
    pub async fn press_key(&mut self, app: &str, chord: &str) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        let _guard = self.keep_focus(&target).await;
        self.send_chord(&target, chord).await
    }

    async fn send_text(&mut self, target: &Target, text: &str) -> Result<(), DesktopError> {
        if text.is_empty() {
            return Ok(());
        }
        if target.has_focus() {
            return self.tools.run("wtype", &["-"], Some(text.as_bytes())).await.map(drop);
        }
        let strokes = self.strokes(text).await?;
        self.send(target, &strokes).await
    }

    async fn send_chord(&mut self, target: &Target, chord: &str) -> Result<(), DesktopError> {
        let chord: Chord = chord.parse()?;
        if target.has_focus() {
            let arguments: Vec<_> = chord.for_wtype().into_iter().chain(SETTLE_KEYS.map(str::to_owned)).collect();
            return self.tools.run("wtype", &arguments, None).await.map(drop);
        }
        let keyboard = self.compositor.keyboard().await?.ok_or(KeyError::NoKeyboard)?;
        let stroke = self.keymap.press(&self.tools, &keyboard, &chord).await?;
        self.send(target, &[stroke]).await
    }

    async fn strokes(&mut self, text: &str) -> Result<Vec<Stroke>, DesktopError> {
        let keyboard = self.compositor.keyboard().await?.ok_or(KeyError::NoKeyboard)?;
        self.keymap.type_text(&self.tools, &keyboard, text).await
    }

    async fn send(&self, target: &Target, strokes: &[Stroke]) -> Result<(), DesktopError> {
        if target.window.xwayland && target.active.as_ref().is_some_and(|active| active.xwayland) {
            return Err(DesktopError::X11Focus);
        }
        let dispatchers: Vec<_> = strokes.iter().map(|stroke| stroke.dispatcher(&target.window.address)).collect();
        self.compositor.dispatch_keys(&dispatchers).await
    }

    // ---- what needs the focus ----

    /// Click a point of the window, in the pixels of its screenshot.
    ///
    /// # Errors
    /// When the window does not have the focus, or the point is outside it.
    pub async fn click_at(&mut self, app: &str, point: Point, click: Click) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        self.point_and_click(target, point, None, click).await
    }

    /// Drag from one point of the window to another.
    ///
    /// # Errors
    /// When the window does not have the focus, or a point is outside it.
    pub async fn drag(&mut self, app: &str, from: Point, to: Point) -> Result<(), DesktopError> {
        let target = self.target(app).await?;
        self.point_and_click(target, from, Some(to), Click::default()).await
    }

    async fn point_and_click(&self, target: Target, from: Point, to: Option<Point>, click: Click) -> Result<(), DesktopError> {
        target.require_focus(POINTER)?;
        let start = in_layout(&target.window, from)?;
        let end = to.map(|to| in_layout(&target.window, to)).transpose()?;
        Pointer { compositor: self.compositor.clone(), window: target.window }.click(start, end, click).await
    }

    /// Paste a text, and put back what the user had copied.
    ///
    /// # Errors
    /// When the window does not have the focus, or the clipboard could not be put back.
    pub async fn paste(&mut self, app: &str, text: &str, format: PasteFormat) -> Result<(), DesktopError> {
        const WHY: &str = "A window reads the clipboard only while it has the focus";
        let target = self.target(app).await?;
        target.require_focus(WHY)?;
        let is_terminal = target.window.tags.iter().any(|tag| tag.trim_end_matches('*') == "terminal");
        let chord: Chord = if is_terminal { "ctrl+shift+v" } else { "ctrl+v" }.parse()?;
        self.tools
            .with_clipboard(text, format, async {
                self.target(app).await?.require_focus(WHY)?;
                self.tools.run("wtype", &chord.for_wtype(), None).await.map(drop)
            })
            .await
    }

    /// The text on the user's clipboard.
    ///
    /// # Errors
    /// When the clipboard cannot be read.
    pub async fn read_clipboard(&self) -> Result<String, DesktopError> {
        self.tools.read_clipboard().await
    }

    /// Replace what is on the user's clipboard.
    ///
    /// # Errors
    /// When the clipboard cannot be written.
    pub async fn write_clipboard(&self, text: &str) -> Result<(), DesktopError> {
        self.tools.write_clipboard(text).await
    }
}

/// Put the cursor of a Chromium or Electron app in a text field.
async fn focus_field(live: &LiveWindow, index: usize) -> Result<(), DesktopError> {
    live.perform(index, "activate").await?;
    sleep(Duration::from_millis(60)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_named, whole_pages};

    #[test]
    fn a_chromium_window_is_recognized_by_its_longer_name() {
        let inbox = "Inbox - Google Chrome";
        assert!(is_named(inbox, inbox, &[]));
        assert!(is_named("Inbox - Google Chrome - Sam Doe", inbox, &["Mail - Google Chrome"]));
        assert!(is_named("Inbox - Audio playing - Google Chrome - Sam - Doe", inbox, &[]));
        assert!(is_named("Inbox - Drafts - Google Chrome - Sam", "Inbox - Drafts - Google Chrome", &[inbox]));
    }

    #[test]
    fn another_window_is_not() {
        let inbox = "Inbox - Google Chrome";
        assert!(!is_named("Mail - Google Chrome - Sam", inbox, &[]));
        assert!(!is_named("Inbox 2 - Google Chrome - Sam", inbox, &[]));
        assert!(!is_named("Inbox - Drafts - Google Chrome - Sam", inbox, &["Inbox - Drafts - Google Chrome"]));
        assert!(!is_named("Inbox - Google Chrome - Sam", inbox, &[inbox]));
        assert!(!is_named("Report - copy", "Report", &[]));
    }

    #[test]
    fn at_least_one_page_is_scrolled() {
        assert_eq!([0.1, 1.4, 2.5, 1e9].map(whole_pages), [1, 1, 3, 100]);
    }
}
