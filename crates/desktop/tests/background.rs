//! Works in a temporary GTK dialog on a workspace that is not shown, while the user's window
//! keeps the focus. Needs a Hyprland session and zenity:
//! `cargo test -p cua-desktop --test background -- --ignored`

use cua_desktop::{Click, Desktop, DesktopError, PasteFormat, Point, Session, View};
use std::{error::Error, fs, path::PathBuf, process::Command, time::Duration};
use tokio::time::sleep;

const APP: &str = "zenity";
const WORKSPACE: &str = "special:claude-cua-test";

/// The dialog, which writes what was entered into a file when it is confirmed.
struct Dialog {
    title: String,
    output: PathBuf,
}

impl Dialog {
    fn open(session: &Session) -> Result<Self, Box<dyn Error>> {
        let title = format!("claude-cua background test {}", std::process::id());
        let output = std::env::temp_dir().join(format!("claude-cua-background-{}", std::process::id()));
        let file = output.display();
        let zenity = format!("LC_ALL=C.UTF-8 zenity --entry --title '{title}' --text 'Test value' --timeout 30");
        // The file is complete when the dialog has closed.
        let command = format!("{zenity} > {file}.part; mv {file}.part {file}");
        let dispatcher = format!(r#"hl.dsp.exec_cmd("{command}", {{ workspace = "{WORKSPACE} silent" }})"#);
        let status = Command::new("hyprctl").args(["dispatch", &dispatcher]).envs(session.variables()).output()?;
        assert!(status.status.success());
        Ok(Self { title, output })
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        // The title is unique to this process.
        let _ = Command::new("pkill").args(["-f", &format!("zenity --entry --title {}", self.title)]).status();
        let _ = fs::remove_file(&self.output);
    }
}

/// The state once it holds what `wanted` looks for, and the index in front of that line.
async fn wait_for(desktop: &mut Desktop, wanted: impl Fn(&str) -> bool) -> Result<usize, Box<dyn Error>> {
    let mut state = String::new();
    for _ in 0..30 {
        state = desktop.observe(APP).await?.render(View::Full);
        let index = state.lines().find(|line| wanted(line)).and_then(|line| line.trim_start().split(' ').next()?.parse().ok());
        if let Some(index) = index {
            return Ok(index);
        }
        sleep(Duration::from_millis(100)).await;
    }
    Err(format!("not found in:\n{state}").into())
}

#[tokio::test]
#[ignore = "opens a dialog on the desktop"]
async fn works_in_a_hidden_window_while_the_user_keeps_the_focus() {
    let session = Session::find().expect("a running Hyprland session");
    let mut desktop = Desktop::new(session.clone());
    assert!(!desktop.apps().await.unwrap().contains(&APP.to_owned()), "close other Zenity dialogs first");
    let before = desktop.focused().await.unwrap().map(|window| window.address);
    let dialog = Dialog::open(&session).unwrap();

    let mut window = None;
    for _ in 0..50 {
        sleep(Duration::from_millis(100)).await;
        window = desktop.windows(APP).await.ok().and_then(|mut windows| windows.pop());
        if window.is_some() {
            break;
        }
    }
    let window = window.expect("the dialog did not open");
    assert_eq!((window.title.as_str(), window.workspace.name.as_str()), (dialog.title.as_str(), WORKSPACE));

    let is_field = |line: &str| [" text", " entry"].iter().any(|role| line.contains(role));
    wait_for(&mut desktop, |line| line.contains("button OK")).await.unwrap();
    let controls = desktop.observe(APP).await.unwrap().render(View::Controls);
    assert!(controls.contains("button OK") && !controls.contains("label Test"), "{controls}");

    desktop.type_text(APP, "typed 1+1=2").await.unwrap();
    wait_for(&mut desktop, |line| line.contains("typed 1+1=2")).await.unwrap();
    desktop.press_key(APP, "ctrl+a").await.unwrap();
    desktop.press_key(APP, "BackSpace").await.unwrap();
    let field = wait_for(&mut desktop, |line| is_field(line) && !line.contains("typed")).await.unwrap();
    desktop.set_value(APP, field, "Omarchy é").await.unwrap();
    wait_for(&mut desktop, |line| line.contains("Omarchy é")).await.unwrap();

    let picture = desktop.screenshot(APP).await.unwrap();
    assert_eq!(&picture[1..4], b"PNG");
    let width = i32::from_be_bytes(picture[16..20].try_into().unwrap());
    assert_eq!(width, window.size[0]);

    // The pointer and the clipboard stay the user's.
    let click = desktop.click_at(APP, Point { x: 5.0, y: 5.0 }, Click::default()).await;
    assert!(matches!(click, Err(DesktopError::NotFocused(_))));
    let paste = desktop.paste(APP, "x", PasteFormat::Text).await;
    assert!(matches!(paste, Err(DesktopError::NotFocused(_))));

    let confirm = wait_for(&mut desktop, |line| line.contains("button OK")).await.unwrap();
    desktop.click(APP, confirm, Click::default()).await.unwrap();
    for _ in 0..30 {
        if dialog.output.exists() {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(fs::read_to_string(&dialog.output).unwrap().trim(), "Omarchy é");
    assert_eq!(desktop.focused().await.unwrap().map(|window| window.address), before, "the focus moved");
}
