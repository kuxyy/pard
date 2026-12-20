//! The icon a pard project or a saved view is drawn with: the name of one Keyline drawing
//! (`box`, `rocket`, `git-branch`), which the UI maps to its path data. The engine does not keep
//! the catalogue: it only keeps names that look like one, so a name this build's UI does not know
//! is kept as it is and drawn as the UI's fallback.

use serde::{Deserialize, Serialize};

/// The longest icon name kept, in characters. Keyline's longest is under 40.
pub const ICON_NAME_MAX_CHARS: usize = 64;

/// What a project wears when it has no icon of its own.
pub const PROJECT_DEFAULT_ICON: &str = "box";

/// What a saved view wears when it has no icon of its own: the sidebar's Views drawing.
pub const VIEW_DEFAULT_ICON: &str = "layers";

/// The names the twelve icons of the first projects were stored under, and the Keyline drawing
/// each one was (2026-12-19: the closed set became every Keyline icon).
const LEGACY: [(&str, &str); 12] = [
    ("Cube", "box"),
    ("Rocket", "rocket"),
    ("Bolt", "zap"),
    ("Bug", "bug"),
    ("Book", "book-open"),
    ("Globe", "globe"),
    ("Terminal", "terminal"),
    ("Palette", "palette"),
    ("Wrench", "wrench"),
    ("Flask", "flask-conical"),
    ("Star", "star"),
    ("Heart", "heart"),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IconName(String);

impl IconName {
    /// The name, if it looks like a Keyline name: lowercase words of letters and digits joined by
    /// single hyphens, at most [`ICON_NAME_MAX_CHARS`] characters.
    pub fn new(name: &str) -> Option<IconName> {
        let well_formed = !name.is_empty()
            && name.chars().count() <= ICON_NAME_MAX_CHARS
            && name.split('-').all(|word| {
                !word.is_empty()
                    && word
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            });
        well_formed.then(|| IconName(name.to_string()))
    }

    /// The icon a stored or received name stands for: a name of the first twelve reads as its
    /// Keyline drawing, and one that does not look like a name reads as `fallback`.
    pub fn read(name: &str, fallback: &str) -> IconName {
        let name = name.trim();
        if let Some((_, keyline)) = LEGACY.iter().find(|(old, _)| *old == name) {
            return IconName((*keyline).to_string());
        }
        IconName::new(name).unwrap_or_else(|| IconName(fallback.to_string()))
    }

    /// A project's icon from a stored or received name; see [`IconName::read`].
    pub fn project(name: &str) -> IconName {
        IconName::read(name, PROJECT_DEFAULT_ICON)
    }

    /// A saved view's icon from a stored or received name; see [`IconName::read`].
    pub fn view(name: &str) -> IconName {
        IconName::read(name, VIEW_DEFAULT_ICON)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for IconName {
    /// The project default, the cube.
    fn default() -> Self {
        IconName(PROJECT_DEFAULT_ICON.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyline_name_is_kept_as_it_is() {
        for name in ["box", "git-branch", "arrow-up-0-1", "layers"] {
            assert_eq!(IconName::project(name).as_str(), name);
        }
    }

    #[test]
    fn the_first_twelve_names_read_as_their_keyline_drawing() {
        assert_eq!(IconName::project("Cube").as_str(), "box");
        assert_eq!(IconName::project("Bolt").as_str(), "zap");
        assert_eq!(IconName::project("Flask").as_str(), "flask-conical");
        assert_eq!(IconName::view("Book").as_str(), "book-open");
    }

    #[test]
    fn a_name_that_is_not_one_reads_as_the_fallback() {
        let long = "a".repeat(ICON_NAME_MAX_CHARS + 1);
        for bad in [
            "",
            "Dragon",
            "two  spaces",
            "-box",
            "box-",
            "box--open",
            "bo_x",
            "<svg>",
            long.as_str(),
        ] {
            assert_eq!(
                IconName::project(bad).as_str(),
                PROJECT_DEFAULT_ICON,
                "{bad:?}"
            );
            assert_eq!(IconName::view(bad).as_str(), VIEW_DEFAULT_ICON, "{bad:?}");
            assert!(IconName::new(bad).is_none(), "{bad:?}");
        }
    }
}
