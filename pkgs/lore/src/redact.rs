//! A deliberately small heuristic: enough to stop an accidental paste of a
//! credential into `inbox.md`, not a general secret scanner.

const KEYWORDS: [&str; 5] = ["token", "secret", "password", "api_key", "private_key"];
const TOKEN_PREFIXES: [&str; 8] = [
    "ghp_",
    "github_pat_",
    "sk-",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
];

fn token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

pub(crate) fn looks_secret(text: &str) -> bool {
    has_private_key(text)
        || has_akia_key(text)
        || has_prefixed_token(text)
        || has_telegram_token(text)
        || has_assigned_keyword(&text.to_ascii_lowercase())
}

fn has_private_key(text: &str) -> bool {
    text.contains("PRIVATE KEY-----")
}

fn has_akia_key(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(4).enumerate().any(|(i, w)| {
        w == b"AKIA"
            && bytes[i + 4..]
                .iter()
                .take(16)
                .filter(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                .count()
                == 16
    })
}

fn has_prefixed_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    TOKEN_PREFIXES.iter().any(|prefix| {
        let prefix = prefix.as_bytes();
        bytes.windows(prefix.len()).enumerate().any(|(i, w)| {
            w == prefix
                && bytes[i + prefix.len()..]
                    .iter()
                    .take_while(|b| token_byte(**b))
                    .count()
                    >= 20
        })
    })
}

fn has_telegram_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    (0..bytes.len()).any(|i| {
        let digits = bytes[..i]
            .iter()
            .rev()
            .take_while(|b| b.is_ascii_digit())
            .count();
        bytes[i] == b':'
            && (8..=10).contains(&digits)
            && bytes[i + 1..]
                .iter()
                .take_while(|b| token_byte(**b))
                .count()
                >= 30
    })
}

fn has_assigned_keyword(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    KEYWORDS.iter().any(|keyword| {
        let keyword = keyword.as_bytes();
        bytes
            .windows(keyword.len())
            .enumerate()
            .any(|(i, w)| w == keyword && assigned_value(&bytes[i + keyword.len()..]))
    })
}

fn assigned_value(mut rest: &[u8]) -> bool {
    while matches!(rest.first(), Some(b' ' | b'\t' | b'"' | b'\'')) {
        rest = &rest[1..];
    }
    if !matches!(rest.first(), Some(b':' | b'=')) {
        return false;
    }
    rest = &rest[1..];
    while matches!(rest.first(), Some(b' ' | b'\t' | b'"' | b'\'')) {
        rest = &rest[1..];
    }
    let value = rest
        .iter()
        .take_while(|b| !b.is_ascii_whitespace() && **b != b'"' && **b != b'\'')
        .count();
    value >= 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_credentials() {
        let cases = [
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "AKIAIOSFODNN7EXAMPLE",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "github_pat_11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyz",
            "sk-proj-abcdefghijklmnopqrstuvwxyz",
            concat!("xoxb", "-", "123456789012", "-", "abcdefghijklmnop"),
            "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw",
            "password = hunter2",
            "API_KEY: abc123",
            "private_key=deadbeefcafe",
        ];
        for case in cases {
            assert!(looks_secret(case), "missed: {case}");
        }
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        let cases = [
            "lore capture appends a line to inbox.md",
            "we reduced the token count by half",
            "the secret is safe with me",
            "password: ",
            "see https://example.com/docs",
            "D030 records the capture command",
        ];
        for case in cases {
            assert!(!looks_secret(case), "false positive: {case}");
        }
    }
}
