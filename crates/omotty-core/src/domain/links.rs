//! The web addresses written in the text of a terminal.

use std::ops::Range;

use url::Url;

use crate::domain::logical_line::LogicalLine;
use crate::domain::screen_text::{RowSpan, ScreenText};

/// A web address and the cells that show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where the link leads.
    pub url: Url,
    /// The cells of the link, row by row.
    pub spans: Vec<RowSpan>,
}

const SCHEMES: [&str; 2] = ["https://", "http://"];

/// The addresses written out in `rows` of `text`, from the top.
pub fn written_links(text: &ScreenText, rows: Range<usize>) -> Vec<Link> {
    LogicalLine::over(text, rows)
        .flat_map(|line| {
            addresses(line.text())
                .into_iter()
                .filter_map(|bytes| {
                    Some(Link {
                        url: Url::parse(&line.text()[bytes.clone()]).ok()?,
                        spans: line.spans(text, bytes),
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Where the addresses in `line` are, as byte ranges in order.
fn addresses(line: &str) -> Vec<Range<usize>> {
    // Lowered in ASCII alone, as other letters may take more or fewer bytes then and the addresses would be cut out of `line` in the wrong place.
    let lowered = line.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = next_scheme(&lowered, from) {
        let quoted = line[..start].ends_with('\'');
        let end = start + trimmed(unenclosed(&line[start..], quoted)).len();
        found.push(start..end);
        from = end;
    }
    found
}

/// Where the first scheme from `from` on is in `lowered`, a line in small letters.
fn next_scheme(lowered: &str, from: usize) -> Option<usize> {
    SCHEMES
        .iter()
        .filter_map(|scheme| Some(from + lowered[from..].find(scheme)?))
        .min()
}

/// Whether `c` can be a part of an address.
// Letters other than those of ASCII end it, though browsers show them in addresses, because Japanese text goes on right after an address without a space, while programs write such letters percent-encoded.
fn belongs(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^')
}

/// The address `rest` begins with, up to the bracket or the quote that closes what the address stands in.
///
/// A bracket opened within the address closes within it, and a single quote closes only an address that is `quoted`.
// The single quote is told by what stands before the address, as it is an apostrophe within one.
fn unenclosed(rest: &str, quoted: bool) -> &str {
    let mut opened = Vec::new();
    let end = rest.find(|c| {
        let goes_on = match c {
            '(' | '[' => {
                opened.push(c);
                true
            }
            ')' => opened.pop() == Some('('),
            ']' => opened.pop() == Some('['),
            '\'' => !quoted,
            c => belongs(c),
        };
        !goes_on
    });
    &rest[..end.unwrap_or(rest.len())]
}

/// `address` without the punctuation of the sentence around it.
fn trimmed(address: &str) -> &str {
    address.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::screen_text::tests::{hard, screen, soft};

    /// The addresses found in `line`.
    fn found(line: &str) -> Vec<&str> {
        addresses(line)
            .into_iter()
            .map(|bytes| &line[bytes])
            .collect()
    }

    #[test]
    fn addresses_end_where_an_address_cannot_go_on() {
        assert_eq!(
            found("see https://a.example/b?c=d#e now"),
            ["https://a.example/b?c=d#e"]
        );
        assert_eq!(found("<http://a.example/>"), ["http://a.example/"]);
        assert_eq!(found("https://a.example/を見て"), ["https://a.example/"]);
        assert_eq!(
            found("http://a.example https://b.example"),
            ["http://a.example", "https://b.example"]
        );
        assert_eq!(found("no address, not even example.com"), [""; 0]);
    }

    #[test]
    fn an_address_may_have_its_scheme_in_capitals() {
        assert_eq!(
            found("見て HTTPS://a.example/B, Http://b.example"),
            ["HTTPS://a.example/B", "Http://b.example"]
        );
    }

    #[test]
    fn punctuation_around_an_address_is_not_a_part_of_it() {
        assert_eq!(found("Go to https://a.example/b."), ["https://a.example/b"]);
        assert_eq!(found("(https://a.example/b)"), ["https://a.example/b"]);
        assert_eq!(found("[x](https://a.example/b),"), ["https://a.example/b"]);
        assert_eq!(found("**https://a.example/b**"), ["https://a.example/b"]);
        assert_eq!(
            found("https://a.example/b_(c)"),
            ["https://a.example/b_(c)"]
        );
    }

    #[test]
    fn an_address_ends_with_the_brackets_it_stands_in() {
        assert_eq!(
            found("[https://a.example/x](https://b.example/y)"),
            ["https://a.example/x", "https://b.example/y"]
        );
        assert_eq!(
            found("[![CI](https://a.example/badge.svg)](https://b.example/actions)"),
            ["https://a.example/badge.svg", "https://b.example/actions"]
        );
        assert_eq!(found("(https://a.example/x).y(z)"), ["https://a.example/x"]);
        assert_eq!(found("http://[::1]:80/x"), ["http://[::1]:80/x"]);
    }

    #[test]
    fn an_address_ends_with_the_quotes_it_stands_in() {
        assert_eq!(
            found("requests.get('https://a.example/x').json()"),
            ["https://a.example/x"]
        );
        assert_eq!(
            found("['https://a.example/x','https://b.example/y']"),
            ["https://a.example/x", "https://b.example/y"]
        );
        assert_eq!(
            found("https://a.example/it's_(b)"),
            ["https://a.example/it's_(b)"]
        );
    }

    #[test]
    fn a_link_broken_at_the_edge_is_one_link_over_two_rows() {
        let text = screen(12, &[hard("a https://b."), soft("example/ c")]);
        let links = written_links(&text, 0..2);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url.as_str(), "https://b.example/");
        let span = |row, first, last| RowSpan { row, first, last };
        assert_eq!(links[0].spans, [span(0, 2, 11), span(1, 0, 7)]);
    }

    #[test]
    fn what_only_looks_like_an_address_is_no_link() {
        let text = screen(20, &[hard("curl http:// or https://:80")]);
        assert_eq!(written_links(&text, 0..1), []);
    }
}
