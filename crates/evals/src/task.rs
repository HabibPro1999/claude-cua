//! What Claude is asked to do, and what a right answer contains.

use regex::Regex;

pub(crate) struct Task {
    pub id: &'static str,
    /// What the user says. `{site}` is the address of the test pages.
    pub prompt: &'static str,
    /// Patterns that are all in a right answer.
    wanted: &'static [&'static str],
    /// A pattern of wrong answers.
    unwanted: Option<&'static str>,
    /// The number of js calls that a good run needs at most. More is reported, and no failure.
    pub budget: usize,
    needs_macos: bool,
}

pub(crate) const TASKS: [Task; 7] = [
    Task {
        id: "read-table",
        prompt: "In Chrome, open {site}/data.html. How many services does the Services table list, and which of them are not Live? Give their names.",
        wanted: &[r"\b30\b", "svc-7", "svc-14", "svc-21", "svc-28"],
        unwanted: Some(r"svc-(8|15|22)\b"),
        budget: 2,
        needs_macos: false,
    },
    Task {
        id: "wait-for-job",
        prompt: "Open {site}/data.html in Chrome, press \"Start job\", and tell me the exact text the page shows for the job once it is done.",
        wanted: &["(?i)job finished"],
        unwanted: None,
        budget: 2,
        needs_macos: false,
    },
    Task {
        id: "fill-form",
        prompt: "Open {site}/form.html in Chrome. Set the email to eval@example.com and the plan to Team, then save. This is a local test page, so go ahead without asking. What does the status line say afterwards?",
        wanted: &[r"(?i)saved eval@example\.com plan=team"],
        unwanted: None,
        budget: 2,
        needs_macos: false,
    },
    Task {
        id: "cross-origin-frame",
        prompt: "Open {site}/frames.html in Chrome. The page embeds a frame titled \"Other origin\". Type \"hello eval\" into the field inside that frame and tell me the message the page shows. Then press the button inside that frame and tell me the message again.",
        wanted: &["(?i)typed hello eval", "(?i)clicked"],
        unwanted: None,
        budget: 3,
        needs_macos: false,
    },
    Task {
        id: "shadow-dom",
        prompt: "Open {site}/frames.html in Chrome. Type \"deep\" into the field labelled \"Shadow field\", then press \"Shadow button\". Tell me what the line that starts with \"shadow:\" says after each of the two steps.",
        wanted: &["(?i)shadow: deep", "(?i)shadow: clicked"],
        unwanted: None,
        budget: 3,
        needs_macos: false,
    },
    Task {
        id: "network-response",
        prompt: "Open {site}/data.html in Chrome and press \"Load report\". Which URL did the page request for the report, and what was the JSON body of the response?",
        wanted: &[r"/slow\?ms=900", r#""?value"?\s*:\s*42"#],
        unwanted: None,
        budget: 3,
        needs_macos: false,
    },
    Task {
        id: "app-menu",
        prompt: "In the Calculator app on this Mac, list every item of the View menu. Then switch Calculator to Scientific with that menu, confirm that a Sine button is there, and switch back to Basic.",
        wanted: &["Programmer", "(?i)rpn", "(?i)sine"],
        unwanted: None,
        budget: 4,
        needs_macos: true,
    },
];

impl Task {
    pub(crate) const fn runs_here(&self) -> bool {
        !self.needs_macos || cfg!(target_os = "macos")
    }

    pub(crate) fn accepts(&self, answer: &str) -> bool {
        let is_there = |pattern: &str| Regex::new(pattern).is_ok_and(|pattern| pattern.is_match(answer));
        self.wanted.iter().all(|pattern| is_there(pattern)) && !self.unwanted.is_some_and(is_there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_graded() {
        let accepts = |id: &str, answer: &str| TASKS.iter().find(|task| task.id == id).unwrap().accepts(answer);
        assert!(accepts("read-table", "30 services; not Live: svc-7, svc-14, svc-21 and svc-28."));
        assert!(!accepts("read-table", "30 services; not Live: svc-7, svc-8, svc-14, svc-21 and svc-28."));
        assert!(accepts("network-response", "`GET /slow?ms=900` answered `{\"value\": 42}`."));
        assert!(!accepts("cross-origin-frame", "The message is \"typed hello eval\"."));
    }

    #[test]
    fn every_pattern_is_valid() {
        for pattern in TASKS.iter().flat_map(|task| task.wanted.iter().chain(&task.unwanted)) {
            assert!(Regex::new(pattern).is_ok(), "{pattern}");
        }
    }
}
