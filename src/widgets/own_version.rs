use super::{Widget, raw_or_labeled};
use crate::context::Context;
use crate::latest_version::{self, CURRENT};
use crate::settings::WidgetItem;

/// The version of this port, and the latest when that is newer. The original has no
/// such widget, and skips it.
pub struct OwnVersion;

impl Widget for OwnVersion {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let latest = latest_version::newer(context.system);
        Some(text(item, latest.as_deref()))
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        Some(text(item, None))
    }
}

fn text(item: &WidgetItem, latest: Option<&str>) -> String {
    let latest = latest.map(|latest| format!(" → v{latest}"));
    let versions = format!("v{CURRENT}{}", latest.unwrap_or_default());
    raw_or_labeled(item, "ccsl-rs ", &versions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(raw_value: bool, label: Option<&str>, latest: &str) -> String {
        let item = WidgetItem {
            kind: "ccstatusline-rust-version".into(),
            raw_value,
            metadata: (label.map(|label| ("label".into(), label.into())))
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let system = FakeSystem::new([]);
        let directory = system.cache_dir().unwrap();
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("ccstatusline-rust-latest-version"), latest).unwrap();
        render_widget(&OwnVersion, &item, "{}", &system).unwrap()
    }

    #[test]
    fn shows_a_newer_version_next_to_its_own() {
        let same = render(false, None, CURRENT);
        assert_eq!(same, format!("ccsl-rs v{CURRENT}"));
        let newer = render(false, None, "999.0.0");
        assert_eq!(newer, format!("ccsl-rs v{CURRENT} → v999.0.0"));
        let labeled = render(false, Some("Rust "), "999.0.0");
        assert_eq!(labeled, format!("Rust v{CURRENT} → v999.0.0"));
        let raw = render(true, None, "999.0.0");
        assert_eq!(raw, format!("v{CURRENT} → v999.0.0"));
    }
}
