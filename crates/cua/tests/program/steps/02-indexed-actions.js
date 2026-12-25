//! expect: changes since the last state
//! expect: Saved a@b\.co plan=pro terms=true
var tree = await tab.getAXState({ emit: false });
var idx = re => { const line = tree.split("\n").find(l => re.test(l)); if (!line) throw new Error("no line for " + re); return Number(/\[(\d+)\]/.exec(line)[1]); };
await tab.typeText(idx(/textbox "Email"/), "a@b.co");
await tab.setValue(idx(/combobox "Plan"/), "Pro");
await tab.click(idx(/checkbox "Accept terms"/));
await tab.click(idx(/button "Save"/));
await tab.getAXState();
