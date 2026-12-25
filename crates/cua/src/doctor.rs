//! What works on this machine, and what the user can do about the rest.

use crate::{apps::Apps, desktop::Desktop, places, tabs::Tabs};
use std::fmt;

/// The tools of the desktop, and the packages that they are in.
const TOOLS: [(&str, &str); 5] =
    [("grim", "grim"), ("wtype", "wtype"), ("wl-copy", "wl-clipboard"), ("wl-paste", "wl-clipboard"), ("xkbcli", "libxkbcommon")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Good,
    Bad,
    /// Something that the user may want to be so.
    Other,
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    lines: Vec<(Mark, String, String)>,
}

impl Report {
    fn add(&mut self, mark: Mark, what: impl Into<String>, detail: impl Into<String>) {
        self.lines.push((mark, what.into(), detail.into()));
    }

    /// Whether everything works.
    pub(crate) fn is_good(&self) -> bool {
        self.lines.iter().all(|(mark, ..)| *mark != Mark::Bad)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, (mark, what, detail)) in self.lines.iter().enumerate() {
            let mark = match mark {
                Mark::Good => "✔",
                Mark::Bad => "✘",
                Mark::Other => "-",
            };
            let line_break = if at == 0 { "" } else { "\n" };
            let dash = if detail.is_empty() { "" } else { " — " };
            write!(f, "{line_break}{mark} {what}{dash}{detail}")?;
        }
        Ok(())
    }
}

/// Try out everything that this program needs.
pub(crate) async fn examine(apps: &mut Apps, tabs: &Tabs) -> Report {
    let mut report = Report::default();
    match apps.desktop() {
        Err(error) => report.add(Mark::Bad, "Desktop", error.to_string()),
        Ok(Desktop::Hyprland(desktop)) => hyprland(desktop, &mut report).await,
        Ok(Desktop::Mac(_)) => mac(&mut report).await,
    }
    chrome(tabs, &mut report).await;
    report
}

async fn hyprland(desktop: &cua_desktop::Desktop, report: &mut Report) {
    match desktop.apps().await {
        Ok(apps) => report.add(Mark::Good, "Hyprland", format!("{} apps have a window", apps.len())),
        Err(error) => report.add(Mark::Bad, "Hyprland", error.to_string()),
    }
    for (tool, package) in TOOLS {
        match places::program(tool) {
            Some(_) => report.add(Mark::Good, tool, ""),
            None => report.add(Mark::Bad, tool, format!("install it with omarchy pkg add {package}")),
        }
    }
    match cua_desktop::Reader::connect().await {
        Ok(_) => report.add(Mark::Good, "Accessibility (AT-SPI)", "how much a window tells depends on its app"),
        Err(error) => report.add(Mark::Bad, "Accessibility (AT-SPI)", error.to_string()),
    }
}

async fn mac(report: &mut Report) {
    let what = "Open Computer Use runtime";
    let runtime = match cua_mac::installed() {
        Ok(runtime) => runtime,
        Err(error) => return report.add(Mark::Bad, what, error.to_string()),
    };
    report.add(Mark::Good, what, runtime.display().to_string());
    let (is_granted, answer) = match cua_mac::permissions(&runtime).await {
        Ok(answer) => (answer.contains("accessibility=granted") && answer.contains("screenRecording=granted"), answer),
        Err(error) => (false, error.to_string()),
    };
    if is_granted {
        return report.add(Mark::Good, "macOS permissions", "");
    }
    let advice = "Approve \"Open Computer Use\" in System Settings → Privacy & Security → Accessibility and Screen Recording.";
    report.add(Mark::Bad, "macOS permissions", format!("{answer}. {advice}"));
}

/// A line for each profile that has the extension. One in which it does not run is no fault:
/// the user may not want the agent there.
async fn chrome(tabs: &Tabs, report: &mut Report) {
    let profiles = tabs.profiles().await;
    if profiles.is_empty() {
        let advice = "for Chrome tabs run npm i -g open-browser-use && open-browser-use setup, then turn on the extension in Chrome. Desktop apps work without it.";
        return report.add(Mark::Bad, "Chrome extension", advice);
    }
    if !profiles.iter().any(|profile| profile.connected) {
        report.add(Mark::Bad, "Chrome", "no profile is connected. Open Chrome.");
    }
    for profile in profiles {
        let account = profile.account.map_or_else(String::new, |account| format!(" ({account})"));
        let what = format!("Chrome profile {}{account}", profile.label);
        if profile.connected {
            let default = if profile.default { " (new tabs open here)" } else { "" };
            report.add(
                Mark::Good,
                what,
                format!("connected{default}, Open Browser Use {}", profile.version.unwrap_or_default()).trim_end(),
            );
        } else {
            report.add(Mark::Other, what, profile.reason.unwrap_or("not connected"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Mark, Report};

    #[test]
    fn a_report_has_a_line_for_each_thing() {
        let mut report = Report::default();
        report.add(Mark::Good, "grim", "");
        report.add(Mark::Other, "Chrome profile Work", "no window is open");
        assert!(report.is_good());
        report.add(Mark::Bad, "wtype", "install it");
        assert!(!report.is_good());
        assert_eq!(report.to_string(), "✔ grim\n- Chrome profile Work — no window is open\n✘ wtype — install it");
    }
}
