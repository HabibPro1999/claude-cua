//! Sessions in the user's Chrome. They need the Open Browser Use extension, and work in
//! background tabs: `cargo test -p claude-cua --test program browser -- --ignored`

use crate::{
    client::{Client, Directory},
    step::Step,
    user::User,
};
use cua_testsite::Site;
use serde_json::Value;
use std::{fs, path::Path};

const STEPS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/program/steps");

/// Bind the tab with this address and print its title.
fn bind(url: &str, options: &str) -> String {
    format!("var tab = await cua.getTab({{ url: '{url}' }}, {{ emit: false, {options} }}); nodeRepl.write('bound ' + await tab.title())")
}

#[tokio::test]
#[ignore = "opens tabs in the user's Chrome"]
async fn pages_are_read_and_operated() {
    let (site, directory) = (Site::start().await.unwrap(), Directory::new("steps"));
    let notes = directory.0.join("notes/sites");
    fs::create_dir_all(&notes).unwrap();
    let note = "---\nname: Test site\nhosts: 127.0.0.1\n---\n- (2026-01-01) The Save button is under the form\n";
    fs::write(notes.join("127.0.0.1.md"), note).unwrap();

    let mut client = Client::with_chrome(&directory.0).await;
    let mut problems = Vec::new();
    for step in Step::all(Path::new(STEPS)).iter().filter(|step| step.runs_here()) {
        problems.extend(step.run(&mut client, &site).await.err());
    }
    assert!(client.leave().await);
    assert!(problems.is_empty(), "{} steps failed\n\n{}", problems.len(), problems.join("\n\n"));

    // The log says where the calls went, and nothing of what was there.
    let log = fs::read_to_string(directory.0.join("log/calls.jsonl")).unwrap();
    assert!(
        log.lines().any(|line| serde_json::from_str::<Value>(line).unwrap()["hosts"][0].as_str().unwrap_or("").starts_with("127.0.0.1"))
    );
    assert!(!log.contains("CUA Test Page") && !log.contains("getByRole"));
}

#[tokio::test]
#[ignore = "opens tabs in the user's Chrome"]
async fn a_tab_belongs_to_one_session_at_a_time() {
    let (site, directory, user) = (Site::start().await.unwrap(), Directory::new("takeover"), User::new());
    let url = format!("{}/second.html", site.url());
    user.open(&url).await;

    let mut killed = Client::with_chrome(&directory.0).await;
    // The first call also prints the guide.
    assert!(killed.js(&bind(&url, "")).await.contains("bound Second Page"));
    killed.kill().await;
    let mut second = Client::with_chrome(&directory.0).await;
    assert!(second.js(&bind(&url, "")).await.contains("bound Second Page"), "its session is over");

    let mut third = Client::with_chrome(&directory.0).await;
    let refusal = third.error(&bind(&url, "")).await;
    assert!(refusal.contains("is in use by another running session"), "{refusal}");
    assert_eq!(third.js(&bind(&url, "takeover: true")).await, "bound Second Page");
    let loss = second.error("await tab.title()").await;
    assert!(loss.contains("is in use by another running session"), "{loss}");

    third.js("await tab.close()").await;
    assert!(second.leave().await && third.leave().await);
    assert_eq!(user.tabs(&site.url()).await, []);
}

#[tokio::test]
#[ignore = "opens tabs in the user's Chrome"]
async fn a_session_that_was_killed_is_cleaned_up_by_the_next_one() {
    let (site, directory, user) = (Site::start().await.unwrap(), Directory::new("killed"), User::new());
    let page = format!("{}/second.html", site.url());
    let mut killed = Client::with_chrome(&directory.0).await;
    let open = format!(
        "var scratch = await cua.createBrowserTab('chrome', '{page}?scratch', {{ emit: false }});
         var result = await cua.createBrowserTab('chrome', '{page}?result', {{ emit: false }});
         await result.markDeliverable()"
    );
    killed.js(&open).await;
    assert_eq!(user.tabs(&page).await.len(), 2);
    killed.kill().await;

    let mut next = Client::with_chrome(&directory.0).await;
    let look = format!(
        "var own = await cua.createBrowserTab('chrome', '{page}?own', {{ emit: false }});
         await cua.waitFor(async () => !(await cua.listTabs({{ url: '{page}?scratch', emit: false }})).length)"
    );
    next.js(&look).await;
    assert!(next.leave().await);
    let left: Vec<_> = user.tabs(&page).await.into_iter().map(|tab| tab.url).collect();
    user.close(&page).await;
    assert_eq!(left, [format!("{page}?result")]);
}

#[tokio::test]
#[ignore = "opens tabs in the user's Chrome"]
async fn a_session_that_ends_closes_its_own_tabs_only() {
    let (site, directory, user) = (Site::start().await.unwrap(), Directory::new("shutdown"), User::new());
    let page = format!("{}/second.html", site.url());
    let own = user.open(&format!("{page}?user")).await;
    let mut client = Client::with_chrome(&directory.0).await;
    let open = format!(
        "var mine = await cua.getTab({{ url: '{page}?user' }}, {{ emit: false }});
         var result = await cua.createBrowserTab('chrome', '{page}?result', {{ emit: false }});
         await result.markDeliverable();
         await cua.createBrowserTab('chrome', '{page}?scratch', {{ emit: false }}); 0"
    );
    client.js(&open).await;
    // Nothing but the end of its input tells the program that the host has gone away.
    assert!(client.leave().await);

    let mut left = user.tabs(&page).await;
    user.close(&page).await;
    left.sort_by_key(|tab| tab.url.clone());
    let addresses: Vec<_> = left.iter().map(|tab| &tab.url).collect();
    assert_eq!(addresses, [&format!("{page}?result"), &format!("{page}?user")]);
    assert_eq!((left[1].id, &left[1].group), (own, &None), "the user has the tab back");
}
