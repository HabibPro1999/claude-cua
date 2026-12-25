//! The whole crate against a runtime and an `osascript` that write down what they are asked.

use super::{ClickMethod, KeyMethod, Limits, Mac, TextLimit};
use crate::{runtime::Runtime, script::Scripts};
use cua_desktop::{Button, Click, PasteFormat, Point, Scroll};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt as _,
    model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ServerCapabilities, ServerConfig},
    service::RequestContext,
};
use serde_json::{Value, json};
use std::{
    fs,
    future::ready,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Vec<(String, Value)>>>);

impl ServerHandler for Fake {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> + Send {
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        self.0.lock().unwrap().push((request.name.to_string(), arguments.clone()));
        let state = "Window: \"Shopping\", App: Notes.\n0 standard window Shopping\n\t1 text area Milk";
        let content = match &*request.name {
            "list_apps" => vec![ContentBlock::text("Notes — com.apple.Notes [running]")],
            "get_app_state" if arguments["app"] == "Nothing" => {
                return ready(Ok(CallToolResult::error(vec![ContentBlock::text("appNotFound(\"Nothing\")")]).into()));
            }
            "get_app_state" if arguments["include_screenshot"] == false => {
                vec![ContentBlock::text(format!("{state}\nScreenshot omitted by include_screenshot=false"))]
            }
            "get_app_state" => vec![ContentBlock::text(state), ContentBlock::image("iVBORw==", "image/png")],
            _ => vec![ContentBlock::text("ok")],
        };
        ready(Ok(CallToolResult::success(content).into()))
    }
}

struct Setup {
    mac: Mac,
    fake: Fake,
    directory: PathBuf,
}

impl Setup {
    /// `osascript` prints what a shell command says, which has the script in `$script`.
    async fn new(name: &str, osascript: &str) -> Self {
        let directory = std::env::temp_dir().join(format!("cua-mac-{name}-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let (program, log) = (directory.join("osascript"), directory.join("log"));
        let shell = format!(
            "#!/bin/sh\nfor script; do [ \"$previous\" = -e ] && break; previous=$script; done\nprintf '%s\\n---\\n' \"$*\" >> '{}'\n{osascript}\n",
            log.display()
        );
        fs::write(&program, shell).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

        let fake = Fake::default();
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let server = fake.clone();
        tokio::spawn(async move { server.serve(theirs).await.unwrap().waiting().await });
        let runtime = Runtime::connected(().serve(ours).await.unwrap());
        Self { mac: Mac { runtime, scripts: Scripts::with(program), ..Mac::default() }, fake, directory }
    }

    /// What the runtime was asked since the last time.
    fn asked(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.fake.0.lock().unwrap())
    }

    fn scripts(&self) -> String {
        let log = fs::read_to_string(self.directory.join("log")).unwrap_or_default();
        let _ = fs::remove_file(self.directory.join("log"));
        log
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn call(tool: &str, arguments: Value) -> (String, Value) {
    (tool.to_owned(), arguments)
}

#[tokio::test]
async fn a_state_is_read_without_a_picture() {
    let mut setup = Setup::new("state", "").await;
    assert_eq!(setup.mac.apps().await.unwrap()[0].id, "com.apple.Notes");
    let limits: Limits =
        serde_json::from_value(json!({ "textLimit": "max", "maxTreeNodes": 9, "windowPlacement": "agent_display" })).unwrap();
    let state = setup.mac.observe("Notes", &limits).await.unwrap();
    assert!(state.starts_with("Window: \"Shopping\"") && state.ends_with("1 text area Milk"), "{state}");
    let arguments = json!({ "text_limit": "max", "max_tree_nodes": 9, "window_placement": "agent_display", "include_screenshot": false, "app": "Notes" });
    assert_eq!(setup.asked(), [call("list_apps", json!({})), call("get_app_state", arguments)]);
    assert_eq!(setup.mac.screenshot("Notes").await.unwrap(), b"\x89PNG");
    assert_eq!(setup.mac.observe("Nothing", &Limits::default()).await.unwrap_err().to_string(), "appNotFound(\"Nothing\")");
    assert_eq!(serde_json::to_value(TextLimit::Characters(5)).unwrap(), json!(5));
}

#[tokio::test]
async fn actions_have_the_words_of_the_runtime() {
    let mut setup = Setup::new("actions", "").await;
    let mac = &mut setup.mac;
    mac.click("Notes", 4, Click { button: Button::Right, count: 2 }, Some(ClickMethod::SkyClick)).await.unwrap();
    mac.click_at("Notes", Point { x: 1.0, y: 2.5 }, Click::default(), None).await.unwrap();
    mac.scroll("Notes", 4, Scroll::Down, 1.5).await.unwrap();
    mac.press_key("Notes", "cmd+s", Some(KeyMethod::SkyKey)).await.unwrap();
    mac.press_key("Notes", ",", None).await.unwrap();
    let expected = [
        call(
            "click",
            json!({ "element_index": "4", "mouse_button": "right", "click_count": 2, "click_method": "sky_click", "app": "Notes" }),
        ),
        call("click", json!({ "x": 1.0, "y": 2.5, "mouse_button": "left", "click_count": 1, "app": "Notes" })),
        call("scroll", json!({ "element_index": "4", "direction": "down", "pages": 1.5, "app": "Notes" })),
        call("press_key", json!({ "key": "cmd+s", "key_method": "sky_key", "app": "Notes" })),
        call("type_text", json!({ "text": ",", "app": "Notes" })),
    ];
    assert_eq!(setup.asked(), expected);
}

#[tokio::test]
async fn a_menu_command_is_found_by_its_words() {
    let answers = r#"case "$script" in
  *"return enabled of"*) echo true;;
  *"click menu item"*) ;;
  *"every menu bar item"*) printf 'Apple\nNotes\nFile\n';;
  *) printf 'New Note\n-\nExport as PDF…\n';;
esac"#;
    let mut setup = Setup::new("menu", answers).await;
    let path = ["file", "export as pdf"].map(str::to_owned);
    // The name in the menu bar comes from the state, whatever the code calls the app.
    assert_eq!(setup.mac.menu("com.apple.Notes", &path).await.unwrap(), ["File", "Export as PDF…"]);
    let scripts = setup.scripts();
    assert!(
        scripts
            .contains("whose name is \"Notes\") to click menu item \"Export as PDF…\" of menu 1 of menu bar item \"File\" of menu bar 1"),
        "{scripts}"
    );
    let error = setup.mac.menu("com.apple.Notes", &["File", "Nope"].map(str::to_owned)).await.unwrap_err().to_string();
    assert_eq!(error, "No item \"Nope\" in the menu File. It has: New Note, Export as PDF…");
    assert!(setup.mac.menu("com.apple.Notes", &path[..1]).await.unwrap_err().to_string().contains("app.menuItems"));
}

#[tokio::test]
async fn windows_are_raised_by_a_part_of_their_title() {
    let mut setup = Setup::new("windows", "case \"$script\" in *AXRaise*) ;; *) printf 'Shopping\\nWork, today\\n';; esac").await;
    assert_eq!(setup.mac.windows("Notes").await.unwrap(), ["Shopping", "Work, today"]);
    assert_eq!(setup.mac.focus_window("Notes", "today").await.unwrap(), "Work, today");
    assert!(setup.scripts().contains("perform action \"AXRaise\" of (first window whose name is \"Work, today\")"));
    let error = setup.mac.focus_window("Notes", "Nope").await.unwrap_err().to_string();
    assert_eq!(error, "No window \"Nope\". Windows: \"Shopping\", \"Work, today\"");
}

#[tokio::test]
async fn the_pasteboard_is_put_back_after_a_paste() {
    let mut setup = Setup::new("paste", "").await;
    setup.mac.paste("Notes", "<b>Milk</b>", PasteFormat::Html, None).await.unwrap();
    assert_eq!(setup.asked(), [call("press_key", json!({ "key": "super+v", "app": "Notes" }))]);
    let scripts = setup.scripts();
    let (set, restore) = scripts.split_once("\n---\n").unwrap();
    assert!(set.ends_with("saved.json <b>Milk</b> html Milk") && restore.trim_end().ends_with("saved.json\n---"), "{scripts}");
}

#[tokio::test]
async fn a_script_that_is_not_allowed_says_who_can_allow_it() {
    let mut setup =
        Setup::new("refused", "echo 'execution error: Not authorized to send Apple events to System Events. (-1743)' >&2; exit 1").await;
    let error = setup.mac.windows("Notes").await.unwrap_err().to_string();
    assert!(error.contains("System Settings → Privacy & Security"), "{error}");
}
