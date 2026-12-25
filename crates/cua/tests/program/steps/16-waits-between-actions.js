// Actions do not wait for a page that did nothing, and do wait for one that is loading.
//! expect: city=Paris loaded
//! expect: five-fills-ms=\d+
//! expect: three-clicks-ms=\d+ Clicked 3
await tab.goto(base + "/waits.html");
await tab.getByLabel("Country").fill("France");
await tab.getByLabel("City").fill("Paris");
nodeRepl.write("city=" + await tab.locator("#city").inputValue() + " " + await tab.locator("#city").getAttribute("class"));
let t = Date.now();
for (const name of ["One", "Two", "Three", "Four", "Five"]) await tab.getByLabel(name).fill(name);
nodeRepl.write("five-fills-ms=" + (Date.now() - t));
t = Date.now();
for (let i = 0; i < 3; i++) await tab.getByRole("button").click();
nodeRepl.write("three-clicks-ms=" + (Date.now() - t) + " " + await tab.getByRole("button").innerText());
await tab.goto(base + "/form.html");
