//! Steps of a session in the browser: a file of JavaScript for each js call.
//!
//! Lines that start with `//!` say what the call has to do. All patterns are regular
//! expressions, and `expect` and `reject` can be there several times:
//!
//! - `expect: …` is in the output, and `reject: …` is not
//! - `error: …` is in the output of a call that fails
//! - `images: 1` is the least number of pictures
//! - `timeout: 1500` is how long the call may take, in milliseconds
//! - `reset` starts with an empty session
//! - `macos` needs an app of macOS

use crate::client::{Client, text};
use cua_testsite::Site;
use regex::Regex;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};

pub struct Step {
    pub name: String,
    code: String,
    expect: Vec<Regex>,
    reject: Vec<Regex>,
    error: Option<Regex>,
    images: usize,
    timeout_ms: u64,
    resets: bool,
    on_macos_only: bool,
}

impl Step {
    /// The steps of a directory, in the order of their names.
    pub fn all(directory: &Path) -> Vec<Self> {
        let mut files: Vec<_> = fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().path()).collect();
        files.sort();
        files.iter().map(|file| Self::parse(file.file_stem().unwrap().to_str().unwrap(), &fs::read_to_string(file).unwrap())).collect()
    }

    fn parse(name: &str, code: &str) -> Self {
        let mut step = Self {
            name: name.to_owned(),
            code: code.to_owned(),
            expect: Vec::new(),
            reject: Vec::new(),
            error: None,
            images: 0,
            timeout_ms: 90_000,
            resets: false,
            on_macos_only: false,
        };
        for line in code.lines().filter_map(|line| line.strip_prefix("//! ")) {
            let (key, value) = line.split_once(": ").unwrap_or((line, ""));
            match key {
                "expect" => step.expect.push(Regex::new(value).unwrap()),
                "reject" => step.reject.push(Regex::new(value).unwrap()),
                "error" => step.error = Some(Regex::new(value).unwrap()),
                "images" => step.images = value.parse().unwrap(),
                "timeout" => step.timeout_ms = value.parse().unwrap(),
                "reset" => step.resets = true,
                "macos" => step.on_macos_only = true,
                _ => panic!("{name}: what is {key:?}?"),
            }
        }
        step
    }

    pub const fn runs_here(&self) -> bool {
        !self.on_macos_only || cfg!(target_os = "macos")
    }

    /// Make the call, and say what is wrong with its answer. The code finds the address of the
    /// site in `base`, and a file in `file`.
    pub async fn run(&self, client: &mut Client, site: &Site) -> Result<(), String> {
        if self.resets {
            client.request("tools/call", json!({ "name": "js_reset", "arguments": {} })).await;
        }
        let file = cua_testsite::directory().join("second.html");
        client.js(&format!("var base = {}, file = {}; 0", json!(site.url()), json!(file))).await;

        let started = Instant::now();
        let arguments = json!({ "code": self.code, "timeout_ms": self.timeout_ms });
        let answer = client.request("tools/call", json!({ "name": "js", "arguments": arguments })).await;
        println!("{} ({} ms)", self.name, started.elapsed().as_millis());
        let problems = self.problems(&answer);
        if problems.is_empty() { Ok(()) } else { Err(format!("{}: {}\n{}", self.name, problems.join(", "), text(&answer).0)) }
    }

    fn problems(&self, answer: &Value) -> Vec<String> {
        let (output, has_failed) = text(answer);
        let mut problems = Vec::new();
        if has_failed != self.error.is_some() {
            problems.push(if has_failed { "it failed" } else { "it did not fail" }.to_owned());
        }
        let wanted = self.expect.iter().chain(&self.error).filter(|pattern| !pattern.is_match(&output));
        problems.extend(wanted.map(|pattern| format!("missing {pattern}")));
        problems.extend(self.reject.iter().filter(|pattern| pattern.is_match(&output)).map(|pattern| format!("unexpected {pattern}")));
        let content = answer["result"]["content"].as_array().unwrap();
        let images = content.iter().filter(|item| item["type"] == "image").count();
        if images < self.images {
            problems.push(format!("{images} of {} pictures", self.images));
        }
        problems
    }
}
