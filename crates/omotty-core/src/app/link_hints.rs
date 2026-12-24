//! The labels over the links of a terminal, one of which the user types to open its link.

use crate::domain::hints::{HintPicker, Pick};
use crate::domain::key_input::{Key, KeyInput};
use crate::domain::links::{Link, written_links};
use crate::domain::screen_text::{RowSpan, ScreenText};
use crate::port::pages::Url;

/// What one key typed towards a label came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkPick {
    /// Some labels still start with what was typed.
    Narrowed,
    /// The link leads here.
    Chosen(Url),
    /// No label goes on with the letter that was typed.
    Missed,
    /// The user picks none, as the key is not one that types a letter.
    Closed,
}

/// The links on a terminal's screen and what was typed towards one of them.
#[derive(Debug)]
pub struct LinkHints {
    links: Vec<Link>,
    picker: HintPicker,
}

impl LinkHints {
    /// Labels the links written out on `screen` and those the program `marked` there, or returns `None` when it has none.
    pub fn over(screen: &ScreenText, marked: Vec<Link>) -> Option<Self> {
        let mut links = marked;
        for link in written_links(screen, 0..screen.rows.len()) {
            // An address the program marked as a link is one link, which leads where the program says.
            if !links
                .iter()
                .any(|marked| overlap(&marked.spans, &link.spans))
            {
                links.push(link);
            }
        }
        links.retain(|link| !link.spans.is_empty());
        links.sort_by_key(|link| (link.spans[0].row, link.spans[0].first));
        (!links.is_empty()).then(|| Self {
            picker: HintPicker::new(links.len()),
            links,
        })
    }

    /// Takes one key press, of which only a letter pressed by itself or with Shift is typed towards a label.
    pub fn press(&mut self, input: &KeyInput) -> LinkPick {
        let typed = match &input.key {
            key if key.is_modifier() => return LinkPick::Narrowed,
            Key::Character(text) if !input.modifiers.make_command() => text.chars().next(),
            _ => None,
        };
        match typed.map(|key| self.picker.type_key(key)) {
            Some(Pick::Narrowed) => LinkPick::Narrowed,
            Some(Pick::Chosen(index)) => LinkPick::Chosen(self.links[index].url.clone()),
            Some(Pick::Missed) => LinkPick::Missed,
            None => LinkPick::Closed,
        }
    }

    /// The labels still shown, each with the cells of its link.
    pub fn labels(&self) -> impl Iterator<Item = (&str, &[RowSpan])> {
        self.picker
            .visible()
            .map(|(index, label)| (label, self.links[index].spans.as_slice()))
    }
}

fn overlap(a: &[RowSpan], b: &[RowSpan]) -> bool {
    a.iter().any(|a| {
        b.iter()
            .any(|b| a.row == b.row && a.first <= b.last && b.first <= a.last)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::screen_text::tests::{hard, screen};
    use crate::domain::strip_keys::Modifiers;

    fn span(row: usize, first: usize, last: usize) -> RowSpan {
        RowSpan { row, first, last }
    }

    fn marked(url: &str, spans: &[RowSpan]) -> Link {
        Link {
            url: Url::parse(url).unwrap(),
            spans: spans.to_vec(),
        }
    }

    fn key(key: Key) -> KeyInput {
        KeyInput {
            key,
            text: None,
            modifiers: Modifiers::default(),
        }
    }

    fn typed(text: &str) -> KeyInput {
        key(Key::Character(text.to_owned()))
    }

    fn labelled(hints: &LinkHints) -> Vec<(String, RowSpan)> {
        hints
            .labels()
            .map(|(label, spans)| (label.to_owned(), spans[0]))
            .collect()
    }

    #[test]
    fn written_and_marked_links_are_labelled_from_the_top() {
        let screen = screen(20, &[hard("docs"), hard("http://a.example/ x")]);
        let hints = LinkHints::over(
            &screen,
            vec![
                marked("https://b.example/", &[span(1, 18, 18)]),
                marked("https://c.example/", &[span(0, 0, 3)]),
            ],
        )
        .unwrap();
        assert_eq!(
            labelled(&hints),
            [
                ("a".to_owned(), span(0, 0, 3)),
                ("s".to_owned(), span(1, 0, 16)),
                ("d".to_owned(), span(1, 18, 18)),
            ]
        );
    }

    #[test]
    fn a_written_address_marked_to_lead_elsewhere_is_one_link_leading_there() {
        let screen = screen(20, &[hard("http://a.example/")]);
        let elsewhere = marked("https://b.example/", &[span(0, 0, 16)]);
        let mut hints = LinkHints::over(&screen, vec![elsewhere.clone()]).unwrap();
        assert_eq!(hints.labels().count(), 1);
        assert_eq!(hints.press(&typed("a")), LinkPick::Chosen(elsewhere.url));
    }

    #[test]
    fn a_screen_without_links_has_no_hints() {
        assert!(LinkHints::over(&screen(4, &[hard("text")]), Vec::new()).is_none());
    }

    #[test]
    fn a_key_of_no_label_closes_the_hints_and_a_modifier_alone_does_not() {
        let screen = screen(20, &[hard("http://a.example/")]);
        let mut hints = LinkHints::over(&screen, Vec::new()).unwrap();
        assert_eq!(hints.press(&key(Key::Shift)), LinkPick::Narrowed);
        assert_eq!(hints.press(&key(Key::Escape)), LinkPick::Closed);
        assert_eq!(hints.press(&typed("z")), LinkPick::Missed);
    }
}
