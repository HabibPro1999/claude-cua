//! expect: ## Tab \(Chrome
//! expect: CUA Test Page
//! expect: textbox "Email"
//! expect: button "Save"
//! expect: combobox "Plan"
//! expect: Notes for Test site \(127\.0\.0\.1:\d+\)(?s:.*)The Save button is under the form(?s:.*)\nTab \d+ "CUA Test Page"
var tab = await cua.createBrowserTab("chrome", base + "/form.html");
