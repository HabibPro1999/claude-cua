//! The desktop's own command line tools: `grim`, `wtype`, `wl-copy`, `wl-paste`, `xkbcli`.

use crate::{error::DesktopError, session::Session};
use std::{ffi::OsStr, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    process::Command,
    time::timeout,
};

const DONE_WITHIN: Duration = Duration::from_secs(10);

/// Runs tools in the user's session.
#[derive(Clone, Debug)]
pub(crate) struct Tools {
    session: Session,
}

impl Tools {
    pub(crate) const fn new(session: Session) -> Self {
        Self { session }
    }

    /// Run a tool to its end and return what it printed.
    pub(crate) async fn run<A: AsRef<OsStr> + Sync>(
        &self,
        program: &'static str,
        arguments: &[A],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, DesktopError> {
        let failed = |message: String| DesktopError::Tool { program, message };
        let mut child = self
            .command(program, arguments)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .spawn()
            .map_err(|error| failed(error.to_string()))?;
        let stdin = child.stdin.take();
        let work = async {
            // Written while the output is read, so that neither side waits for the other.
            let write = async {
                if let (Some(mut stdin), Some(input)) = (stdin, input) {
                    stdin.write_all(input).await?;
                }
                Ok(())
            };
            tokio::try_join!(write, child.wait_with_output())
        };
        let ((), output) = timeout(DONE_WITHIN, work)
            .await
            .map_err(|_| failed("it did not finish".to_owned()))?
            .map_err(|error| failed(error.to_string()))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(failed(if message.is_empty() { output.status.to_string() } else { message }))
    }

    /// Run a tool that leaves a process behind, as `wl-copy` does to own the clipboard. That
    /// process keeps the output open, so only the tool itself is waited for.
    pub(crate) async fn start<A: AsRef<OsStr> + Sync>(
        &self,
        program: &'static str,
        arguments: &[A],
        input: &[u8],
    ) -> Result<(), DesktopError> {
        let failed = |message: String| DesktopError::Tool { program, message };
        let work = async {
            let mut child = self.command(program, arguments).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(input).await?;
            }
            let status = child.wait().await?;
            let mut message = String::new();
            if let (false, Some(mut stderr)) = (status.success(), child.stderr.take()) {
                stderr.read_to_string(&mut message).await?;
            }
            Ok::<_, std::io::Error>((status, message))
        };
        let (status, message) = timeout(DONE_WITHIN, work)
            .await
            .map_err(|_| failed("it did not finish".to_owned()))?
            .map_err(|error| failed(error.to_string()))?;
        if status.success() { Ok(()) } else { Err(failed(format!("{status} {}", message.trim()))) }
    }

    fn command<A: AsRef<OsStr>>(&self, program: &str, arguments: &[A]) -> Command {
        let mut command = Command::new(program);
        command.args(arguments).envs(self.session.variables()).kill_on_drop(true);
        command
    }
}
