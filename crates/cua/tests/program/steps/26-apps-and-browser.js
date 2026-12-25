//! macos
//! expect: calc=.*42
//! expect: both=Saved from-calc@x\.y
var calc = await cua.getApp("Calculator", { emit: false });
await calc.typeText("6*7=");
nodeRepl.write("calc=" + (await calc.getAXState({ emit: false })).split("\n").filter(line => / text /.test(line)).join("|"));
await tab.getByLabel("Email").fill("from-calc@x.y");
await tab.getByTestId("save").click();
nodeRepl.write("both=" + await tab.getByRole("status").innerText());
