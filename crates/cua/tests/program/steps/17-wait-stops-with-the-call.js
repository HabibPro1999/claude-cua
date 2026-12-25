// The wait is longer than the call; the call's timeout ends it and the bindings stay.
//! timeout: 1500
//! error: js execution timed out after 1500 ms\. The running code was stopped; bindings are kept\.
await tab.waitForText("this text never appears", { timeoutMs: 60000 });
