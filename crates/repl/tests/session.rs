//! What code can rely on in a session, and what happens to code that does not end.

#![expect(clippy::unwrap_used, reason = "a helper that fails is a failed test")]

use cua_repl::{Host, HostFuture, Item, Output, Reply, Session};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// Echoes requests, and never answers "hang".
struct Echo;

impl Host for Echo {
    fn globals(&self) -> &'static str {
        "host => { globalThis.call = request => host.request(JSON.stringify(request)); globalThis.peek = request => host.peek(JSON.stringify(request)); globalThis.sleep = ms => host.sleep(ms); globalThis.observe = text => host.write(text, true); }"
    }

    fn peek(&self, request: Value) -> Result<Value, String> {
        if request == "fail" { Err("the host does not know".to_owned()) } else { Ok(json!({ "known": request })) }
    }

    fn call(self: Arc<Self>, request: Value) -> HostFuture {
        Box::pin(async move {
            match request.as_str() {
                Some("hang") => std::future::pending().await,
                Some("fail") => Err("the host refused".to_owned()),
                Some("bytes") => Ok(Reply::Bytes(vec![1, 2, 255])),
                _ => Ok(Reply::Json(json!({ "echo": request }))),
            }
        })
    }
}

async fn start() -> Session {
    Session::start(Arc::new(Echo)).await.unwrap()
}

async fn within(session: &Session, ms: u64, code: &str) -> Output {
    // Code that is not stopped in time fails the test, instead of holding it up.
    let call = session.run(code, Duration::from_millis(ms), CancellationToken::new());
    tokio::time::timeout(Duration::from_millis(ms) + Duration::from_secs(20), call).await.unwrap().unwrap()
}

/// The text of a call that has to work.
async fn eval(session: &Session, code: &str) -> String {
    let output = within(session, 10_000, code).await;
    assert!(!output.is_error, "{code}\n{}", output.text());
    output.text()
}

async fn error(session: &Session, code: &str) -> String {
    let output = within(session, 10_000, code).await;
    assert!(output.is_error, "{code}\n{}", output.text());
    output.text()
}

#[tokio::test]
async fn bindings_stay_and_names_can_be_declared_again() {
    let session = start().await;
    eval(&session, "const ax = 1; let other = 2; class Box {}; function twice(x) { return 2 * x }").await;
    assert_eq!(eval(&session, "const ax = 5; let other = ax + 1; class Box {}; twice(other)").await, "12");
    session.reset().await.unwrap();
    assert_eq!(eval(&session, "typeof ax").await, "undefined");
}

#[tokio::test]
async fn code_can_wait_and_talk_to_the_host() {
    let session = start().await;
    assert_eq!(eval(&session, "(await call({ a: [1, null] })).echo.a").await, "[ 1, null ]");
    assert_eq!(eval(&session, "await call('bytes')").await, "Uint8Array(3) [ 1, 2, 255 ]");
    assert_eq!(eval(&session, "await call('fail').catch(error => `caught ${error.message}`)").await, "caught the host refused");
    assert_eq!(eval(&session, "(await Promise.all([1, 2].map(async n => { await sleep(5); return n; }))).join()").await, "1,2");
    assert_eq!(eval(&session, "await new Promise(done => setTimeout(done, 5, 'later'))").await, "later");
    assert_eq!(
        eval(&session, "var n = 0; var id = setInterval(() => { if (++n === 3) clearInterval(id); }, 1); await sleep(60); n").await,
        "3"
    );
    // What one call starts, a later one can wait for.
    eval(&session, "var pending = sleep(30).then(() => 'done')").await;
    assert_eq!(eval(&session, "await pending").await, "done");
}

#[tokio::test]
async fn errors_say_what_happened() {
    let session = start().await;
    assert_eq!(error(&session, "missing").await, "ReferenceError: missing is not defined");
    assert_eq!(error(&session, "console.log('before'); throw new TypeError('no')").await, "before\nTypeError: no");
    assert_eq!(error(&session, "throw 'text'").await, "Error: text");
    assert!(error(&session, "const = 1").await.starts_with("SyntaxError"));
    assert_eq!(error(&session, "call('fail'); await sleep(20)").await, "Error: the host refused (in a promise that was not awaited)");
    assert_eq!(
        eval(&session, "var late = call('fail'); await sleep(20); late.catch(() => 'handled in the end')").await,
        "handled in the end"
    );
    // The last promise is waited for.
    assert_eq!(eval(&session, "sleep(5).then(() => 'waited')").await, "waited");
    assert!(error(&session, "function deep() { return deep() + 1 } deep()").await.contains("call stack"));
}

#[tokio::test]
async fn a_timeout_keeps_the_output_and_the_bindings() {
    let session = start().await;
    let stopped = within(&session, 200, "var kept = 41; nodeRepl.write('before'); await call('hang'); kept = 0;").await;
    assert!(stopped.is_error);
    assert_eq!(stopped.text(), "before\nError: js execution timed out after 200 ms. The running code was stopped; bindings are kept.");
    assert_eq!(eval(&session, "kept + 1").await, "42");
}

#[tokio::test]
async fn cancelled_code_cannot_act_afterwards() {
    let session = start().await;
    let cancel = CancellationToken::new();
    let code = "var late = 'none'; try { await sleep(60000) } catch { /* goes on, on purpose */ } setTimeout(() => { late = 'acted' }, 1); await call(1).catch(error => { late = error.message });";
    let started = Instant::now();
    let (stopped, ()) = tokio::join!(session.run(code, Duration::from_mins(2), cancel.clone()), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
    });
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(stopped.unwrap().text(), "Error: js call cancelled. The running code was stopped; bindings are kept.");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(eval(&session, "late").await.starts_with("This js call was stopped"));
}

#[tokio::test]
async fn addresses_are_taken_apart_and_changed() {
    let session = start().await;
    let code = "var url = new URL('../b?x=1&x=2&y=a%20b#top', 'https://me@example.com:8080/a/c/'); [url.host, url.pathname, url.searchParams.getAll('x').join(), url.searchParams.get('y'), url.origin].join(' ')";
    assert_eq!(eval(&session, code).await, "example.com:8080 /a/b 1,2 a b https://example.com:8080");
    assert_eq!(
        eval(&session, "url.searchParams.set('x', 'é&'); url.hash = ''; url").await,
        "https://me@example.com:8080/a/b?x=%C3%A9%26&y=a+b"
    );
    assert_eq!(eval(&session, "url.port = '99'; url.searchParams.delete('x'); url.href").await, "https://me@example.com:99/a/b?y=a+b");
    assert_eq!(eval(&session, "new URLSearchParams({ q: 'a b', n: 1 })").await, "q=a+b&n=1");
    assert_eq!(
        eval(&session, "JSON.stringify({ url, not: URL.canParse('nothing') })").await,
        r#"{"url":"https://me@example.com:99/a/b?y=a+b","not":false}"#
    );
    let refused = within(&session, 10_000, "new URL('nothing')").await;
    assert_eq!(refused.text(), "TypeError: Invalid URL \"nothing\": relative URL without a base");
}

#[tokio::test]
async fn a_call_cancelled_while_it_waits_never_runs() {
    let session = start().await;
    let cancel = CancellationToken::new();
    let (_, waiting, ()) = tokio::join!(
        eval(&session, "var ran = 'first'; await sleep(50)"),
        session.run("ran = 'second'", Duration::from_secs(5), cancel.clone()),
        async { cancel.cancel() }
    );
    assert_eq!(waiting.unwrap().text(), "Error: js call cancelled before it started.");
    assert_eq!(eval(&session, "ran").await, "first");
}

#[tokio::test]
async fn an_endless_loop_is_stopped_and_the_bindings_stay() {
    let session = start().await;
    let stopped = within(&session, 100, "var kept = 7; for (;;) {}").await;
    assert_eq!(stopped.text(), "Error: js execution timed out after 100 ms. The running code was stopped; bindings are kept.");
    assert_eq!(eval(&session, "kept").await, "7");
    // A regular expression that takes forever is one step for the engine.
    let started = Instant::now();
    within(&session, 100, "/^(a+)+$/.test('a'.repeat(40) + 'b')").await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(eval(&session, "kept").await, "7");
}

#[tokio::test]
async fn code_that_refuses_to_stop_costs_the_bindings() {
    let session = start().await;
    // Swallowing every error is not enough for that.
    let stopped = within(&session, 100, "var kept = 1; for (;;) { try { await sleep(1) } catch {} }").await;
    assert!(stopped.text().ends_with("bindings are kept."), "{}", stopped.text());
    assert_eq!(eval(&session, "kept").await, "1");
    // This grows faster than it can be interrupted.
    let started = Instant::now();
    let code = "var left = 1e6; function grow() { Promise.resolve().then(grow); if (left-- > 0) Promise.resolve().then(grow) } grow(); await sleep(60000)";
    let stopped = within(&session, 100, code).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(stopped.text().contains("session reset"), "{}", stopped.text());
    assert_eq!(eval(&session, "typeof kept").await, "undefined");
}

#[tokio::test]
async fn code_left_behind_by_a_call_cannot_block_the_session() {
    let session = start().await;
    let endless = "var kept = 1; setTimeout(() => { for (;;) {} }, 5)";
    eval(&session, endless).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(within(&session, 100, "1").await.is_error);
    assert_eq!(eval(&session, "kept").await, "1");
    eval(&session, endless).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    session.reset().await.unwrap();
    assert_eq!(eval(&session, "typeof kept").await, "undefined");
}

#[tokio::test]
async fn calls_run_in_order() {
    let session = start().await;
    let (_, second, third) = tokio::join!(
        eval(&session, "var log = [1]; await sleep(50); log.push(2)"),
        eval(&session, "log.push(3); log"),
        eval(&session, "log.length")
    );
    assert_eq!((second.as_str(), third.as_str()), ("[ 1, 2, 3 ]", "3"));
}

#[tokio::test]
async fn values_look_like_in_node() {
    let session = start().await;
    for (code, shown) in [
        (
            "({ a: 1, 'b-c': 'it\\'s', d: [true, undefined, null], e: 10n })",
            r#"{ a: 1, 'b-c': "it's", d: [ true, undefined, null ], e: 10n }"#,
        ),
        ("new Map([['k', { v: 1 }]])", "Map(1) { 'k' => { v: 1 } }"),
        ("new Set([1, 'two'])", "Set(2) { 1, 'two' }"),
        ("new (class Point { x = 1 })", "Point { x: 1 }"),
        (
            "[new Date(0), /a+/g, new RangeError('far'), () => 1, function name() {}]",
            "[ 1970-01-01T00:00:00.000Z, /a+/g, [RangeError: far], [Function (anonymous)], [Function: name] ]",
        ),
        ("var loop = { name: 'x' }; loop.self = loop; loop", "{ name: 'x', self: [Circular] }"),
        ("[]", "[]"),
        ("({})", "{}"),
        ("'plain'", "plain"),
        ("['line\\nbreak']", r"[ 'line\nbreak' ]"),
    ] {
        assert_eq!(eval(&session, code).await, shown, "{code}");
    }
    let long = eval(&session, "Array.from({ length: 300 }, (_, i) => i)").await;
    assert!(long.starts_with("[\n  0,\n  1,") && long.ends_with("... 100 more items\n]"));
}

#[tokio::test]
async fn pictures_are_shown() {
    let session = start().await;
    let picture =
        within(&session, 5_000, "await nodeRepl.emitImage(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))").await;
    assert_eq!(picture.items, [Item::Image { data: "iVBORw0KGgo=".into(), media_type: "image/png" }]);
    assert!(error(&session, "await nodeRepl.emitImage(new Uint8Array([1, 2, 3]))").await.contains("PNG, JPEG or WebP"));
}

#[tokio::test]
async fn files_work_as_in_node() {
    let session = start().await;
    let dir = std::env::temp_dir().join(format!("cua-repl-{}", std::process::id()));
    eval(&session, &format!("var dir = {:?}; var fs = await import('node:fs'); var path = require('path');", dir.display().to_string()))
        .await;
    let script = "fs.mkdirSync(path.join(dir, 'a/../b'), { recursive: true }); const file = path.join(dir, 'b', 'note.txt');
        fs.writeFileSync(file, 'é\\n'); fs.appendFileSync(file, new Uint8Array([65])); const { readFile } = await import('fs/promises');
        [await readFile(file, 'utf8'), fs.readFileSync(file).length, fs.readdirSync(dir), fs.statSync(file).isFile(), path.extname(file), path.basename(file, '.txt'), path.dirname('/a/b/')]";
    assert_eq!(eval(&session, script).await, r"[ 'é\nA', 4, [ 'b' ], true, '.txt', 'note', '/a' ]");
    assert_eq!(eval(&session, "try { fs.readFileSync(path.join(dir, 'none')) } catch (error) { error.code }").await, "ENOENT");
    assert_eq!(eval(&session, "fs.rmSync(dir, { recursive: true }); fs.existsSync(dir)").await, "false");
    assert!(error(&session, "require('child_process')").await.contains("There are: fs, fs/promises, path, os."));
}

#[tokio::test]
async fn what_the_host_knows_needs_no_await() {
    let session = start().await;
    assert_eq!(eval(&session, "peek([1, null]).known.length").await, "2");
    assert!(error(&session, "peek('fail')").await.contains("the host does not know"));
}
