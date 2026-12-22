//! The color a pard project or a saved view is drawn in: the name of one hue of the UI's palette
//! (`red`, `teal`), which the UI maps to a theme token. Like [`crate::icon_name`], the engine
//! does not keep the palette: it only keeps names that look like one, so a color a newer pard
//! adds survives this build and is drawn as no color.

use serde::{Deserialize, Serialize};

/// The longest color name kept, in characters.
pub const COLOR_NAME_MAX_CHARS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ColorName(String);

impl ColorName {
    /// The name, if it looks like one: lowercase words of letters joined by single hyphens, at
    /// most [`COLOR_NAME_MAX_CHARS`] characters.
    pub fn new(name: &str) -> Option<ColorName> {
        let well_formed = name.len() <= COLOR_NAME_MAX_CHARS
            && name
                .split('-')
                .all(|word| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase()));
        well_formed.then(|| ColorName(name.to_string()))
    }

    /// The color a stored or received name stands for; `None`, no color, for one that does not
    /// look like a name.
    pub fn read(name: Option<&str>) -> Option<ColorName> {
        name.and_then(|name| ColorName::new(name.trim()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
