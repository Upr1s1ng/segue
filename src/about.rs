//! Layout of the page with updates, help and uninstalling. Like `controls`, no Windows calls.
use crate::controls::{dialog, Id, Item, Kind, R, W};
use crate::update::{Step, BLOCKED};

const WIDE: f32 = 720.0;
const X: f32 = (W - WIDE) / 2.0;
pub const TITLE: R = R::new(64.0, 8.0, 300.0, 32.0);
/// Cards: updates, uninstalling.
pub const UPDATE: R = R::new(X, 68.0, WIDE, 154.0);
pub const REMOVE: R = R::new(X, 370.0, WIDE, 116.0);
pub const CARDS: [R; 2] = [UPDATE, REMOVE];
pub const LINES: [R; 2] = [R::new(X, UPDATE.y + 96.0, WIDE, 1.0), R::new(X, REMOVE.y + 58.0, WIDE, 1.0)];
pub const HEADINGS: [(&str, f32); 2] = [("Help", 242.0), ("Uninstall", 342.0)];
pub const NAME: R = R::new(X + 14.0, UPDATE.y + 14.0, 400.0, 28.0);
/// What is going on, two lines at most.
pub const STATE: R = R::new(X + 14.0, UPDATE.y + 46.0, 450.0, 42.0);
pub const BAR: R = R::new(X + 14.0, UPDATE.y + 82.0, 450.0, 4.0);
pub const WORDS: R = R::new(X + 14.0, REMOVE.y + 58.0, WIDE - 220.0, 58.0);
pub const HEAD_X: f32 = X;

pub struct About<'a> {
    pub step: &'a Step,
    /// Look once a day.
    pub daily: bool,
    /// Uninstalling also deletes what the user made here.
    pub purge: bool,
    /// Whether there is an uninstaller.
    pub installed: bool,
    /// Question on top of everything, by the word on its first button.
    pub ask: Option<&'a str>,
}

pub fn state(s: &Step, installed: bool) -> String {
    match s {
        Step::Found(v) if !installed => format!("Version {v} is out. This copy was not installed, so get the new one yourself."),
        Step::Idle => "Updates come from Segue's page on GitHub.".into(),
        Step::Looking => "Looking for a newer version".into(),
        Step::Newest => "You have the newest version.".into(),
        Step::Found(v) => format!("Version {v} is ready. Segue restarts by itself and keeps your settings."),
        Step::Loading(n) => format!("Downloading, {n}%"),
        Step::Installing => "Installing. Segue closes and comes back in a moment.".into(),
        Step::Removing => "Uninstalling. Your own wallpapers come back first.".into(),
        Step::Failed(why) => (*why).into(),
    }
}

/// Whether the big button leads to the web page instead.
pub fn by_hand(s: &Step, installed: bool) -> bool {
    matches!(s, Step::Found(_)) && !installed || *s == Step::Failed(BLOCKED)
}

fn button(s: &Step, installed: bool) -> (String, bool, bool) {
    match s {
        _ if by_hand(s, installed) => ("Open download page".into(), true, true),
        Step::Found(v) => (format!("Update to {v}"), true, true),
        Step::Loading(_) => ("Stop".into(), false, true),
        Step::Looking | Step::Installing | Step::Removing => ("Look for updates".into(), false, false),
        _ => ("Look for updates".into(), true, true),
    }
}

/// In keyboard order.
pub fn items(a: &About) -> Vec<Item> {
    if let Some(yes) = a.ask {
        return dialog(yes);
    }
    let mut v = vec![];
    let mut add = |id, r, kind, name: &str, enabled| v.push(Item { id, r, kind, name: name.into(), enabled });
    let plain = |icon| Kind::Button { icon, main: false };
    add(Id::Back, R::new(20.0, 8.0, 32.0, 32.0), Kind::Icon('\u{E72B}'), "Back to settings", true);
    let (name, main, on) = button(a.step, a.installed);
    add(Id::Update, R::new(UPDATE.right() - 184.0, UPDATE.y + 32.0, 164.0, 32.0), Kind::Button { icon: None, main }, &name, on);
    add(Id::Updates, R::new(X, UPDATE.y + 96.0, WIDE, 58.0), Kind::Toggle(a.daily), "Look for updates every day", true);
    let w = (WIDE - 36.0) / 4.0;
    for (i, (icon, n)) in [('\u{E8A5}', "What's new"), ('\u{E939}', "Report a problem"), ('\u{E72E}', "Privacy"), ('\u{E838}', "Open the log folder")].into_iter().enumerate() {
        add(Id::Page(i), R::new(X + i as f32 * (w + 12.0), 270.0, w, 32.0), plain(Some(icon)), n, true);
    }
    let still = !matches!(a.step, Step::Loading(_) | Step::Installing | Step::Removing);
    add(Id::Purge, R::new(X, REMOVE.y, WIDE, 58.0), Kind::Toggle(a.purge), "Also delete what I made in Segue", a.installed && still);
    add(Id::Uninstall, R::new(REMOVE.right() - 164.0, REMOVE.y + 71.0, 144.0, 32.0), plain(None), "Uninstall Segue", a.installed && still);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::{hit, note, H};
    use crate::update::Version;

    #[test]
    fn everything_fits_and_can_be_hit() {
        for step in [Step::Idle, Step::Found(Version([10, 20, 30])), Step::Loading(7), Step::Installing] {
            let v = items(&About { step: &step, daily: false, purge: true, installed: true, ask: None });
            for (n, a) in v.iter().enumerate() {
                assert!(a.r.x >= 0.0 && a.r.y >= 0.0 && a.r.right() <= W && a.r.bottom() <= H && !a.name.is_empty());
                assert_eq!(hit(&v, a.r.x + 2.0, a.r.y + 2.0, None, None), Some(a.id));
                assert!(v[n + 1..].iter().all(|b| a.r.cut(&b.r).w * a.r.cut(&b.r).h < 0.5), "{a:?}");
            }
        }
        assert!(note(Id::Updates).is_some() && note(Id::Purge).is_some());
        assert_eq!(items(&About { step: &Step::Idle, daily: false, purge: false, installed: true, ask: Some("Uninstall") }).len(), 2);
    }

    #[test]
    fn nothing_else_happens_while_it_installs() {
        for step in [Step::Loading(1), Step::Installing, Step::Removing] {
            let v = items(&About { step: &step, daily: false, purge: false, installed: true, ask: None });
            assert!(v.iter().filter(|i| matches!(i.id, Id::Uninstall | Id::Purge)).all(|i| !i.enabled));
        }
    }
}
