//! Appearance preferences in `state.db`: active theme, independent UI/mono font overrides and
//! user-created or imported themes (ADR-0009, architecture.md › Data model).
//!
//! The engine persists structured data without duplicating the UI's token list or WCAG AA
//! contrast checks; the UI validates themes and rejects invalid stored definitions.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::{DbError, Writer};

/// The built-in theme used until the user picks another (ADR-0009).
pub const DEFAULT_THEME_NAME: &str = "Pard Dark";

const THEME_KEY: &str = "appearance_theme";
const UI_FONT_KEY: &str = "appearance_ui_font";
const MONO_FONT_KEY: &str = "appearance_mono_font";

/// A theme created, duplicated or imported by the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserTheme {
    pub name: String,
    pub kind: String,
    pub colors: BTreeMap<String, String>,
    /// What the UI generated `colors` from, or `None` for a theme written color by color.
    pub generator: Option<ThemeGenerator>,
}

/// The inputs of the UI's theme generator, kept so its controls can be restored. The engine only
/// stores them: it never reads a color or computes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeGenerator {
    /// The panel color, as the UI writes it.
    pub base: String,
    /// The accent color, as the UI writes it.
    pub accent: String,
    /// 0 to 100.
    pub contrast: u8,
}

/// The user's appearance preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appearance {
    /// Active theme name; defaults to `"Pard Dark"`.
    pub theme: String,
    /// Selected UI font family, or `None` for the bundled default (Inter).
    pub ui_font: Option<String>,
    /// Selected monospace font family, or `None` for the bundled default (Geist Mono).
    pub mono_font: Option<String>,
    /// User-created or imported themes, in stored order.
    pub themes: Vec<UserTheme>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME_NAME.to_string(),
            ui_font: None,
            mono_font: None,
            themes: Vec::new(),
        }
    }
}

fn read_pref(c: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    c.query_row("SELECT value FROM preference WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()
}

fn write_opt_pref(c: &Connection, key: &str, value: Option<&str>) -> rusqlite::Result<()> {
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, v],
            )?;
        }
        None => {
            c.execute("DELETE FROM preference WHERE key = ?1", [key])?;
        }
    }
    Ok(())
}

/// Loads the user's appearance preferences from `state.db`, falling back to defaults when unset.
pub(crate) fn load(state: &Writer) -> Result<Appearance, DbError> {
    state.call(|c| {
        let theme = read_pref(c, THEME_KEY)?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_THEME_NAME.to_string());
        let ui_font = read_pref(c, UI_FONT_KEY)?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mono_font = read_pref(c, MONO_FONT_KEY)?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut stmt = c.prepare(
            "SELECT name, kind, colors, generator FROM theme ORDER BY position ASC, name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut themes = Vec::new();
        for row in rows {
            let (name, kind, raw_colors, raw_generator) = row?;
            // Skip rows whose `colors` column is not a valid JSON object of strings (e.g. manual
            // corruption on disk) so startup still succeeds with the rest of the user's settings.
            if let Ok(colors) = serde_json::from_str::<BTreeMap<String, String>>(&raw_colors) {
                // Unreadable inputs lose the generator, not the theme.
                let generator = raw_generator.and_then(|raw| serde_json::from_str(&raw).ok());
                themes.push(UserTheme {
                    name,
                    kind,
                    colors,
                    generator,
                });
            }
        }
        Ok(Appearance {
            theme,
            ui_font,
            mono_font,
            themes,
        })
    })
}

/// Saves the user's appearance preferences atomically in `state.db`.
pub(crate) fn save(state: &Writer, appearance: Appearance) -> Result<(), DbError> {
    let serialized_themes: Vec<(i64, String, String, String, Option<String>)> = appearance
        .themes
        .into_iter()
        .enumerate()
        .filter_map(|(idx, theme)| {
            let pos = i64::try_from(idx).unwrap_or(i64::MAX);
            let colors = serde_json::to_string(&theme.colors).ok()?;
            let generator = match theme.generator {
                Some(generator) => Some(serde_json::to_string(&generator).ok()?),
                None => None,
            };
            Some((pos, theme.name, theme.kind, colors, generator))
        })
        .collect();

    state.call(move |c| {
        let tx = c.transaction()?;
        let theme_name = match appearance.theme.trim() {
            "" => DEFAULT_THEME_NAME,
            other => other,
        };
        tx.execute(
            "INSERT INTO preference (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![THEME_KEY, theme_name],
        )?;
        write_opt_pref(&tx, UI_FONT_KEY, appearance.ui_font.as_deref())?;
        write_opt_pref(&tx, MONO_FONT_KEY, appearance.mono_font.as_deref())?;

        tx.execute("DELETE FROM theme", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO theme (position, name, kind, colors, generator)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (name) DO UPDATE SET
                     position = excluded.position,
                     kind = excluded.kind,
                     colors = excluded.colors,
                     generator = excluded.generator",
            )?;
            for (pos, name, kind, colors, generator) in serialized_themes {
                insert.execute(params![pos, name, kind, colors, generator])?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;

    fn sample_theme(name: &str, kind: &str, bg: &str) -> UserTheme {
        let mut colors = BTreeMap::new();
        colors.insert("bg/app".into(), bg.into());
        colors.insert("text/primary".into(), "#EEEEEE".into());
        UserTheme {
            name: name.into(),
            kind: kind.into(),
            colors,
            generator: None,
        }
    }

    #[test]
    fn defaults_are_pard_dark_bundled_fonts_and_no_custom_themes() {
        let storage = Storage::open_in_memory().unwrap();
        assert_eq!(
            load(&storage.state).unwrap(),
            Appearance {
                theme: "Pard Dark".into(),
                ui_font: None,
                mono_font: None,
                themes: Vec::new(),
            }
        );
    }

    #[test]
    fn appearance_and_custom_themes_survive_reopen_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let saved = Appearance {
            theme: "Solarized".into(),
            ui_font: Some("Inter".into()),
            mono_font: Some("JetBrains Mono".into()),
            themes: vec![
                sample_theme("Solarized", "dark", "#002B36"),
                sample_theme("Paper", "light", "#FAF8F5"),
            ],
        };
        {
            let storage = Storage::open(dir.path()).unwrap();
            save(&storage.state, saved.clone()).unwrap();
        }
        let storage = Storage::open(dir.path()).unwrap();
        assert_eq!(load(&storage.state).unwrap(), saved);
    }

    #[test]
    fn fonts_are_independent_and_resetting_to_none_removes_the_preference() {
        let storage = Storage::open_in_memory().unwrap();
        save(
            &storage.state,
            Appearance {
                theme: "Gruvbox Dark".into(),
                ui_font: Some("Inter".into()),
                mono_font: None,
                themes: Vec::new(),
            },
        )
        .unwrap();
        let loaded = load(&storage.state).unwrap();
        assert_eq!(loaded.ui_font.as_deref(), Some("Inter"));
        assert_eq!(loaded.mono_font, None);

        save(
            &storage.state,
            Appearance {
                theme: "Gruvbox Dark".into(),
                ui_font: Some("   ".into()),
                mono_font: Some("Fira Code".into()),
                themes: Vec::new(),
            },
        )
        .unwrap();
        let loaded = load(&storage.state).unwrap();
        assert_eq!(loaded.ui_font, None);
        assert_eq!(loaded.mono_font.as_deref(), Some("Fira Code"));

        let ui_rows: i64 = storage
            .state
            .call(|c| {
                c.query_row(
                    "SELECT count(*) FROM preference WHERE key = ?1",
                    [UI_FONT_KEY],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(ui_rows, 0);
    }

    #[test]
    fn blank_theme_name_normalizes_to_default() {
        let storage = Storage::open_in_memory().unwrap();
        save(
            &storage.state,
            Appearance {
                theme: "   ".into(),
                ui_font: None,
                mono_font: None,
                themes: Vec::new(),
            },
        )
        .unwrap();
        assert_eq!(load(&storage.state).unwrap().theme, DEFAULT_THEME_NAME);
    }

    #[test]
    fn saving_replaces_removed_themes_and_deduplicates_by_name() {
        let storage = Storage::open_in_memory().unwrap();
        save(
            &storage.state,
            Appearance {
                theme: "Ayu Dark".into(),
                ui_font: None,
                mono_font: None,
                themes: vec![
                    sample_theme("First", "dark", "#111111"),
                    sample_theme("Second", "light", "#FFFFFF"),
                ],
            },
        )
        .unwrap();

        save(
            &storage.state,
            Appearance {
                theme: "First".into(),
                ui_font: None,
                mono_font: None,
                themes: vec![
                    sample_theme("First", "dark", "#111111"),
                    sample_theme("First", "dark", "#222222"),
                ],
            },
        )
        .unwrap();

        let loaded = load(&storage.state).unwrap();
        assert_eq!(loaded.themes.len(), 1);
        assert_eq!(loaded.themes[0].name, "First");
        assert_eq!(
            loaded.themes[0].colors.get("bg/app").map(String::as_str),
            Some("#222222")
        );
    }

    #[test]
    fn generator_inputs_round_trip_and_leave_when_the_theme_drops_them() {
        let dir = tempfile::tempdir().unwrap();
        let generated = UserTheme {
            generator: Some(ThemeGenerator {
                base: "lch(5.52 0.4 272)".into(),
                accent: "#6B57D6".into(),
                contrast: 72,
            }),
            ..sample_theme("Night", "dark", "#10141C")
        };
        let mut saved = Appearance {
            theme: "Night".into(),
            themes: vec![generated, sample_theme("Paper", "light", "#FAF8F5")],
            ..Appearance::default()
        };
        {
            let storage = Storage::open(dir.path()).unwrap();
            save(&storage.state, saved.clone()).unwrap();
        }
        let storage = Storage::open(dir.path()).unwrap();
        assert_eq!(load(&storage.state).unwrap(), saved);

        saved.themes[0].generator = None;
        save(&storage.state, saved.clone()).unwrap();
        assert_eq!(load(&storage.state).unwrap(), saved);
    }

    #[test]
    fn unreadable_generator_inputs_keep_the_theme() {
        let storage = Storage::open_in_memory().unwrap();
        storage
            .state
            .call(|c| {
                c.execute(
                    "INSERT INTO theme (position, name, kind, colors, generator)
                     VALUES (0, 'Night', 'dark', '{}', '{not json')",
                    [],
                )
            })
            .unwrap();
        let loaded = load(&storage.state).unwrap();
        assert_eq!(loaded.themes.len(), 1);
        assert_eq!(loaded.themes[0].generator, None);
    }

    #[test]
    fn corrupt_theme_colors_json_on_disk_is_skipped_without_failing_load() {
        let storage = Storage::open_in_memory().unwrap();
        save(
            &storage.state,
            Appearance {
                theme: "Valid".into(),
                ui_font: Some("Inter".into()),
                mono_font: None,
                themes: vec![sample_theme("Valid", "dark", "#10141C")],
            },
        )
        .unwrap();
        storage
            .state
            .call(|c| {
                c.execute(
                    "INSERT INTO theme (position, name, kind, colors) VALUES (1, 'Broken', 'dark', '{not json')",
                    [],
                )
            })
            .unwrap();

        let loaded = load(&storage.state).unwrap();
        assert_eq!(loaded.theme, "Valid");
        assert_eq!(loaded.ui_font.as_deref(), Some("Inter"));
        assert_eq!(loaded.themes.len(), 1);
        assert_eq!(loaded.themes[0].name, "Valid");
    }
}
