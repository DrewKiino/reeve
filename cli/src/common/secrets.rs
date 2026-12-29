use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use regex::bytes::{Captures, Regex};

pub const WHAT_STANDS_WHERE_A_SECRET_WAS: &str = "[secret removed by reeve]";

const SHORTEST_ENCODED_BYTES: usize = 300;

const SECRET_SHAPES: &str = concat!(
    r#"(?-u)(?P<known>sk-ant-[A-Za-z0-9_-]{20,}|sk-proj-[A-Za-z0-9_-]{20,}|[sr]k_live_[A-Za-z0-9]{16,}"#,
    r#"|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|glpat-[A-Za-z0-9_-]{20,}"#,
    r#"|xox[abeprs]-[A-Za-z0-9-]{10,}|lin_api_[A-Za-z0-9]{20,}|npm_[A-Za-z0-9]{36}"#,
    r#"|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}"#,
    r#"|-----BEGIN [A-Z ]*PRIVATE KEY-----(?:[^"\\]|\\.)*?-----END [A-Z ]*PRIVATE KEY-----)"#,
    r#"|(?P<before_a_bare_key>\\[nrt]|[^A-Za-z0-9\\])(?P<bare_key>sk-[A-Za-z0-9]{32,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35})"#,
    r#"|(?P<before_a_url_password>://[^/\s:@"\\]{1,64}:)[^/\s@"\\]{3,}(?P<after_a_url_password>@)"#,
    r#"|(?P<before_a_bearer>[Bb]earer )[A-Za-z0-9._~+/=-]{20,}"#,
    r#"|(?P<before_a_setting>[A-Z0-9_]*(?:PASSWORD|PASSWD|SECRET|TOKEN|API_KEY|ACCESS_KEY|PRIVATE_KEY)=(?:\\?["'])?)(?P<setting>[^\s"'\\$<>(){}\[\],;]{8,})"#,
);

static SECRETS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(SECRET_SHAPES).expect("the secret shapes are a valid regular expression")
});

pub fn without_secrets(line: &[u8]) -> Cow<'_, [u8]> {
    SECRETS.replace_all(line, |found: &Captures| {
        let group = |name| {
            found
                .name(name)
                .map_or(&[][..], |matched| matched.as_bytes())
        };
        if found
            .name("setting")
            .is_some_and(|setting| !mixes_letters_and_digits(setting.as_bytes()))
        {
            return found[0].to_vec();
        }
        if found
            .name("bare_key")
            .is_some_and(|bare_key| is_inside_encoded_bytes(line, bare_key.range()))
        {
            return found[0].to_vec();
        }
        [
            group("before_a_bare_key"),
            group("before_a_url_password"),
            group("before_a_bearer"),
            group("before_a_setting"),
            WHAT_STANDS_WHERE_A_SECRET_WAS.as_bytes(),
            group("after_a_url_password"),
        ]
        .concat()
    })
}

fn is_inside_encoded_bytes(line: &[u8], place: Range<usize>) -> bool {
    let is_base64 = |byte: &&u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
    let before = line[..place.start]
        .iter()
        .rev()
        .take_while(is_base64)
        .take(SHORTEST_ENCODED_BYTES)
        .count();
    let after = line[place.end..]
        .iter()
        .take_while(is_base64)
        .take(SHORTEST_ENCODED_BYTES)
        .count();
    before + place.len() + after >= SHORTEST_ENCODED_BYTES
}

fn mixes_letters_and_digits(value: &[u8]) -> bool {
    value.iter().any(u8::is_ascii_digit) && value.iter().any(u8::is_ascii_alphabetic)
}
