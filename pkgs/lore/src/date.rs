// Capture lines say UTC; note names and headings use the local zone, so a note
// written late in the evening keeps the date the author saw.
use jiff::{Timestamp, Zoned};

pub(crate) fn now_rfc3339() -> String {
    // Seconds are enough for an inbox line; drop jiff's nanosecond default.
    Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub(crate) fn stamp(now: &Zoned) -> String {
    now.strftime("%Y-%m-%d-%H%M").to_string()
}

pub(crate) fn local_date(now: &Zoned) -> String {
    now.strftime("%Y-%m-%d").to_string()
}

pub(crate) fn local_minutes(now: &Zoned) -> String {
    now.strftime("%H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_helpers_have_stable_shapes() {
        let now = Zoned::now();
        let stamp = stamp(&now);
        assert_eq!(stamp.len(), 15, "{stamp}");
        assert_eq!(&stamp[4..5], "-");
        assert_eq!(&stamp[7..8], "-");
        assert_eq!(&stamp[10..11], "-");
        assert!(stamp.bytes().all(|b| b.is_ascii_digit() || b == b'-'));

        let date = local_date(&now);
        assert_eq!(date.len(), 10, "{date}");
        assert_eq!(&date[4..5], "-");
        assert_eq!(&date[7..8], "-");
        assert_eq!(&stamp[..10], date, "{stamp} {date}");

        let minutes = local_minutes(&now);
        assert_eq!(minutes.len(), 5, "{minutes}");
        assert_eq!(&minutes[2..3], ":");
        assert_eq!(
            format!("{}:{}", &stamp[11..13], &stamp[13..15]),
            minutes,
            "{stamp} {minutes}"
        );

        let now = now_rfc3339();
        assert_eq!(now.len(), 20, "{now}");
        assert_eq!(&now[4..5], "-");
        assert_eq!(&now[10..11], "T");
        assert!(now.ends_with('Z'), "{now}");
    }
}
