//! Running scripts and tools of macOS.

use crate::error::MacError;
use std::{ffi::OsStr, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt as _, process::Command, time::timeout};

const DONE_WITHIN: Duration = Duration::from_secs(15);

/// `osascript`, and the tools next to it.
#[derive(Clone, Debug)]
pub(crate) struct Scripts {
    osascript: PathBuf,
}

impl Default for Scripts {
    fn default() -> Self {
        Self { osascript: "/usr/bin/osascript".into() }
    }
}

/// A text as `AppleScript` writes it.
pub(crate) fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What the message of a failed script means.
fn explain(message: &str) -> MacError {
    let is_one_of = |signs: &[&str]| signs.iter().any(|sign| message.contains(sign));
    if is_one_of(&["-1719", "-25211", "assistive access", "not allowed to send keystrokes", "-1743", "Not authorized"]) {
        return MacError::NotAllowed;
    }
    let text = message.split_once("execution error: ").map_or(message, |(_, text)| text).trim();
    let is_missing = is_one_of(&["-1728", "Can't get", "Can’t get"]);
    MacError::Script(if is_missing { format!("Not found: {text}") } else { text.to_owned() })
}

impl Scripts {
    #[cfg(test)]
    pub(crate) fn with(osascript: PathBuf) -> Self {
        Self { osascript }
    }

    /// Run a script in `AppleScript`, and return what it returns.
    pub(crate) async fn apple(&self, script: &str) -> Result<String, MacError> {
        let result = run(Command::new(&self.osascript).args(["-e", script]), None).await;
        result.map_err(|message| explain(&message)).map(|text| text.trim_end_matches('\n').to_owned())
    }

    /// Run a script in JavaScript that has a `run` function for these arguments.
    pub(crate) async fn javascript<A: AsRef<OsStr>>(&self, script: &str, arguments: &[A]) -> Result<(), MacError> {
        let mut command = Command::new(&self.osascript);
        command.args(["-l", "JavaScript", "-e", script]).args(arguments);
        run(&mut command, None).await.map(drop).map_err(|message| MacError::Tool { program: "The pasteboard helper", message })
    }
}

/// Run a program that prints a text, or that takes one.
pub(crate) async fn tool(program: &'static str, input: Option<&str>) -> Result<String, MacError> {
    run(&mut Command::new(program), input).await.map_err(|message| MacError::Tool { program, message })
}

async fn run(command: &mut Command, input: Option<&str>) -> Result<String, String> {
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let command = command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let work = async {
        let mut child = command.spawn()?;
        if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
            stdin.write_all(input.as_bytes()).await?;
        }
        child.wait_with_output().await
    };
    let output = timeout(DONE_WITHIN, work).await.map_err(|_| "it did not finish".to_owned())?.map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if message.is_empty() { output.status.to_string() } else { message })
}

#[cfg(test)]
mod tests {
    use super::{explain, quote};

    #[test]
    fn a_message_of_a_script_says_what_to_do() {
        assert_eq!(quote(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert!(
            explain("12:3: execution error: System Events got an error: osascript is not allowed assistive access. (-25211)")
                .to_string()
                .contains("Privacy & Security")
        );
        assert_eq!(explain("0:5: execution error: Can’t get window 1. (-1728)").to_string(), "Not found: Can’t get window 1. (-1728)");
        assert_eq!(explain("0:5: execution error: Something else. (-50)\n").to_string(), "Something else. (-50)");
    }
}
