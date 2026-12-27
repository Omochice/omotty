/// `text` without the formatting characters that reorder the text drawn after them.
///
/// A program's title or message could otherwise make the rest of its dashboard row read backwards.
pub fn without_bidi_controls(text: &str) -> String {
    text.chars().filter(|&c| !is_bidi_control(c)).collect()
}

/// The most characters [`line`] keeps.
const LONGEST: usize = 200;

/// What a program said as one line of bounded length, or `None` when nothing of it can be read.
pub fn line(text: &str) -> Option<String> {
    let visible = without_bidi_controls(text).replace(char::is_control, " ");
    let mut chars = visible.trim().chars();
    let mut line: String = chars.by_ref().take(LONGEST).collect();
    if chars.next().is_some() {
        line.push('…');
    }
    (!line.is_empty()).then_some(line)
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
    fn a_line_has_no_breaks_and_no_controls() {
        assert_eq!(line("a\n\u{1b}\u{202e}b\n").as_deref(), Some("a  b"));
    }

    #[test]
    fn a_long_line_is_cut() {
        let cut = format!("{}…", "あ".repeat(LONGEST));
        assert_eq!(line(&"あ".repeat(LONGEST + 1)), Some(cut));
        let whole = "あ".repeat(LONGEST);
        assert_eq!(line(&whole), Some(whole));
    }

    #[test]
    fn text_with_nothing_to_read_is_no_line() {
        assert_eq!(line(" \n\u{200f}"), None);
    }

    #[test]
    fn other_text_is_kept() {
        assert_eq!(without_bidi_controls("ビルド 失敗 ✗"), "ビルド 失敗 ✗");
    }
}
