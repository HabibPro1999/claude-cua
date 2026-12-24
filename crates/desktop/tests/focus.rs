//! What takes the focus, and giving it back. The windows are this test's own, but it uses
//! the pointer and the clipboard, so run it in a second Hyprland:
//! `cargo test -p cua-desktop --test focus -- --ignored`
//!
//! Needs GTK 4 for Python.

use cua_desktop::{Button, Click, Desktop, DesktopError, PasteFormat, Point, Scroll, Session, View};
use std::{
    error::Error,
    fs,
    path::PathBuf,
    process::{Child, Command},
    time::Duration,
};
use tokio::time::sleep;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A window of the test and what it reported.
struct TestWindow {
    id: &'static str,
    events: PathBuf,
    process: Child,
}

impl TestWindow {
    async fn open(session: &Session, id: &'static str) -> Outcome<Self> {
        let events = std::env::temp_dir().join(format!("{id}-{}", std::process::id()));
        fs::write(&events, "")?;
        let program = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/window.py");
        let process = Command::new("python3").arg(program).arg(id).arg(&events).envs(session.variables()).spawn()?;
        let window = Self { id, events, process };
        window.reports("ready").await?;
        sleep(Duration::from_millis(500)).await;
        Ok(window)
    }

    fn log(&self) -> String {
        fs::read_to_string(&self.events).unwrap_or_default()
    }

    /// Wait until the window reported an event.
    async fn reports(&self, event: &str) -> Outcome {
        for _ in 0..40 {
            if self.log().lines().any(|line| line == event) {
                return Ok(());
            }
            sleep(Duration::from_millis(50)).await;
        }
        Err(format!("{event:?} did not happen. {} reported:\n{}", self.id, self.log()).into())
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_file(&self.events);
    }
}

/// The index of the element whose line holds a text, in a fresh observation.
async fn find(desktop: &mut Desktop, app: &str, text: &str) -> Outcome<usize> {
    let state = desktop.observe(app).await?.render(View::Full);
    let line = state.lines().skip(2).find(|line| line.contains(text)).ok_or_else(|| format!("no {text:?} in:\n{state}"))?;
    Ok(line.trim_start().split(' ').next().unwrap_or_default().parse()?)
}

const WORK: &str = "org.claude_cua.work";
const USER: &str = "org.claude_cua.user";

#[tokio::test]
#[ignore = "takes the focus, the pointer and the clipboard"]
async fn uses_the_pointer_and_the_clipboard_with_the_focus() -> Outcome {
    let session = Session::find().ok_or("no Hyprland session")?;
    let mut desktop = Desktop::new(session.clone());
    let window = TestWindow::open(&session, WORK).await?;
    desktop.focus_window(WORK, "test window").await?;

    let pad = Point { x: 100.0, y: 100.0 };
    desktop.click_at(WORK, pad, Click::default()).await?;
    window.reports("click 1 x1").await?;
    desktop.click_at(WORK, pad, Click { button: Button::Right, count: 1 }).await?;
    window.reports("click 3 x1").await?;
    sleep(Duration::from_millis(600)).await;
    desktop.click_at(WORK, pad, Click { count: 2, ..Click::default() }).await?;
    window.reports("click 1 x2").await?;
    desktop.drag(WORK, Point { x: 60.0, y: 80.0 }, Point { x: 160.0, y: 110.0 }).await?;
    window.reports("drag 100,30").await?;
    let outside = desktop.click_at(WORK, Point { x: 9e4, y: 1.0 }, Click::default()).await;
    assert!(matches!(outside, Err(DesktopError::Outside)));

    // GTK 4 offers no action for a check box, so this goes through the pointer.
    let check = find(&mut desktop, WORK, "check box Accept").await?;
    desktop.click(WORK, check, Click::default()).await?;
    window.reports("check True").await?;

    let entry = find(&mut desktop, WORK, " text").await?;
    desktop.set_value(WORK, entry, "").await?;
    desktop.click(WORK, entry, Click::default()).await?;
    desktop.type_text(WORK, "first").await?;
    desktop.press_key(WORK, "ctrl+a").await?;
    // With ctrl still held, "w" would close the window.
    desktop.type_text(WORK, "new wide é").await?;
    window.reports("entry new wide é").await?;

    desktop.write_clipboard("what the user copied").await?;
    desktop.press_key(WORK, "ctrl+a").await?;
    desktop.paste(WORK, "pasted €", PasteFormat::Text).await?;
    window.reports("entry pasted €").await?;
    assert_eq!(desktop.read_clipboard().await?, "what the user copied");
    Ok(())
}

#[tokio::test]
#[ignore = "takes the focus"]
async fn gives_the_focus_back_when_an_action_opens_a_dialog() -> Outcome {
    let session = Session::find().ok_or("no Hyprland session")?;
    let mut desktop = Desktop::new(session.clone());
    let work = TestWindow::open(&session, WORK).await?;
    let user = TestWindow::open(&session, USER).await?;
    desktop.focus_window(USER, "test window").await?;
    let own = desktop.focused().await?.ok_or("no focused window")?.address;

    let button = find(&mut desktop, WORK, "Open dialog").await?;
    desktop.click(WORK, button, Click::default()).await?;
    work.reports("dialog").await?;
    sleep(Duration::from_millis(400)).await;
    assert_eq!(desktop.windows(WORK).await?.len(), 2);
    assert_eq!(desktop.focused().await?.map(|window| window.address), Some(own), "the dialog kept the focus");

    // Typing goes to the window that was named, not to the one with the focus.
    desktop.type_text(WORK, "hello").await?;
    work.reports("entry hello").await?;
    assert_eq!(user.log().lines().collect::<Vec<_>>(), ["ready"], "the user's window got input");
    Ok(())
}

#[tokio::test]
#[ignore = "opens a window"]
async fn scrolls_a_pane_by_its_scroll_bar() -> Outcome {
    let session = Session::find().ok_or("no Hyprland session")?;
    let mut desktop = Desktop::new(session.clone());
    let window = TestWindow::open(&session, "org.claude_cua.scroll").await?;
    let row = find(&mut desktop, window.id, "Row 0").await?;
    desktop.scroll(window.id, row, Scroll::Down, 1.0).await?;
    desktop.scroll(window.id, row, Scroll::Down, 50.0).await?;
    desktop.scroll(window.id, row, Scroll::Up, 50.0).await?;
    window.reports("scroll 0").await?;
    let positions: Vec<i32> = window.log().lines().filter_map(|line| line.strip_prefix("scroll ")?.parse().ok()).collect();
    assert!(positions.first() < positions.iter().max() && positions.last() == Some(&0), "{positions:?}");
    Ok(())
}
