//! Strings in legacy presets are Windows-1252 bytes.

/// Code points of bytes 0x80..=0x9F in Windows-1252 (the rest is Latin-1);
/// the five undefined bytes map to the C1 control characters as in WHATWG.
const HIGH: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

pub fn decode_win1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9f => HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

/// The inverse of [`decode_win1252`] (exact for every decoded string). A
/// character Windows-1252 can't hold becomes byte 0x81 (undefined), so EEL
/// still sees an invalid character there and drops that statement.
pub fn encode_win1252(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| match u32::from(c) {
            v @ (0..=0x7f | 0xa0..=0xff) => u8::try_from(v).unwrap_or(0x81),
            _ => HIGH
                .iter()
                .position(|&h| h == c)
                .and_then(|i| u8::try_from(0x80 + i).ok())
                .unwrap_or(0x81),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes() {
        assert_eq!(super::decode_win1252(b"a\x80\xa3\xe9"), "a€£é");
    }

    #[test]
    fn round_trips_every_byte() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(super::encode_win1252(&super::decode_win1252(&all)), all);
        assert_eq!(super::encode_win1252("a\u{4e2d}"), b"a\x81");
    }
}
