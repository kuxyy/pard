//! Cross-platform installed font family enumeration (ADR-0009).
//!
//! Scans the OS font directories and reads only the OpenType/TrueType `name` table of each
//! `.ttf`, `.otf`, `.ttc` and `.otc` file (pure safe Rust, no FFI, no external crates).
//! [`system_fonts_in_dirs`] accepts explicit directories so tests run deterministically offline
//! against fixture files.

use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Safety caps against malformed or adversarial font files and deeply nested directories.
const MAX_DIR_DEPTH: usize = 8;
const MAX_TTC_FONTS: u32 = 256;
const MAX_SFNT_TABLES: u16 = 512;
const MAX_NAME_TABLE_BYTES: u32 = 4 * 1024 * 1024;

const NAME_ID_FONT_FAMILY: u16 = 1;
const NAME_ID_TYPOGRAPHIC_FAMILY: u16 = 16;

const PLATFORM_UNICODE: u16 = 0;
const PLATFORM_MACINTOSH: u16 = 1;
const PLATFORM_WINDOWS: u16 = 3;

const WINDOWS_ENC_UNICODE_BMP: u16 = 1;
const WINDOWS_ENC_UNICODE_FULL: u16 = 10;
const WINDOWS_LANG_EN_US: u16 = 0x0409;

const MAC_ENC_ROMAN: u16 = 0;
const MAC_LANG_ENGLISH: u16 = 0;

/// Returns the sorted, case-insensitively deduplicated font family names installed on this
/// machine. Intended to be called from a blocking worker thread so the UI never stalls.
pub fn system_fonts() -> Vec<String> {
    system_fonts_in_dirs(&default_font_dirs())
}

/// Returns the sorted, case-insensitively deduplicated font family names found under `dirs`.
/// Non-existent or unreadable directories and malformed font files are skipped silently.
pub fn system_fonts_in_dirs(dirs: &[PathBuf]) -> Vec<String> {
    let mut raw_names = BTreeSet::new();
    let mut visited_dirs = HashSet::new();

    for dir in dirs {
        walk_dir(dir, 0, &mut visited_dirs, &mut raw_names);
    }

    let mut seen_lower = HashSet::new();
    let mut families: Vec<String> = raw_names
        .into_iter()
        .filter(|name| seen_lower.insert(name.to_lowercase()))
        .collect();
    families.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    families
}

fn default_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        dirs.push(windir.join("Fonts"));
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local_app_data)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }

    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Library").join("Fonts"));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(xdg_data) = std::env::var_os("XDG_DATA_HOME") {
            dirs.push(PathBuf::from(xdg_data).join("fonts"));
        } else if let Some(home) = std::env::var_os("HOME") {
            dirs.push(
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("fonts"),
            );
        }
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".fonts"));
        }
    }

    dirs
}

fn walk_dir(
    dir: &Path,
    depth: usize,
    visited_dirs: &mut HashSet<PathBuf>,
    out: &mut BTreeSet<String>,
) {
    if depth > MAX_DIR_DEPTH {
        return;
    }
    let Ok(canonical) = fs::canonicalize(dir) else {
        return;
    };
    if !visited_dirs.insert(canonical) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            walk_dir(&path, depth + 1, visited_dirs, out);
        } else if meta.is_file()
            && has_font_extension(&path)
            && let Ok(mut file) = File::open(&path)
        {
            for family in extract_font_families(&mut file) {
                out.insert(family);
            }
        }
    }
}

fn has_font_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc"
            )
        })
}

/// Extracts family names from an OpenType/TrueType font or font collection stream.
pub(crate) fn extract_font_families<R: Read + Seek>(reader: &mut R) -> Vec<String> {
    let mut magic = [0u8; 4];
    if reader.seek(SeekFrom::Start(0)).is_err() || reader.read_exact(&mut magic).is_err() {
        return Vec::new();
    }

    if &magic == b"ttcf" {
        extract_ttc_families(reader)
    } else if is_sfnt_magic(&magic) {
        extract_sfnt_family(reader, 0).into_iter().collect()
    } else {
        Vec::new()
    }
}

fn is_sfnt_magic(magic: &[u8; 4]) -> bool {
    matches!(
        magic,
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"typ1"
    )
}

fn extract_ttc_families<R: Read + Seek>(reader: &mut R) -> Vec<String> {
    // TTC header: tag(4), majorVersion(2), minorVersion(2), numFonts(4), offsets[numFonts](4 each).
    let mut rest = [0u8; 8];
    if reader.read_exact(&mut rest).is_err() {
        return Vec::new();
    }
    let num_fonts = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]).min(MAX_TTC_FONTS);
    let mut offsets = Vec::with_capacity(usize::try_from(num_fonts).unwrap_or(0));
    let mut buf = [0u8; 4];
    for _ in 0..num_fonts {
        if reader.read_exact(&mut buf).is_err() {
            break;
        }
        offsets.push(u64::from(u32::from_be_bytes(buf)));
    }

    let mut families = Vec::new();
    for offset in offsets {
        if let Some(family) = extract_sfnt_family(reader, offset) {
            families.push(family);
        }
    }
    families
}

fn extract_sfnt_family<R: Read + Seek>(reader: &mut R, sfnt_offset: u64) -> Option<String> {
    reader.seek(SeekFrom::Start(sfnt_offset)).ok()?;
    let mut header = [0u8; 12];
    reader.read_exact(&mut header).ok()?;
    let magic = [header[0], header[1], header[2], header[3]];
    if !is_sfnt_magic(&magic) {
        return None;
    }
    let num_tables = u16::from_be_bytes([header[4], header[5]]).min(MAX_SFNT_TABLES);

    let mut name_offset = None;
    let mut name_length = 0u32;
    let mut record = [0u8; 16];
    for _ in 0..num_tables {
        reader.read_exact(&mut record).ok()?;
        if &record[0..4] == b"name" {
            name_offset = Some(u64::from(u32::from_be_bytes([
                record[8], record[9], record[10], record[11],
            ])));
            name_length = u32::from_be_bytes([record[12], record[13], record[14], record[15]]);
            break;
        }
    }

    let offset = name_offset?;
    if !(6..=MAX_NAME_TABLE_BYTES).contains(&name_length) {
        return None;
    }

    reader.seek(SeekFrom::Start(offset)).ok()?;
    let mut table = vec![0u8; usize::try_from(name_length).ok()?];
    reader.read_exact(&mut table).ok()?;
    parse_name_table(&table)
}

fn parse_name_table(table: &[u8]) -> Option<String> {
    if table.len() < 6 {
        return None;
    }
    let count = usize::from(read_u16(table, 2)?);
    let string_offset = usize::from(read_u16(table, 4)?);
    if string_offset > table.len() {
        return None;
    }

    let mut best_typographic: Option<(u8, String)> = None;
    let mut best_family: Option<(u8, String)> = None;

    for i in 0..count {
        let base = 6usize.checked_add(i.checked_mul(12)?)?;
        if base.checked_add(12)? > table.len() {
            break;
        }
        let platform_id = read_u16(table, base)?;
        let encoding_id = read_u16(table, base + 2)?;
        let language_id = read_u16(table, base + 4)?;
        let name_id = read_u16(table, base + 6)?;
        let length = usize::from(read_u16(table, base + 8)?);
        let offset = usize::from(read_u16(table, base + 10)?);

        if name_id != NAME_ID_TYPOGRAPHIC_FAMILY && name_id != NAME_ID_FONT_FAMILY {
            continue;
        }

        let start = string_offset.checked_add(offset)?;
        let end = start.checked_add(length)?;
        let bytes = table.get(start..end)?;

        let Some((rank, decoded)) =
            decode_name_record(platform_id, encoding_id, language_id, bytes)
        else {
            continue;
        };
        let Some(clean) = sanitize_family_name(&decoded) else {
            continue;
        };

        let slot = if name_id == NAME_ID_TYPOGRAPHIC_FAMILY {
            &mut best_typographic
        } else {
            &mut best_family
        };
        if slot.as_ref().is_none_or(|(best_rank, _)| rank > *best_rank) {
            *slot = Some((rank, clean));
        }
    }

    best_typographic.or(best_family).map(|(_, name)| name)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let pair: [u8; 2] = bytes.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(pair))
}

fn decode_name_record(
    platform_id: u16,
    encoding_id: u16,
    language_id: u16,
    bytes: &[u8],
) -> Option<(u8, String)> {
    match (platform_id, encoding_id) {
        (PLATFORM_WINDOWS, WINDOWS_ENC_UNICODE_BMP | WINDOWS_ENC_UNICODE_FULL) => {
            let text = decode_utf16_be(bytes)?;
            let rank = if language_id == WINDOWS_LANG_EN_US {
                4
            } else {
                2
            };
            Some((rank, text))
        }
        (PLATFORM_UNICODE, _) => Some((3, decode_utf16_be(bytes)?)),
        (PLATFORM_MACINTOSH, MAC_ENC_ROMAN) if language_id == MAC_LANG_ENGLISH => {
            // Only accept printable ASCII from MacRoman fallback to avoid mojibake.
            if bytes.iter().all(|b| b.is_ascii() && !b.is_ascii_control()) {
                Some((1, String::from_utf8_lossy(bytes).into_owned()))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn decode_utf16_be(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_be_bytes(pair))
        .collect();
    String::from_utf16(&units).ok()
}

fn sanitize_family_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.starts_with('@')
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Builds a minimal valid SFNT (`ttf` or `otf`) binary containing only a `name` table.
    fn build_sfnt(magic: [u8; 4], records: &[(u16, u16, u16, u16, &[u8])]) -> Vec<u8> {
        let mut string_storage = Vec::new();
        let mut encoded_records = Vec::new();
        for &(platform_id, encoding_id, language_id, name_id, value) in records {
            let offset = u16::try_from(string_storage.len()).unwrap();
            let length = u16::try_from(value.len()).unwrap();
            string_storage.extend_from_slice(value);
            encoded_records.extend_from_slice(&platform_id.to_be_bytes());
            encoded_records.extend_from_slice(&encoding_id.to_be_bytes());
            encoded_records.extend_from_slice(&language_id.to_be_bytes());
            encoded_records.extend_from_slice(&name_id.to_be_bytes());
            encoded_records.extend_from_slice(&length.to_be_bytes());
            encoded_records.extend_from_slice(&offset.to_be_bytes());
        }

        let string_offset = u16::try_from(6 + encoded_records.len()).unwrap();
        let mut name_table = Vec::new();
        name_table.extend_from_slice(&0u16.to_be_bytes()); // format 0
        name_table.extend_from_slice(&u16::try_from(records.len()).unwrap().to_be_bytes());
        name_table.extend_from_slice(&string_offset.to_be_bytes());
        name_table.extend_from_slice(&encoded_records);
        name_table.extend_from_slice(&string_storage);

        let table_offset = 12u32 + 16u32; // SFNT header + 1 table record
        let table_length = u32::try_from(name_table.len()).unwrap();

        let mut font = Vec::new();
        font.extend_from_slice(&magic);
        font.extend_from_slice(&1u16.to_be_bytes()); // numTables
        font.extend_from_slice(&[0u8; 6]); // searchRange, entrySelector, rangeShift
        font.extend_from_slice(b"name");
        font.extend_from_slice(&0u32.to_be_bytes()); // checksum
        font.extend_from_slice(&table_offset.to_be_bytes());
        font.extend_from_slice(&table_length.to_be_bytes());
        font.extend_from_slice(&name_table);
        font
    }

    fn utf16_be(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_be_bytes).collect()
    }

    /// Builds a minimal valid TrueType Collection (`.ttc`) containing multiple SFNT faces.
    fn build_ttc(faces: &[Vec<u8>]) -> Vec<u8> {
        let header_size = 12 + 4 * faces.len();
        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&1u16.to_be_bytes()); // majorVersion
        ttc.extend_from_slice(&0u16.to_be_bytes()); // minorVersion
        ttc.extend_from_slice(&u32::try_from(faces.len()).unwrap().to_be_bytes());

        let mut offset = header_size;
        let mut adjusted_faces = Vec::new();
        for face in faces {
            ttc.extend_from_slice(&u32::try_from(offset).unwrap().to_be_bytes());
            // Adjust the `name` table offset inside each SFNT record by `offset`.
            let mut patched = face.clone();
            let orig_table_offset =
                u32::from_be_bytes([patched[20], patched[21], patched[22], patched[23]]);
            let new_table_offset = orig_table_offset + u32::try_from(offset).unwrap();
            patched[20..24].copy_from_slice(&new_table_offset.to_be_bytes());
            offset += patched.len();
            adjusted_faces.push(patched);
        }
        for face in adjusted_faces {
            ttc.extend_from_slice(&face);
        }
        ttc
    }

    #[test]
    fn prefers_typographic_family_over_legacy_family_name() {
        let legacy = utf16_be("Geist Light");
        let typographic = utf16_be("Geist");
        let otf = build_sfnt(
            *b"OTTO",
            &[
                (
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &legacy,
                ),
                (
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_TYPOGRAPHIC_FAMILY,
                    &typographic,
                ),
            ],
        );
        assert_eq!(
            extract_font_families(&mut Cursor::new(otf)),
            vec!["Geist".to_string()]
        );
    }

    #[test]
    fn extracts_every_face_from_a_font_collection() {
        let first = utf16_be("JetBrains Mono");
        let second = utf16_be("Inter");
        let ttc = build_ttc(&[
            build_sfnt(
                [0x00, 0x01, 0x00, 0x00],
                &[(
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &first,
                )],
            ),
            build_sfnt(
                *b"OTTO",
                &[(PLATFORM_UNICODE, 3, 0, NAME_ID_FONT_FAMILY, &second)],
            ),
        ]);
        assert_eq!(
            extract_font_families(&mut Cursor::new(ttc)),
            vec!["JetBrains Mono".to_string(), "Inter".to_string()]
        );
    }

    #[test]
    fn enumerates_injected_directories_deterministically_and_filters_hidden_and_corrupt_files() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("nested").join("mono");
        fs::create_dir_all(&nested).unwrap();

        let inter = utf16_be("Inter");
        let inter_lower = utf16_be("inter");
        let fira = utf16_be("Fira Code");
        let hidden_mac = utf16_be(".SF NS");
        let vertical_win = utf16_be("@Yu Gothic");

        fs::write(
            dir.path().join("inter.ttf"),
            build_sfnt(
                [0x00, 0x01, 0x00, 0x00],
                &[(
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &inter,
                )],
            ),
        )
        .unwrap();
        // Duplicate with different casing in a nested folder + uppercase extension.
        fs::write(
            nested.join("INTER-DUP.TTF"),
            build_sfnt(
                [0x00, 0x01, 0x00, 0x00],
                &[(
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &inter_lower,
                )],
            ),
        )
        .unwrap();
        fs::write(
            nested.join("fira.otf"),
            build_sfnt(
                *b"OTTO",
                &[(
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &fira,
                )],
            ),
        )
        .unwrap();
        // MacRoman fallback.
        fs::write(
            dir.path().join("classic.ttf"),
            build_sfnt(
                *b"true",
                &[(
                    PLATFORM_MACINTOSH,
                    MAC_ENC_ROMAN,
                    MAC_LANG_ENGLISH,
                    NAME_ID_FONT_FAMILY,
                    b"Cascadia Mono",
                )],
            ),
        )
        .unwrap();
        // Hidden macOS & vertical Windows aliases must be excluded.
        fs::write(
            dir.path().join("hidden.ttf"),
            build_sfnt(
                [0x00, 0x01, 0x00, 0x00],
                &[(
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &hidden_mac,
                )],
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("vertical.ttf"),
            build_sfnt(
                [0x00, 0x01, 0x00, 0x00],
                &[(
                    PLATFORM_WINDOWS,
                    WINDOWS_ENC_UNICODE_BMP,
                    WINDOWS_LANG_EN_US,
                    NAME_ID_FONT_FAMILY,
                    &vertical_win,
                )],
            ),
        )
        .unwrap();
        // Truncated/corrupt font and non-font file must be ignored cleanly.
        fs::write(dir.path().join("corrupt.ttf"), b"not a font").unwrap();
        fs::write(dir.path().join("readme.txt"), b"hello").unwrap();

        let missing_dir = dir.path().join("does-not-exist");
        let fonts = system_fonts_in_dirs(&[missing_dir, dir.path().to_path_buf()]);
        assert_eq!(fonts, vec!["Cascadia Mono", "Fira Code", "Inter"]);
    }
}
