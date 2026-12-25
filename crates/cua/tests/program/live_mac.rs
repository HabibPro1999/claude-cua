//! The same way on macOS, in Calculator. Needs the Open Computer Use runtime with its
//! permissions: `cargo test -p claude-cua --test program live_mac -- --ignored`
#![cfg(target_os = "macos")]

use crate::client::Client;

#[tokio::test]
#[ignore = "opens Calculator"]
async fn calculator_is_operated() {
    let mut client = Client::start(None, &[]).await;
    let state = client.js("var app = await cua.getApp('Calculator')").await;
    assert!(state.contains("## App (macOS") && state.contains("Menu bar of Calculator: ") && state.contains("ID: Seven"), "{state}");

    // The key that clears is "AllClear" on an empty display, and "Clear" after input.
    let press = "for (const ids of [['AllClear', 'Clear'], ['Six'], ['Multiply'], ['Seven'], ['Equals']]) {
           const line = (await app.getAXState({ emit: false })).split('\\n').find(line => ids.some(id => line.trim().endsWith('ID: ' + id)));
           await app.click(Number(line.trim().split(' ')[0]));
         }
         await app.getAXState({ disableDiffing: true })";
    let result = client.js(press).await;
    assert!(result.lines().any(|line| line.contains(" text ") && line.trim_end().ends_with("42")), "{result}");
    client.js("await app.pressKey('Escape'); await app.pressKey(['1', 'ArrowUp'])").await;
    let error = client.error("await app.pressKey('cmd+comma')").await;
    assert!(error.contains("cannot press \",\" with modifiers"), "{error}");
    let found = client.js("var [equals] = await app.find('Equals'); Number.isInteger(equals.index)").await;
    assert!(found.contains("1 match for \"Equals\" in Calculator:") && found.ends_with("true"), "{found}");

    let menus = client.js("(await app.menuItems()).includes('View') + ' ' + (await app.windows({ emit: false })).join()").await;
    assert!(menus.ends_with("true Calculator"), "{menus}");
    client.js("await app.menu('view', 'scientific'); await app.waitForText(/ID: Sine/, { timeoutMs: 5000 })").await;
    client.js("await app.menu('View', 'Basic'); await app.waitForText(/ID: Sine/, { gone: true, timeoutMs: 5000 })").await;
    let error = client.error("await app.menu('View', 'Nope')").await;
    assert!(error.contains("No item \"Nope\" in the menu View. It has: Basic, Scientific"), "{error}");
    assert_eq!(client.js("(await app.getScreenshot({ emit: false })).length > 1000").await, "true");
    assert!(client.leave().await);
}
