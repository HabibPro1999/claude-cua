//! Works in a Chrome window of its own, with an empty profile, on a workspace that is not
//! shown. Needs a Hyprland session and Chrome:
//! `cargo test -p cua-desktop --test chromium -- --ignored`

use cua_desktop::{Click, Desktop, Session, View};
use std::{error::Error, fs, path::PathBuf, process::Command, time::Duration};
use tokio::time::sleep;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The class of the window, so that the user's own Chrome is never touched. Chrome ignores it
/// for a window that it opens with `--app`.
const APP: &str = "claude-cua-chromium-test";
const WORKSPACE: &str = "special:claude-cua-test";

struct Chrome {
    profile: PathBuf,
}

impl Chrome {
    fn open(session: &Session) -> Outcome<Self> {
        let profile = std::env::temp_dir().join(format!("{APP}-{}", std::process::id()));
        let page = concat!("file://", env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/composer.html");
        let options = "--no-first-run --no-default-browser-check --force-renderer-accessibility --ozone-platform=wayland --new-window";
        let command = format!("google-chrome-stable --user-data-dir={} --class={APP} {options} {page}", profile.display());
        let dispatcher = format!(r#"hl.dsp.exec_cmd("{command}", {{ workspace = "{WORKSPACE} silent" }})"#);
        Command::new("hyprctl").args(["dispatch", &dispatcher]).envs(session.variables()).output()?;
        Ok(Self { profile })
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        // Only the Chrome with this profile, whose path is unique to this process.
        let _ = Command::new("pkill").args(["-f", &format!("user-data-dir={}", self.profile.display())]).status();
        std::thread::sleep(Duration::from_millis(500));
        let _ = fs::remove_dir_all(&self.profile);
    }
}

/// The index of the first line that holds a text, once the window shows it.
async fn wait_for(desktop: &mut Desktop, text: &str) -> Outcome<usize> {
    let mut state = String::new();
    // A new profile can take long on a busy machine.
    for _ in 0..200 {
        if let Ok(observation) = desktop.observe(APP).await {
            state = observation.render(View::Full);
            if let Some(line) = state.lines().skip(2).find(|line| line.contains(text)) {
                return Ok(line.trim_start().split(' ').next().unwrap_or_default().parse()?);
            }
        }
        sleep(Duration::from_millis(100)).await;
    }
    Err(format!("no {text:?} in:\n{state}").into())
}

#[tokio::test]
#[ignore = "opens a Chrome window"]
async fn fills_a_composer_without_sending_and_presses_a_button() -> Outcome {
    let session = Session::find().ok_or("no Hyprland session")?;
    let mut desktop = Desktop::new(session.clone());
    let before = desktop.focused().await?.map(|window| window.address);
    let _chrome = Chrome::open(&session)?;

    let field = wait_for(&mut desktop, "old text").await?;
    assert_eq!(desktop.windows(APP).await?[0].workspace.name, WORKSPACE);
    desktop.set_value(APP, field, "one @\ntwo é").await?;
    wait_for(&mut desktop, "lines: one @ / two é").await?;

    let button = wait_for(&mut desktop, "button Press").await?;
    desktop.click(APP, button, Click::default()).await?;
    wait_for(&mut desktop, "button Pressed").await?;

    assert_eq!(desktop.focused().await?.map(|window| window.address), before, "the focus moved");
    Ok(())
}
