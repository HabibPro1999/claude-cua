//! The whole way from an MCP call to an app: a temporary dialog on a workspace that is not
//! shown is filled in while the user keeps the focus. Needs a Hyprland session and zenity:
//! `cargo test -p claude-cua --test program -- --ignored`

use crate::client::Client;
use cua_desktop::{Desktop, Session};
use std::{fs, path::PathBuf, process::Command, time::Duration};
use tokio::time::{sleep, timeout};

struct Dialog {
    title: String,
    output: PathBuf,
}

impl Dialog {
    fn open(session: &Session) -> Self {
        let id = std::process::id();
        let dialog =
            Self { title: format!("claude-cua live test {id}"), output: std::env::temp_dir().join(format!("claude-cua-live-{id}")) };
        let file = dialog.output.display();
        let zenity = format!("LC_ALL=C.UTF-8 zenity --entry --title '{}' --text 'Test value' --timeout 40", dialog.title);
        let command = format!("{zenity} > {file}.part; mv {file}.part {file}");
        let dispatcher = format!(r#"hl.dsp.exec_cmd("{command}", {{ workspace = "special:claude-cua-test silent" }})"#);
        assert!(Command::new("hyprctl").args(["dispatch", &dispatcher]).envs(session.variables()).output().unwrap().status.success());
        dialog
    }

    /// What was entered. The file is there a moment after the window is gone.
    async fn answer(&self) -> String {
        let written = async {
            loop {
                match fs::read_to_string(&self.output) {
                    Ok(answer) => return answer,
                    Err(_) => sleep(Duration::from_millis(50)).await,
                }
            }
        };
        timeout(Duration::from_secs(5), written).await.unwrap()
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        // The title is unique to this process.
        let _ = Command::new("pkill").args(["-f", &format!("zenity --entry --title {}", self.title)]).status();
        let _ = fs::remove_file(&self.output);
    }
}

#[tokio::test]
#[ignore = "opens a dialog on the desktop"]
async fn a_hidden_dialog_is_filled_in() {
    let session = Session::find().unwrap();
    let desktop = Desktop::new(session.clone());
    assert!(!desktop.apps().await.unwrap().contains(&"zenity".to_owned()), "close other Zenity dialogs first");
    let before = desktop.focused().await.unwrap().map(|window| window.address);
    let dialog = Dialog::open(&session);
    let mut client = Client::start(None, &[]).await;

    let open = "await cua.waitFor(async () => (await cua.listApps({ emit: false })).some(app => app.id === 'zenity')); var app = await cua.getApp('zenity')";
    let state = client.js(open).await;
    assert!(state.contains("## App (Omarchy") && state.contains("Hyprland zenity [background]"), "{state}");
    client.js("await app.waitForText('button OK')").await;

    let found = client.js("var [ok] = await app.find(/^\\d+ button OK/); await app.windows()").await;
    assert!(found.contains("1 match for /^\\d+ button OK/ in zenity:") && found.contains(&dialog.title), "{found}");
    let controls = client.js("await app.getAXState({ interactive: true })").await;
    assert!(controls.contains("button OK") && !controls.contains("label Test"), "{controls}");

    client.js("await app.getAXState()").await;
    let field = "var field = (await app.getAXState({ emit: false })).split('\\n').find(line => /^\\s*\\d+ (text|entry)/.test(line)).trim().split(' ')[0]";
    let changed = client.js(&format!("{field}; await app.setValue(Number(field), 'from JavaScript €'); await app.getAXState()")).await;
    assert!(changed.starts_with("(changes since the last state:") && changed.contains("from JavaScript €"), "{changed}");

    let error = client.error("await app.click([5, 5])").await;
    assert!(error.contains("Target window is not focused"), "{error}");
    assert!(client.error("await app.click('OK')").await.contains("expected an element index"));
    assert_eq!(
        client.js("var picture = await app.getScreenshot({ emit: false }); picture.slice(1, 4)").await,
        "Uint8Array(3) [ 80, 78, 71 ]"
    );

    client.js("await app.click(ok.index)").await;
    client.js("await cua.waitFor(async () => !(await cua.listApps({ emit: false })).some(app => app.id === 'zenity'))").await;
    let after = desktop.focused().await.unwrap().map(|window| window.address);
    assert_eq!(dialog.answer().await, "from JavaScript €\n");
    assert_eq!(before, after, "the focus moved: by the user, or by the test");
}
