//! `control.nacp` as readable text: name, publisher, version and settings of a game.
//!
//! [`to_json`] gives JSON with a comment above every value, which can be edited and kept in a
//! repository. [`from_json`] turns it back into the file, for example for
//! [`Changes::control`](crate::Changes::control):
//!
//! ```
//! let text = r#"{
//!   // "all" is for every language, single ones win over it
//!   "titles": {
//!     "all": {"name": "My Game", "publisher": "Me"},
//!     "French": {"name": "Mon jeu"}
//!   },
//!   "display_version": "2.0.0|{version}",
//!   "user_save_data_size": "3 MB"
//! }"#;
//! let file = nsp_patch::nacp::from_json(text, "1.0")?;
//! assert_eq!(file.len(), 0x4000);
//! assert!(nsp_patch::nacp::to_json(&file)?.contains(r#""display_version": "2.0.0|1.0""#));
//! # Ok::<(), nsp_patch::Error>(())
//! ```
//!
//! The settings are explained on [switchbrew](https://switchbrew.org/wiki/NACP). Those without
//! a name here are kept as bytes under `"other"`, so an unedited file stays the same.
use crate::error::*;
use crate::util::*;
use serde_json::{Map, Value};
use std::fmt::Write;

const SIZE: usize = 0x4000;
const TITLE: usize = 0x300;
const NAME: usize = 0x200;
/// 0 if the titles are stored as they are, 1 if they are compressed.
const TITLES_FORMAT: usize = 0x3215;
const LANGUAGES: [&str; 16] = [
    "AmericanEnglish",
    "BritishEnglish",
    "Japanese",
    "French",
    "German",
    "LatinAmericanSpanish",
    "Spanish",
    "Italian",
    "Dutch",
    "CanadianFrench",
    "Portuguese",
    "Russian",
    "Korean",
    "TraditionalChinese",
    "SimplifiedChinese",
    "BrazilianPortuguese",
];

#[derive(Clone, Copy)]
enum Kind {
    /// text with room for this many bytes, the last of them 0
    Text(usize),
    /// one byte that stands for one of these names
    Choice(&'static [&'static str]),
    /// a number with this many bytes
    Number(usize),
    Languages,
    /// one signed byte for each rating organization, -1 = none
    Ages,
    Size,
    Id,
    /// eight ids
    Ids,
}
use Kind::*;

struct Field {
    name: &'static str,
    at: usize,
    kind: Kind,
    help: &'static str,
}

const fn field(name: &'static str, at: usize, kind: Kind, help: &'static str) -> Field {
    Field {
        name,
        at,
        kind,
        help,
    }
}

const NONE_REQUIRED: Kind = Choice(&["None", "Required"]);
const TITLES_HELP: &str = "Name and publisher in the HOME Menu. \"all\" is for every language, single ones can be \
                           added: \"Japanese\": {\"name\": \"…\"}";
const OTHER_HELP: &str = "Settings without a name here, as offset and bytes";

/// Written above the first field of each section.
const SECTIONS: [(&str, &str); 3] = [
    ("display_version", "Version"),
    ("startup_user_account", "Behavior on the console"),
    (
        "presence_group_id",
        "IDs and storage: do not change, or save data and DLC may go missing",
    ),
];

/// Left out when 0, as most games do not use them.
const OPTIONAL: usize = 0x3100;

/// In the order of the text.
const FIELDS: [Field; 40] = [
    field(
        "display_version",
        0x3060,
        Text(0x10),
        "Version in the HOME Menu, 15 characters at most. {version} is replaced with the patch version",
    ),
    field("isbn", 0x3000, Text(0x25), "ISBN, empty for games"),
    field(
        "startup_user_account",
        0x3025,
        Choice(&[
            "None",
            "Required",
            "RequiredWithNetworkServiceAccountAvailable",
        ]),
        "Choose a user when the game starts",
    ),
    field(
        "user_account_switch_lock",
        0x3026,
        Choice(&["Disable", "Enable"]),
        "Lock against switching the user",
    ),
    field(
        "supported_languages",
        0x302c,
        Languages,
        "Languages the game offers",
    ),
    field(
        "screenshot",
        0x3034,
        Choice(&["Allow", "Deny"]),
        "Screenshots with the capture button",
    ),
    field(
        "video_capture",
        0x3035,
        Choice(&["Disable", "Manual", "Enable"]),
        "Video recording with the capture button. Manual = the game has to set it up itself",
    ),
    field(
        "data_loss_confirmation",
        0x3036,
        NONE_REQUIRED,
        "Warn about unsaved data before closing the game",
    ),
    field(
        "play_log_policy",
        0x3037,
        Choice(&["Open", "LogOnly", "None", "Closed"]),
        "How play time records are handled",
    ),
    field(
        "parental_control",
        0x3030,
        Number(4),
        "Parental control flags as a number, 0 = none",
    ),
    field(
        "rating_age",
        0x3040,
        Ages,
        "Age rating per organization, CERO = Japan, 0 = all ages",
    ),
    field(
        "attribute",
        0x3028,
        Number(4),
        "Special attributes as a number, 0 = none",
    ),
    field(
        "logo_type",
        0x30f0,
        Choice(&["LicensedByNintendo", "DistributedByNintendo", "Nintendo"]),
        "Text next to the Nintendo logo at startup",
    ),
    field(
        "logo_handling",
        0x30f1,
        Choice(&["Auto", "Manual"]),
        "Who hides the startup logo: Auto = console, Manual = game",
    ),
    field(
        "add_on_content_registration_type",
        0x3027,
        Choice(&["AllOnLaunch", "OnDemand"]),
        "When DLC is registered",
    ),
    field(
        "runtime_add_on_content_install",
        0x30f2,
        Choice(&[
            "Deny",
            "AllowAppend",
            "AllowAppendButDontDownloadWhenUsingNetwork",
        ]),
        "Install DLC while the game is running",
    ),
    field(
        "runtime_parameter_delivery",
        0x30f3,
        Choice(&["Always", "AlwaysIfUserStateMatched", "OnRestart"]),
        "When launch parameters are passed to the running game",
    ),
    field(
        "crash_report",
        0x30f6,
        Choice(&["Deny", "Allow"]),
        "Error reports after a crash",
    ),
    field(
        "hdcp",
        0x30f7,
        NONE_REQUIRED,
        "Copy protection on the HDMI output",
    ),
    field(
        "presence_group_id",
        0x3038,
        Id,
        "Group for the online status shown to friends",
    ),
    field(
        "add_on_content_base_id",
        0x3070,
        Id,
        "DLC IDs start from this ID",
    ),
    field(
        "save_data_owner_id",
        0x3078,
        Id,
        "Game that owns the save data",
    ),
    field(
        "user_save_data_size",
        0x3080,
        Size,
        "Space for save data per user",
    ),
    field(
        "user_save_data_journal_size",
        0x3088,
        Size,
        "Buffer for writing that save data safely",
    ),
    field(
        "device_save_data_size",
        0x3090,
        Size,
        "Space for save data shared by the whole console, 0 = none",
    ),
    field(
        "device_save_data_journal_size",
        0x3098,
        Size,
        "Buffer for writing that save data safely",
    ),
    field(
        "bcat_delivery_cache_size",
        0x30a0,
        Size,
        "Space for data Nintendo sends in the background, 0 = none",
    ),
    field(
        "application_error_code_category",
        0x30a8,
        Text(8),
        "Prefix for the game's own error codes, empty = none",
    ),
    field(
        "local_communication_ids",
        0x30b0,
        Ids,
        "Games this one can play with locally. A single ID fills all 8 slots",
    ),
    field(
        "pseudo_device_id_seed",
        0x30f8,
        Id,
        "Basis for the anonymous device ID",
    ),
    field(
        "user_save_data_size_max",
        0x3148,
        Size,
        "Space the save data per user can grow to",
    ),
    field(
        "user_save_data_journal_size_max",
        0x3150,
        Size,
        "Size its buffer can grow to",
    ),
    field(
        "device_save_data_size_max",
        0x3158,
        Size,
        "Space the save data of the console can grow to",
    ),
    field(
        "device_save_data_journal_size_max",
        0x3160,
        Size,
        "Size its buffer can grow to",
    ),
    field(
        "temporary_storage_size",
        0x3168,
        Size,
        "Space for files that are deleted when the game closes",
    ),
    field(
        "cache_storage_size",
        0x3170,
        Size,
        "Space for files the game can make again",
    ),
    field(
        "cache_storage_journal_size",
        0x3178,
        Size,
        "Buffer for writing these files safely",
    ),
    field(
        "cache_storage_total_size_max",
        0x3180,
        Size,
        "Space such files and their buffer can grow to",
    ),
    field(
        "cache_storage_index_max",
        0x3188,
        Number(2),
        "Highest number of a cache storage",
    ),
    field(
        "program_index",
        0x3212,
        Number(1),
        "Number of the program in games that have several",
    ),
];

fn bad(text: impl Into<String>) -> Error {
    Error::BadNacp(text.into())
}

fn json(s: &str) -> String {
    Value::from(s).to_string()
}

/// Text up to the first 0.
fn text_at(b: &[u8]) -> Res<&str> {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    std::str::from_utf8(&b[..end]).map_err(|_| Error::Damaged("control.nacp"))
}

fn number(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |n, c| n << 8 | *c as u64)
}

/// The stored value as JSON.
fn readable(b: &[u8], f: &Field) -> Res<String> {
    let id = |n: usize| format!("\"{:016x}\"", u64_at(b, f.at + 8 * n));
    Ok(match f.kind {
        Text(n) => json(text_at(&b[f.at..f.at + n])?),
        Choice(names) => match names.get(b[f.at] as usize) {
            Some(name) => json(name),
            None => b[f.at].to_string(),
        },
        Number(n) => number(&b[f.at..f.at + n]).to_string(),
        Languages => match u32_at(b, f.at) {
            n if n >> LANGUAGES.len() != 0 => n.to_string(),
            n => {
                let names = LANGUAGES
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| n >> i & 1 == 1);
                format!(
                    "[{}]",
                    names.map(|(_, l)| json(l)).collect::<Vec<_>>().join(", ")
                )
            }
        },
        Ages => {
            let ages = b[f.at..f.at + 32]
                .iter()
                .enumerate()
                .filter(|(_, a)| **a != 0xff);
            let name = |i: usize| {
                if i == 0 {
                    "CERO".to_string()
                } else {
                    i.to_string()
                }
            };
            let ages: Vec<_> = ages
                .map(|(i, a)| format!("\"{}\": {}", name(i), *a as i8))
                .collect();
            format!("{{{}}}", ages.join(", "))
        }
        Size => match u64_at(b, f.at) {
            0 => "0".into(),
            n if n % (1 << 20) == 0 => format!("\"{} MB\"", n >> 20),
            n if n % 1024 == 0 => format!("\"{} KB\"", n >> 10),
            n => n.to_string(),
        },
        Id => id(0),
        Ids if (1..8).all(|n| id(n) == id(0)) => id(0),
        Ids => format!("[{}]", (0..8).map(id).collect::<Vec<_>>().join(", ")),
    })
}

fn put_text(b: &mut [u8], at: usize, size: usize, text: &str, what: &str) -> Res<()> {
    if text.len() >= size {
        return Err(bad(format!(
            "{what} is {} bytes long, {} are allowed",
            text.len(),
            size - 1
        )));
    }
    put(b, at, text.as_bytes());
    b[at + text.len()] = 0;
    Ok(())
}

/// Writes a JSON value; the opposite of [`readable`].
fn store(b: &mut [u8], f: &Field, v: &Value, version: &str) -> Res<()> {
    let wrong = |allowed: &str| bad(format!("{}: {v} is not possible, use {allowed}", f.name));
    let whole = |bytes: usize| v.as_u64().filter(|n| bytes == 8 || n >> (8 * bytes) == 0);
    let id = |v: &Value| {
        let s = v
            .as_str()
            .filter(|s| (1..=16).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit()));
        s.and_then(|s| u64::from_str_radix(s, 16).ok())
            .ok_or_else(|| wrong("an ID with 16 hex digits"))
    };
    match f.kind {
        Text(size) => {
            let s = v.as_str().ok_or_else(|| wrong("text"))?;
            put_text(b, f.at, size, &s.replace("{version}", version), f.name)?;
        }
        Choice(names) => {
            let i = match v.as_str() {
                Some(s) => names.iter().position(|n| *n == s).map(|i| i as u64),
                None => whole(1),
            };
            b[f.at] = i.ok_or_else(|| wrong(&names.join(" or ")))? as u8;
        }
        Number(n) => {
            let v = whole(n)
                .ok_or_else(|| wrong(&format!("a number up to {}", (1u64 << (8 * n)) - 1)))?;
            put(b, f.at, &v.to_le_bytes()[..n]);
        }
        Languages => {
            let bit = |l: &Value| LANGUAGES.iter().position(|n| l == n).map(|i| 1u32 << i);
            let flags = match v {
                Value::Array(list) => list.iter().try_fold(0, |all, l| Some(all | bit(l)?)),
                _ => whole(4).map(|n| n as u32),
            };
            put(
                b,
                f.at,
                &flags
                    .ok_or_else(|| wrong(&LANGUAGES.join(", ")))?
                    .to_le_bytes(),
            );
        }
        Ages => {
            let wrong = || wrong("{\"CERO\": age}");
            b[f.at..f.at + 32].fill(0xff);
            for (who, age) in v.as_object().ok_or_else(wrong)? {
                let i = if who == "CERO" {
                    Some(0)
                } else {
                    who.parse().ok().filter(|i| *i < 32)
                };
                let age = age.as_i64().and_then(|a| i8::try_from(a).ok());
                b[f.at + i.ok_or_else(wrong)?] = age.ok_or_else(wrong)? as u8;
            }
        }
        Size => {
            let unit = |s: &str| {
                let (n, shift) = match (s.strip_suffix("KB"), s.strip_suffix("MB")) {
                    (Some(n), _) => (n, 10),
                    (_, Some(n)) => (n, 20),
                    _ => return None,
                };
                n.trim_end().parse::<u64>().ok()?.checked_mul(1 << shift)
            };
            let n = v
                .as_str()
                .map_or(whole(8), unit)
                .ok_or_else(|| wrong("a size like \"3 MB\""))?;
            put(b, f.at, &n.to_le_bytes());
        }
        Id => put(b, f.at, &id(v)?.to_le_bytes()),
        Ids => {
            let ids = match v {
                Value::Array(list) if list.len() == 8 => list.iter().map(id).collect::<Res<_>>()?,
                Value::Array(_) => return Err(wrong("one ID or 8")),
                _ => vec![id(v)?; 8],
            };
            ids.iter()
                .enumerate()
                .for_each(|(i, id)| put(b, f.at + 8 * i, &id.to_le_bytes()));
        }
    }
    Ok(())
}

/// Replaces `// comments` with nothing. Lines stay where they are, for error messages.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut quoted, mut chars) = (false, text.chars().peekable());
    while let Some(c) = chars.next() {
        if !quoted && c == '/' && chars.peek() == Some(&'/') {
            while chars.next_if(|c| *c != '\n').is_some() {}
            continue;
        }
        out.push(c);
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => out.extend(chars.next()),
            _ => {}
        }
    }
    out
}

/// Reads a `control.nacp` into commented JSON.
///
/// Fails with [`Error::Unsupported`] if the titles are compressed, which games made for
/// system version 21 or later can have.
pub fn to_json(nacp: &[u8]) -> Res<String> {
    if nacp.len() != SIZE {
        return Err(Error::Damaged("control.nacp"));
    }
    if nacp[TITLES_FORMAT] != 0 {
        return Err(Error::Unsupported("compressed titles in control.nacp"));
    }
    let mut titles = Vec::new();
    for (l, t) in LANGUAGES.iter().zip(nacp.chunks(TITLE)) {
        if t.iter().any(|c| *c != 0) {
            let (name, publisher) = (json(text_at(&t[..NAME])?), json(text_at(&t[NAME..])?));
            titles.push(format!(
                "    \"{l}\": {{\"name\": {name}, \"publisher\": {publisher}}}"
            ));
        }
    }
    let mut out = format!(
        "{{\n  // {TITLES_HELP}\n  \"titles\": {{\n{}\n  }}",
        titles.join(",\n")
    );
    for f in &FIELDS {
        let value = readable(nacp, f)?;
        if f.at >= OPTIONAL && value == "0" {
            continue;
        }
        out.push_str(",\n");
        if let Some((_, title)) = SECTIONS.iter().find(|s| s.0 == f.name) {
            write!(out, "\n  // ===== {title} =====\n").unwrap();
        }
        writeln!(out, "  // {}", f.help).unwrap();
        if let Choice(names) = f.kind {
            writeln!(out, "  // options: {}", names.join(", ")).unwrap();
        }
        write!(out, "  \"{}\": {value}", f.name).unwrap();
    }

    // whatever the text so far would not bring back
    let known = from_json(&format!("{out}\n}}"), "{version}")?;
    let mut other = Vec::new();
    let mut at = 0;
    while at < SIZE {
        let len = (at..SIZE).take_while(|i| known[*i] != nacp[*i]).count();
        if len > 0 {
            other.push(format!("    \"{at:#x}\": \"{}\"", hex(&nacp[at..at + len])));
        }
        at += len + 1;
    }
    if !other.is_empty() {
        write!(
            out,
            ",\n  // {OTHER_HELP}\n  \"other\": {{\n{}\n  }}",
            other.join(",\n")
        )
        .unwrap();
    }
    out.push_str("\n}\n");
    Ok(out)
}

/// Makes a `control.nacp` from JSON, in which `//` starts a comment.
///
/// `{version}` in a text is replaced with `version`. Settings that are left out are 0. Fails
/// with [`Error::BadNacp`], which says what is wrong.
pub fn from_json(text: &str, version: &str) -> Res<Vec<u8>> {
    let mut all: Map<String, Value> =
        serde_json::from_str(&without_comments(text)).map_err(|e| bad(e.to_string()))?;
    let mut b = vec![0; SIZE];
    // first, so that the named settings win
    if let Some(other) = all.remove("other") {
        let wrong = || bad("other: use {\"0x3141\": \"01\"}, up to 0x3fff");
        for (at, bytes) in other.as_object().ok_or_else(wrong)? {
            let at = at
                .strip_prefix("0x")
                .and_then(|a| usize::from_str_radix(a, 16).ok())
                .ok_or_else(wrong)?;
            let bytes = bytes.as_str().and_then(unhex).ok_or_else(wrong)?;
            if at.checked_add(bytes.len()).is_none_or(|end| end > SIZE) {
                return Err(wrong());
            }
            put(&mut b, at, &bytes);
        }
    }

    let titles = all
        .remove("titles")
        .ok_or_else(|| bad("titles are missing"))?;
    let titles = titles
        .as_object()
        .ok_or_else(|| bad("titles: use {\"all\": {\"name\": …, \"publisher\": …}}"))?;
    if let Some(l) = titles
        .keys()
        .find(|l| *l != "all" && !LANGUAGES.contains(&l.as_str()))
    {
        return Err(bad(format!(
            "titles: unknown language {l}, use {}",
            LANGUAGES.join(", ")
        )));
    }
    for (i, l) in LANGUAGES.iter().enumerate() {
        if !titles.contains_key("all") && !titles.contains_key(*l) {
            continue;
        }
        for (key, at, size) in [("name", 0, NAME), ("publisher", NAME, TITLE - NAME)] {
            let value = [*l, "all"].iter().find_map(|l| titles.get(*l)?.get(key));
            let what = format!("the {key} for {l}");
            let text = value
                .and_then(Value::as_str)
                .ok_or_else(|| bad(format!("{what} is missing")))?;
            put_text(
                &mut b,
                i * TITLE + at,
                size,
                &text.replace("{version}", version),
                &what,
            )?;
        }
    }
    for (name, value) in &all {
        let f = FIELDS
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| bad(format!("unknown setting {name}")))?;
        store(&mut b, f, value, version)?;
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str =
        r#"{"titles": {"all": {"name": "A // b", "publisher": "P"}, "French": {"name": "C\"d"}}"#;

    fn pack(rest: &str) -> Res<Vec<u8>> {
        from_json(&format!("{SMALL}{rest}}}"), "1.2")
    }

    #[test]
    fn values_and_comments() {
        let b = pack(
            r#", // a comment
            "display_version": "2|{version}", "screenshot": "Deny", "hdcp": 9, "rating_age": {"CERO": 12, "3": -2},
            "supported_languages": ["Japanese", "German"], "user_save_data_size": "3 MB", "cache_storage_size": 5,
            "save_data_owner_id": "0100", "local_communication_ids": "0100000000001000", "program_index": 1"#,
        )
        .unwrap();
        assert_eq!(
            (text_at(&b).unwrap(), text_at(&b[NAME..]).unwrap()),
            ("A // b", "P")
        );
        assert_eq!(text_at(&b[3 * TITLE..]).unwrap(), "C\"d");
        assert_eq!(text_at(&b[0x3060..]).unwrap(), "2|1.2");
        assert_eq!((b[0x3034], b[0x30f7], b[0x3212]), (1, 9, 1));
        assert_eq!(b[0x3040..0x3044], [12, 0xff, 0xff, 0xfe]);
        assert_eq!(
            (u32_at(&b, 0x302c), u64_at(&b, 0x3080), u64_at(&b, 0x3170)),
            (0b10100, 3 << 20, 5)
        );
        assert_eq!(
            (u64_at(&b, 0x3078), u64_at(&b, 0x30e8)),
            (0x100, 0x0100000000001000)
        );
        let text = to_json(&b).unwrap();
        for part in [
            "\"3 MB\"",
            "[\"Japanese\", \"German\"]",
            "{\"CERO\": 12, \"3\": -2}",
            "\"program_index\": 1",
        ] {
            assert!(text.contains(part), "{part} is missing in {text}");
        }
        assert!(!text.contains("temporary_storage_size") && !text.contains("\"other\""));
        assert_eq!(from_json(&text, "").unwrap(), b);
    }

    /// Whatever is in the file, an unedited text gives the same bytes.
    #[test]
    fn nothing_gets_lost() {
        let clean = pack("").unwrap();
        for at in (0..SIZE).filter(|at| *at != TITLES_FORMAT && (*at >= 0x3000 || at % 0x51 == 0)) {
            let mut b = clean.clone();
            b[at] = 0x41;
            assert!(
                from_json(&to_json(&b).unwrap(), "").unwrap() == b,
                "{at:#x}"
            );
        }
        let mut b = clean.clone();
        // left over behind the end of a text, and next to each other in a reserved area
        put(&mut b, 0x20, b"rest");
        put(&mut b, 0x3570, &[1, 2, 0, 3]);
        let text = to_json(&b).unwrap();
        assert!(
            text.contains("\"0x3570\": \"0102\",\n    \"0x3573\": \"03\""),
            "{text}"
        );
        assert!(from_json(&text, "").unwrap() == b);
    }

    #[test]
    fn mistakes_are_named() {
        for (rest, message) in [
            (", \"nope\": 1", "unknown setting nope"),
            (
                ", \"screenshot\": \"Maybe\"",
                "screenshot: \"Maybe\" is not possible, use Allow or Deny",
            ),
            (", \"screenshot\": 256", "use Allow or Deny"),
            (
                ", \"display_version\": \"1234567890123456\"",
                "display_version is 16 bytes long, 15 are allowed",
            ),
            (", \"user_save_data_size\": \"3 GB\"", "a size like"),
            (", \"user_save_data_size\": -1", "a size like"),
            (", \"program_index\": 256", "a number up to 255"),
            (", \"save_data_owner_id\": \"+1\"", "16 hex digits"),
            (", \"local_communication_ids\": [\"01\"]", "one ID or 8"),
            (
                ", \"supported_languages\": [\"Klingon\"]",
                "AmericanEnglish",
            ),
            (", \"rating_age\": {\"32\": 1}", "CERO"),
            (", \"other\": {\"0x3fff\": \"0102\"}", "0x3fff"),
            (",\n\n x", "line 3"),
        ] {
            let e = pack(rest).unwrap_err();
            assert!(
                matches!(e, Error::BadNacp(_)) && e.to_string().contains(message),
                "{rest}: {e}"
            );
        }
        let titles = |t: &str| {
            from_json(&format!("{{\"titles\": {t}}}"), "")
                .unwrap_err()
                .to_string()
        };
        assert!(titles("{\"Elvish\": {}}").contains("unknown language Elvish"));
        assert!(
            titles("{\"Dutch\": {\"name\": \"x\"}}").contains("the publisher for Dutch is missing")
        );
        assert!(titles("[]").contains("titles: use"));
        assert!(
            from_json("{}", "")
                .unwrap_err()
                .to_string()
                .contains("titles are missing")
        );
    }

    #[test]
    fn refuses_other_files() {
        assert!(matches!(to_json(&[0; 100]), Err(Error::Damaged(_))));
        let mut b = pack("").unwrap();
        b[TITLES_FORMAT] = 1;
        assert!(matches!(to_json(&b), Err(Error::Unsupported(_))));
        b[TITLES_FORMAT] = 0;
        b[0] = 0xff;
        assert!(matches!(to_json(&b), Err(Error::Damaged(_))));
    }
}
