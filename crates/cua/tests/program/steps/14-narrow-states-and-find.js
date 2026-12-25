//! expect: \(only the subtree of <section> "Billing
//! expect: ---viewport(?s:.*)heading "Deploy guide"(?s:.*)\(only the viewport; not shown: \d+ above, \d+ below
//! expect: ---interactive(?s:.*)\(only elements you can operate(?s:.*)button "Pay invoice"(?s:.*)clickable: Open usage card
//! expect: 1 match for "svc-7" in tab \d+:\n\[\d+\] .*svc-7.*\(in .*table "Services"
//! expect: 2 matches for /receipt\|invoice/i \{ role: "button" \}
//! expect: No element matches "no such thing anywhere"
//! expect: ---budget(?s:.*)… \d+ more lines not shown\. Narrow the view
//! expect: card=card opened
//! reject: ---viewport(?s:.*)Bottom action(?s:.*)---interactive
//! reject: ---interactive(?s:.*)text "(?s:.*)---find
//! reject: \(only the subtree(?s:.*)svc-1(?s:.*)---viewport
await tab.locator("section[aria-label=Billing]").getAXState();
nodeRepl.write("---viewport");
await tab.getAXState({ viewport: true });
nodeRepl.write("---interactive");
await tab.getAXState({ interactive: true, viewport: true });
nodeRepl.write("---find");
var hits = await tab.find("svc-7");
await tab.find(/receipt|invoice/i, { role: "button" });
await tab.click(hits[0].index);
await tab.find("no such thing anywhere");
nodeRepl.write("---budget");
await tab.getAXState({ maxChars: 600, disableDiffing: true });
nodeRepl.write("---card");
var card = (await tab.find("usage card", { emit: false }))[0];
await tab.click(card.index);
nodeRepl.write("card=" + await tab.locator("#card-status").getText({ emit: false }));
