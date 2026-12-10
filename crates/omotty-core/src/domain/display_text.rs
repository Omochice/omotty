/// `text` without the formatting characters that reorder the text drawn after them.
///
/// A program's title or message could otherwise make the rest of its dashboard row read backwards.
pub fn without_bidi_controls(text: &str) -> String {
    text.chars().filter(|&c| !is_bidi_control(c)).collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_overrides_isolates_and_marks_are_removed() {
        assert_eq!(
            without_bidi_controls("a\u{202e}b\u{2066}c\u{2069}d\u{200f}e"),
            "abcde"
        );
    }

    #[test]
    fn other_text_is_kept() {
        assert_eq!(without_bidi_controls("ビルド 失敗 ✗"), "ビルド 失敗 ✗");
    }
}
