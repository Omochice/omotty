//! Writing a file's path so that a shell reads it as one word.

/// `path` as a shell is to be given it, quoted only where the shell would read it otherwise.
///
/// A name with a leading dash is written as a path, so that no command takes it for an option.
// Quoted so that fish reads the same as the POSIX shells do, which rules out both a backslash within quotes and `$'…'`.
pub fn shell_word(path: &str) -> String {
    let directory = if path.starts_with('-') { "./" } else { "" };
    if !path.is_empty() && path.chars().all(is_plain) {
        return format!("{directory}{path}");
    }
    let mut word = format!("'{directory}");
    for character in path.chars() {
        match character {
            '\'' => word.push_str(r"'\''"),
            '\\' => word.push_str(r"'\\'"),
            _ => word.push(character),
        }
    }
    word.push('\'');
    word
}

/// Whether no shell makes anything of `character`, wherever in a word it is.
fn is_plain(character: char) -> bool {
    if character.is_ascii() {
        character.is_ascii_alphanumeric() || "/._-+,:@".contains(character)
    } else {
        !character.is_whitespace() && !character.is_control()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_stays_as_it_is() {
        for path in ["/tmp/a-b_c.txt", "/usr/lib/x@2,3:4+5"] {
            assert_eq!(shell_word(path), path);
        }
    }

    #[test]
    fn a_japanese_name_stays_as_it_is_even_with_its_marks_apart() {
        for path in ["/tmp/資料ー１.txt", "/tmp/か\u{3099}.txt"] {
            assert_eq!(shell_word(path), path);
        }
    }

    #[test]
    fn a_space_of_any_width_is_quoted() {
        assert_eq!(shell_word("/tmp/a b"), "'/tmp/a b'");
        assert_eq!(shell_word("/tmp/資料\u{3000}一"), "'/tmp/資料\u{3000}一'");
    }

    #[test]
    fn what_a_shell_would_expand_is_quoted() {
        for path in [
            "~", "$HOME", "a*", "a;b", "a&b", "(a)", "`a`", "a\"b", "=a", "#a", "a!",
        ] {
            assert_eq!(shell_word(path), format!("'{path}'"));
        }
    }

    #[test]
    fn a_quote_and_a_backslash_are_written_outside_the_quotes() {
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        assert_eq!(shell_word(r"a\b"), r"'a'\\'b'");
    }

    #[test]
    fn a_line_break_is_kept_within_the_quotes() {
        assert_eq!(shell_word("a\nb"), "'a\nb'");
    }

    #[test]
    fn a_leading_dash_is_not_left_to_be_an_option() {
        assert_eq!(shell_word("-rf"), "./-rf");
        assert_eq!(shell_word("-r f"), "'./-r f'");
    }

    #[test]
    fn no_name_is_an_empty_word() {
        assert_eq!(shell_word(""), "''");
    }
}
