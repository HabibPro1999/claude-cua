//! expect: # Deploy guide
//! expect: Run `npm run deploy` to ship\. Read the \[second page\]\(http://127\.0\.0\.1:\d+/second\.html\) for \*\*details\*\*\.
//! expect: - Build the app\n- Push the image\n {2}1\. Tag it\n {2}2\. Upload it
//! expect: ```\nline one\n {2}line two\n```
//! expect: len=60
//! expect: more characters \(\d+ in all\)\. Continue with \{ offset: 50 \}
//! expect: Table "Services": 30 rows × 3 columns
//! expect: Name \| Status \| Region\nsvc-1 \| Live \| eu-1
//! expect: … 27 more rows
//! expect: table=\["Name","Status","Region"\] rows=3/30 first=svc-1,Live,eu-1
//! expect: count=80 in-scope=90
//! reject: Hidden paragraph
//! reject: never text
//! reject: repeat-start\n(?s:.*)# Deploy guide(?s:.*)# Deploy guide(?s:.*)repeat-end
await tab.goto(base + "/data.html");
var guide = tab.locator("#guide");
await guide.getMarkdown();
var text = await tab.getText({ maxChars: 60, emit: false });
nodeRepl.write("slice=" + JSON.stringify(text) + " len=" + text.length);
await tab.getText({ offset: 20, maxChars: 30 });
var table = await tab.getTable({ maxRows: 3 });
nodeRepl.write("table=" + JSON.stringify(table.headers) + " rows=" + table.rows.length + "/" + table.totalRows + " first=" + table.rows[0].join(","));
nodeRepl.write("repeat-start"); nodeRepl.write(await tab.getMarkdown()); nodeRepl.write("repeat-end");
nodeRepl.write("count=" + await tab.locator("#feed li").count() + " in-scope=" + await tab.locator("#services").locator("td").count());
