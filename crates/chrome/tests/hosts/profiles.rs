//! Several profiles, each with its own host.

use crate::host::{Directory, Host, browser};
use cua_chrome::Chrome;
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Arc};

const EXTENSION: &str = "bgjoihaepiejlfjinojjfgokghnodnhd";
const HOME: &str = "11111111-aaaa-4bbb-8ccc-000000000001";
const WORK: &str = "22222222-aaaa-4bbb-8ccc-000000000002";

/// Two profiles that both show "Ada", one by the name of its account, and one in which Chrome
/// has turned the extension off.
fn write_profiles(chrome: &Path) {
    let names = json!({ "profile": { "info_cache": {
        "Default": { "name": "Person 1", "is_using_default_name": true, "gaia_given_name": "Ada", "gaia_name": "Ada Example", "user_name": "ada@example.com" },
        "Profile 3": { "name": "Ada", "is_using_default_name": false },
        "Profile 6": { "name": "Shop", "user_name": "shop@example.com" },
    } } });
    fs::create_dir_all(chrome).unwrap();
    fs::write(chrome.join("Local State"), names.to_string()).unwrap();
    for (name, instance, reasons) in [("Default", HOME, json!([])), ("Profile 3", WORK, json!([])), ("Profile 6", "", json!([8192]))] {
        let profile = chrome.join(name);
        let storage = profile.join("Local Extension Settings").join(EXTENSION);
        fs::create_dir_all(profile.join("Extensions").join(EXTENSION).join("1.1.0_0")).unwrap();
        fs::create_dir_all(&storage).unwrap();
        fs::write(storage.join("000003.log"), format!("\0\u{1}\"extensionInstanceId\"\"{instance}\"\t")).unwrap();
        let settings = json!({ "extensions": { "settings": { EXTENSION: { "disable_reasons": reasons } } } });
        fs::write(profile.join("Secure Preferences"), settings.to_string()).unwrap();
    }
}

struct Setup {
    chrome: Arc<Chrome>,
    home: Host,
    work: Host,
    _directory: Directory,
}

fn start(name: &str) -> Setup {
    let directory = Directory::new(name);
    write_profiles(&directory.path("chrome"));
    let tab = |id: i64, title: &str, url: &str| json!({ "id": id, "title": title, "url": url });
    let home = Host::start(&directory, "a.sock", HOME, &[tab(101, "Videos", "https://videos.example/1")], 150);
    let work = Host::start(&directory, "b.sock", WORK, &[tab(201, "(55) Chat", "https://chat.example/")], 250);
    // A host that was killed leaves its socket.
    fs::write(directory.path("stale.sock"), "").unwrap();
    fs::write(directory.path("active.json"), json!({ "socketPath": directory.path("a.sock") }).to_string()).unwrap();
    let chrome = directory.chrome(vec![browser(&directory.path("chrome"))], None);
    Setup { chrome, home, work, _directory: directory }
}

#[tokio::test]
async fn tabs_are_listed_with_their_profiles() {
    let Setup { chrome, .. } = &start("listed");
    let mut tabs: Vec<_> = chrome.tabs(None).await.unwrap().into_iter().map(|tab| (tab.id, tab.profile)).collect();
    tabs.sort();
    assert_eq!(tabs, [(101, "Default \"Ada\"".to_owned()), (201, "Profile 3 \"Ada\"".to_owned())]);
    let work = chrome.tabs(Some("profile 3")).await.unwrap();
    assert_eq!(work.iter().map(|tab| tab.id).collect::<Vec<_>>(), [201]);
    assert_eq!(chrome.tabs(Some("ada@example.com")).await.unwrap()[0].id, 101);

    let mut profiles = chrome.profiles().await;
    profiles.sort_by(|a, b| a.label.cmp(&b.label));
    let profiles: Vec<_> = profiles.iter().map(|profile| (&*profile.label, profile.connected, profile.default)).collect();
    assert_eq!(profiles, [("Default \"Ada\"", true, true), ("Profile 3 \"Ada\"", true, false), ("Profile 6 \"Shop\"", false, false)]);
}

#[tokio::test]
async fn a_command_goes_to_the_profile_of_the_tab() {
    let Setup { chrome, home, work, .. } = &start("command");
    chrome.bind(201, None).raw(None, "Test.command", json!({})).await.unwrap();
    assert_eq!((home.calls(&["Test.command"]).len(), work.calls(&["Test.command"]).len()), (0, 1));
}

#[tokio::test]
async fn a_new_tab_opens_in_the_default_profile_or_in_the_one_that_is_named() {
    let Setup { chrome, work, .. } = &start("new");
    assert_eq!(chrome.create_tab(None).await.unwrap(), (150, "Default \"Ada\"".to_owned()));
    assert_eq!(chrome.create_tab(Some("Profile 3")).await.unwrap(), (250, "Profile 3 \"Ada\"".to_owned()));
    assert_eq!(work.methods(&["nameSession", "createTab"]), ["nameSession", "createTab"], "the group has its name first");
}

#[tokio::test]
async fn a_profile_that_cannot_be_used_says_why() {
    let Setup { chrome, .. } = &start("refused");
    let error = async |profile| chrome.create_tab(Some(profile)).await.unwrap_err().to_string();
    let several = error("Ada").await;
    assert!(several.starts_with("Several connected Chrome profiles match \"Ada\"; pass the directory instead:"), "{several}");
    assert!(several.contains("\n- Default \"Ada\" (ada@example.com)") && several.contains("\n- Profile 3 \"Ada\""), "{several}");
    let off = error("Shop").await;
    assert!(off.contains("turned off (Chrome waits for the user to approve it)") && off.contains("chrome://extensions"), "{off}");
    assert!(error("Nobody").await.contains("Nobody"));
}

#[tokio::test]
async fn the_session_ends_in_every_profile_that_it_used() {
    let Setup { chrome, home, work, .. } = &start("ends");
    chrome.create_tab(None).await.unwrap();
    let (kept, _) = chrome.create_tab(Some("Profile 3")).await.unwrap();
    chrome.finalize([(kept, cua_chrome::Keep::Handoff)]).await;
    let keep = |host: &Host| host.calls(&["finalizeTabs"]).iter().map(|call| call.params["keep"].clone()).collect::<Vec<Value>>();
    assert_eq!(keep(home), [json!([])]);
    assert_eq!(keep(work), [json!([{ "tabId": kept, "status": "handoff" }])]);
}
