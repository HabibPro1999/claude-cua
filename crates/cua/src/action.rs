//! What code can do with a tab, other than looking at its state.

use cua_chrome::{
    ChromeError, Click, Direction, Distance, Earlier, Format, Keep, LoadState, Loaded, Locator, Moment, Part, PasteFormat, Presence,
    Search, Selection, Tab, Target, Typing,
};
use cua_observe::Pattern;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// How long something may take that is waited for.
const PATIENCE: Duration = Duration::from_secs(15);
/// The same for documents and downloads.
const LONG_PATIENCE: Duration = Duration::from_secs(30);
const IDLE: Duration = Duration::from_millis(500);

/// What a call gives back to the code, and what it prints.
#[derive(Debug, Default, Serialize)]
pub(crate) struct Answer {
    /// Nothing for `undefined`.
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    print: Option<String>,
}

impl Answer {
    pub(crate) fn silent(value: impl Serialize) -> Result<Self, ActionError> {
        Ok(Self { value: Some(json(value)?), print: None })
    }

    pub(crate) fn printed(value: impl Serialize, print: String) -> Result<Self, ActionError> {
        Ok(Self { value: Some(json(value)?), print: Some(print) })
    }
}

/// The value of an action could not be passed on.
#[derive(Debug, thiserror::Error)]
#[error("The answer could not be passed on: {0}")]
pub(crate) struct ActionError(serde_json::Error);

/// How long to wait.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Wait {
    timeout_ms: Option<u64>,
    interval_ms: Option<u64>,
}

impl Wait {
    fn limit(self, default: Duration) -> Duration {
        self.timeout_ms.map_or(default, Duration::from_millis)
    }

    fn interval(self) -> Option<Duration> {
        self.interval_ms.map(Duration::from_millis)
    }
}

/// How to load a document.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Load {
    #[serde(default)]
    wait_until: LoadState,
    timeout_ms: Option<u64>,
}

impl Load {
    fn limit(self) -> Option<Duration> {
        self.timeout_ms.map(Duration::from_millis)
    }
}

/// Something to do in a tab. A tab method without a target means what has the focus, or the
/// whole page.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum TabAction {
    Find {
        search: Search,
    },
    Text {
        target: Option<Target>,
        format: Format,
        part: Part,
    },
    Table {
        target: Option<Target>,
        max_rows: Option<usize>,
        #[serde(default)]
        secrets: bool,
    },
    ResponseBody {
        id: String,
    },
    Url,
    Title,

    Click {
        target: Target,
        click: Click,
    },
    Hover {
        target: Target,
    },
    Drag {
        from: Target,
        to: Target,
        steps: Option<u32>,
    },
    Scroll {
        target: Option<Target>,
        direction: Direction,
        distance: Distance,
    },
    TypeText {
        target: Option<Target>,
        text: String,
        typing: Typing,
    },
    PressKeys {
        target: Option<Target>,
        keys: Vec<String>,
        #[serde(default)]
        duration_ms: u64,
    },
    Paste {
        target: Option<Target>,
        text: String,
        #[serde(default)]
        format: PasteFormat,
    },
    Fill {
        target: Target,
        value: String,
    },
    SetValue {
        target: Target,
        value: String,
    },
    SelectText {
        target: Target,
        selection: Selection,
    },
    Perform {
        target: Target,
        action: String,
    },
    Upload {
        target: Target,
        files: Vec<String>,
    },
    Focus {
        target: Target,
    },
    ScrollIntoView {
        target: Target,
    },

    Goto {
        url: String,
        load: Load,
    },
    Go {
        steps: i64,
        load: Load,
    },
    Reload {
        #[serde(default)]
        ignore_cache: bool,
        load: Load,
    },
    Activate,
    Keep {
        reason: Option<Keep>,
    },

    Evaluate {
        expression: String,
    },
    EvaluateOn {
        target: Target,
        function: String,
        #[serde(default)]
        argument: Value,
    },
    Cdp {
        method: String,
        #[serde(default)]
        params: Value,
        session_id: Option<String>,
    },

    WaitForLoad {
        state: LoadState,
        wait: Wait,
    },
    WaitForUrl {
        url: Pattern,
        wait: Wait,
    },
    WaitForText {
        text: Pattern,
        #[serde(default)]
        gone: bool,
        wait: Wait,
    },
    WaitForFunction {
        expression: String,
        wait: Wait,
    },
    WaitForNetworkIdle {
        idle_ms: Option<u64>,
        wait: Wait,
    },
    WaitForElement {
        locator: Locator,
        #[serde(default)]
        state: Presence,
    },
    /// The answer goes into the wait for a response that an action causes.
    Moment,
    WaitForResponse {
        url: Pattern,
        since: Moment,
        body: Option<bool>,
        wait: Wait,
    },
    /// The same for a download.
    EarlierDownloads,
    WaitForDownload {
        earlier: Earlier,
        wait: Wait,
    },

    HandleNextDialog {
        accept: bool,
        prompt_text: Option<String>,
    },
    Dialogs,
    CloseDialog {
        accept: bool,
        prompt_text: Option<String>,
    },

    Count {
        locator: Locator,
    },
    Describe {
        locator: Locator,
    },
    IsVisible {
        locator: Locator,
    },
    Index {
        target: Target,
    },
    Inspect {
        target: Target,
    },
    TextContent {
        target: Target,
    },
    Attribute {
        target: Target,
        name: String,
    },
    BoundingBox {
        target: Target,
    },
}

fn loaded(end: Loaded) -> Value {
    json!({ "status": end })
}

/// Do it, and say what came of it.
pub(crate) async fn perform<E>(tab: &Tab, action: TabAction) -> Result<Answer, E>
where
    E: From<ChromeError> + From<ActionError>,
{
    let value = match action {
        TabAction::Find { search } => {
            let found = tab.find(&search).await?;
            return Ok(Answer::printed(&found.matches, found.render(tab))?);
        }
        TabAction::Text { target, format, part } => {
            let text = tab.text(target.as_ref(), format, part).await?;
            return Ok(Answer::printed(&text.text, text.to_string())?);
        }
        TabAction::Table { target, max_rows, secrets } => {
            let table = tab.table(target.as_ref(), max_rows, secrets).await?;
            return Ok(Answer::printed(&table, table.to_string())?);
        }
        TabAction::Evaluate { expression } => return Ok(Answer { value: tab.run(&expression).await?, print: None }),
        TabAction::EvaluateOn { target, function, argument } => {
            return Ok(Answer { value: tab.run_on(&target, &function, &argument).await?, print: None });
        }
        TabAction::ResponseBody { id } => tab.response_body(&id).await?,
        TabAction::Url => tab.url().await?.into(),
        TabAction::Title => tab.title().await?.into(),
        TabAction::SetValue { target, value } => tab.set_value(&target, &value).await?,
        TabAction::SelectText { target, selection } => tab.select_text(&target, &selection).await?.into(),
        TabAction::Goto { url, load } => {
            let end = tab.goto(&url, load.wait_until, load.limit()).await?;
            json!({ "url": url, "status": end })
        }
        TabAction::Go { steps, load } => {
            let (url, end) = tab.go(steps, load.wait_until, load.limit()).await?;
            json!({ "url": url, "status": end })
        }
        TabAction::Reload { ignore_cache, load } => loaded(tab.reload(ignore_cache, load.wait_until, load.limit()).await?),
        TabAction::Cdp { method, params, session_id } => tab.raw(session_id.as_deref(), &method, params).await?,
        TabAction::WaitForLoad { state, wait } => loaded(tab.wait_for_load(state, wait.limit(LONG_PATIENCE)).await?),
        TabAction::WaitForUrl { url, wait } => tab.wait_for_url(&url, wait.limit(PATIENCE)).await?.into(),
        TabAction::WaitForText { text, gone, wait } => {
            let line = tab.wait_for_text(&text, gone, wait.limit(PATIENCE), wait.interval()).await?;
            line.map_or(Value::Bool(true), Value::String)
        }
        TabAction::WaitForFunction { expression, wait } => {
            tab.wait_for_function(&expression, wait.limit(PATIENCE), wait.interval()).await?
        }
        TabAction::Moment => json(tab.moment().await?)?,
        TabAction::WaitForResponse { url, since, body, wait } => {
            json(tab.wait_for_response(&url, since, body.unwrap_or(true), wait.limit(PATIENCE)).await?)?
        }
        TabAction::EarlierDownloads => json(tab.earlier_downloads().await?)?,
        TabAction::WaitForDownload { earlier, wait } => json(tab.wait_for_download(&earlier, wait.limit(LONG_PATIENCE)).await?)?,
        TabAction::Dialogs => json(tab.answered_dialogs().await?)?,
        TabAction::Count { locator } => tab.count(&locator).await?.into(),
        TabAction::Describe { locator } => tab.describe_all(&locator).await?.into(),
        TabAction::IsVisible { locator } => tab.is_visible(&locator).await?.into(),
        TabAction::Index { target } => tab.index_of(&target).await?.into(),
        TabAction::Inspect { target } => json(tab.inspect(&target).await?)?,
        TabAction::TextContent { target } => tab.text_content(&target).await?.into(),
        TabAction::Attribute { target, name } => tab.attribute(&target, &name).await?.into(),
        TabAction::BoundingBox { target } => json(tab.bounding_box(&target).await?)?,
        action => {
            operate(tab, action).await?;
            return Ok(Answer::default());
        }
    };
    Ok(Answer { value: Some(value), print: None })
}

fn json(value: impl Serialize) -> Result<Value, ActionError> {
    serde_json::to_value(value).map_err(ActionError)
}

/// The actions that give nothing back.
async fn operate(tab: &Tab, action: TabAction) -> Result<(), ChromeError> {
    match action {
        TabAction::Click { target, click } => tab.click(&target, &click).await,
        TabAction::Hover { target } => tab.hover(&target).await,
        TabAction::Drag { from, to, steps } => tab.drag(&from, &to, steps).await,
        TabAction::Scroll { target, direction, distance } => tab.scroll(target.as_ref(), direction, distance).await,
        TabAction::TypeText { target, text, typing } => tab.type_text(target.as_ref(), &text, typing).await,
        TabAction::PressKeys { target, keys, duration_ms } => {
            tab.press_keys(target.as_ref(), &keys, Duration::from_millis(duration_ms)).await
        }
        TabAction::Paste { target, text, format } => tab.paste(target.as_ref(), &text, format).await,
        TabAction::Fill { target, value } => tab.fill(&target, &value).await,
        TabAction::Perform { target, action } => tab.perform(&target, &action).await,
        TabAction::Upload { target, files } => tab.upload(&target, &files).await,
        TabAction::Focus { target } => tab.focus(&target).await,
        TabAction::ScrollIntoView { target } => tab.bring_into_view(&target).await,
        TabAction::Activate => tab.activate().await,
        TabAction::Keep { reason } => {
            tab.keep(reason);
            Ok(())
        }
        TabAction::WaitForNetworkIdle { idle_ms, wait } => {
            tab.wait_for_network_idle(idle_ms.map_or(IDLE, Duration::from_millis), wait.limit(PATIENCE)).await
        }
        TabAction::WaitForElement { locator, state } => tab.wait_for(&locator, state).await,
        TabAction::HandleNextDialog { accept, prompt_text } => tab.decide_next_dialog(accept, prompt_text.as_deref()).await,
        TabAction::CloseDialog { accept, prompt_text } => tab.close_dialog(accept, prompt_text.as_deref()).await,
        // The others give something back.
        _ => Ok(()),
    }
}
