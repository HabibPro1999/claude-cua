//! images: 1
//! expect: status=Saved coords@x\.y
await tab.getByLabel("Email").fill("coords@x.y");
var shot = await tab.getScreenshot();
var box = await tab.getByTestId("save").boundingBox();
var ratio = await tab.evaluate(() => Math.min(1, 1440 / Math.max(innerWidth, innerHeight)));
await tab.click([(box.x + box.width / 2) * ratio, (box.y + box.height / 2) * ratio]);
nodeRepl.write("shot=" + shot.length + " status=" + await tab.getByRole("status").innerText());
