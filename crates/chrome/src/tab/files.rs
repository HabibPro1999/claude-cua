//! Files that go into a page, and files that come out of it.

use super::{Click, Tab, Target};
use crate::{
    chrome::DownloadStatus,
    error::{ChromeError, Result},
    tree::Element,
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::json;
use std::{collections::HashSet, time::Duration};
use tokio::time::{Instant, timeout, timeout_at};

/// How long a page may take to open the dialog for choosing files.
const CHOOSER: Duration = Duration::from_secs(10);

/// A file that Chrome has saved.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    download_id: String,
    /// Where it is, or nothing when the download failed.
    path: Option<String>,
}

/// The downloads that there were at some time.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Earlier(HashSet<String>);

impl Tab {
    /// Put files into a file input, or into the dialog that a click on an element opens.
    ///
    /// # Errors
    /// When Chrome does not allow it, or no dialog opens.
    pub async fn upload(&self, target: &Target, files: &[String]) -> Result<()> {
        let element = self.element_to_read(target, false).await?;
        let is_input = self.info(&element).await?.is_file_input;
        let set = async || {
            let set = self.about::<IgnoredAny>(&element, "DOM.setFileInputFiles", json!({ "files": files }));
            set.await.map(drop).map_err(ChromeError::of_upload)
        };
        if is_input {
            match set().await {
                // The dialog needs the same permission.
                Ok(()) | Err(ChromeError::UploadBlocked) => {}
                Err(_) => self.choose_files(element.clone(), files).await?,
            }
            set().await?;
        } else {
            self.choose_files(element, files).await?;
        }
        self.acted();
        Ok(())
    }

    async fn choose_files(&self, element: Element, files: &[String]) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Chooser {
            file_chooser_id: String,
        }
        let wait = json!({ "tabId": self.id, "timeoutMs": CHOOSER.as_millis() });
        let chooser = self.chrome.call::<Chooser>(self.id, "waitForFileChooser", &wait, CHOOSER + Duration::from_secs(5));
        let click = Click::default();
        let (chooser, clicked) = tokio::join!(chooser, self.click_element(element, &click));
        clicked?;
        let chosen = json!({ "fileChooserId": chooser?.file_chooser_id, "files": files });
        let set = self.chrome.call::<IgnoredAny>(self.id, "setFileChooserFiles", &chosen, crate::host::PATIENCE).await;
        set.map(drop).map_err(ChromeError::of_upload)
    }

    /// The downloads so far. Ask before the action that starts another one.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn earlier_downloads(&self) -> Result<Earlier> {
        self.ready().await?;
        Ok(Earlier(self.chrome.downloads().borrow().keys().cloned().collect()))
    }

    /// Wait for a download that was not there before, until the file is complete.
    ///
    /// # Errors
    /// When none starts in time, or it is not complete in time.
    pub async fn wait_for_download(&self, earlier: &Earlier, limit: Duration) -> Result<Saved> {
        let deadline = Instant::now() + limit;
        let mut downloads = self.chrome.downloads();
        let id = {
            let is_new = |id: &&String| !earlier.0.contains(*id);
            let started = timeout_at(deadline, downloads.wait_for(|all| all.keys().any(|id| is_new(&id)))).await;
            started.ok().and_then(Result::ok).and_then(|all| all.keys().find(is_new).cloned())
        };
        let id = id.ok_or(ChromeError::NoDownload(limit))?;
        let is_over = |status| !matches!(status, DownloadStatus::Started | DownloadStatus::InProgress);
        // A large file may take as long again.
        let ended = timeout(limit, downloads.wait_for(|all| all.get(&id).is_some_and(|file| is_over(file.status)))).await;
        let file = ended.ok().and_then(Result::ok).and_then(|all| all.get(&id).cloned());
        let file = file.ok_or(ChromeError::DownloadRuns(limit))?;
        let path = (file.status == DownloadStatus::Complete).then_some(file.filename).filter(|path| !path.is_empty());
        self.acted();
        Ok(Saved { download_id: id, path })
    }
}
