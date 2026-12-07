// Optional lifecycle metadata on a note. The `lore note` writer does not emit
// these fields; they are scanned when they appear in hand-edited frontmatter.
use std::path::Path;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frontmatter::parse_frontmatter_str;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Status {
    #[default]
    Active,
    StaleSuspect,
    Superseded,
    Archived,
}

impl Status {
    pub fn is_active(self) -> bool {
        matches!(self, Status::Active)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::StaleSuspect => "stale-suspect",
            Status::Superseded => "superseded",
            Status::Archived => "archived",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub(crate) struct NoteMeta {
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub last_reviewed: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub provenance: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub wing: Option<String>,
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl NoteMeta {
    /// Frontmatter is optional: a plain Markdown note carries no lifecycle data.
    pub fn parse(text: &str, path: &Path) -> Result<Self> {
        if !text.starts_with("---\n") && !text.starts_with("---\r\n") {
            return Ok(Self::default());
        }
        let meta: Self = parse_frontmatter_str(text, path)?;
        meta.validate(path)?;
        Ok(meta)
    }

    fn validate(&self, path: &Path) -> Result<()> {
        for (name, value) in [("last_reviewed", &self.last_reviewed), ("date", &self.date)] {
            if let Some(value) = value {
                if parse_date(value).is_none() {
                    return Err(Error::msg(format!(
                        "{}: {name} must be YYYY-MM-DD, got '{value}'",
                        path.display()
                    )));
                }
            }
        }
        Ok(())
    }

    /// `last_reviewed`, else the note's `date`.
    pub fn reviewed(&self) -> Option<Date> {
        self.last_reviewed
            .as_deref()
            .and_then(parse_date)
            .or_else(|| self.date.as_deref().and_then(parse_date))
    }
}

/// Strict `YYYY-MM-DD`; jiff alone would also accept other ISO forms.
pub(crate) fn parse_date(text: &str) -> Option<Date> {
    let bytes = text.as_bytes();
    let digits = [0, 1, 2, 3, 5, 6, 8, 9];
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !digits.iter().all(|&i| bytes[i].is_ascii_digit())
    {
        return None;
    }
    let year = text[0..4].parse::<i16>().ok()?;
    let month = text[5..7].parse::<i8>().ok()?;
    let day = text[8..10].parse::<i8>().ok()?;
    Date::new(year, month, day).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<NoteMeta> {
        NoteMeta::parse(text, Path::new("note.md"))
    }

    #[test]
    fn a_note_without_frontmatter_has_defaults() {
        let meta = parse("# Plain\n").unwrap();
        assert_eq!(meta.status, Status::Active);
        assert!(meta.reviewed().is_none());
    }

    #[test]
    fn lifecycle_fields_parse_and_unknown_keys_are_ignored() {
        let meta = parse(
            "---\ntitle: T\nstatus: superseded\nlast_reviewed: 2026-01-02\n\
             provenance: imported\nsources: [a, b]\nwing: home\nroom: office\n\
             tags: [x, y]\nunknown: value\n---\nbody\n",
        )
        .unwrap();
        assert_eq!(meta.status, Status::Superseded);
        assert_eq!(meta.last_reviewed.as_deref(), Some("2026-01-02"));
        assert_eq!(meta.sources, ["a", "b"]);
        assert_eq!(meta.tags, ["x", "y"]);
        assert_eq!(meta.wing.as_deref(), Some("home"));
        assert_eq!(meta.room.as_deref(), Some("office"));
        assert_eq!(meta.provenance.as_deref(), Some("imported"));
    }

    #[test]
    fn status_must_be_a_known_value() {
        let err = parse("---\nstatus: retired\n---\n").unwrap_err();
        assert!(err.to_string().contains("unknown variant"), "{err}");
    }

    #[test]
    fn dates_must_be_civil_yyyy_mm_dd() {
        assert!(parse("---\nlast_reviewed: 2026-02-30\n---\n").is_err());
        assert!(parse("---\nlast_reviewed: 2026-2-03\n---\n").is_err());
        assert!(parse("---\nlast_reviewed: soon\n---\n").is_err());
        assert!(parse("---\ndate: 2024-02-29\n---\n").is_ok());
        assert!(parse("---\ndate: 2026-02-29\n---\n").is_err());
    }

    #[test]
    fn reviewed_prefers_last_reviewed_over_the_note_date() {
        let meta = parse("---\ndate: 2020-01-01\nlast_reviewed: 2026-03-04\n---\n").unwrap();
        assert_eq!(meta.reviewed(), parse_date("2026-03-04"));
        let meta = parse("---\ndate: 2020-01-01\n---\n").unwrap();
        assert_eq!(meta.reviewed(), parse_date("2020-01-01"));
    }
}
