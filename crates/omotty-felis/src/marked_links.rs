//! The links a program marked in what it wrote, with the escape sequence OSC 8.

use felis_client_core::ShadowScreen;
use felis_client_core::hyperlink::{ActivationTarget, SchemeClass};
use felis_grid::ScreenBuffer;
use omotty_core::domain::links::Link;
use omotty_core::domain::screen_text::RowSpan;
use omotty_core::port::pages::Url;

/// The links on the screen of `shadow` that lead to the web, from the top.
// Those to files and mail are left out, because they are opened as pages, and a program across an ssh connection would pick which local file that is.
pub fn marked_links(shadow: &ShadowScreen) -> Vec<Link> {
    let web_address = |id| {
        let target = ActivationTarget::parse(shadow.hyperlink(id)?.uri.as_str()).ok()?;
        matches!(target.scheme(), SchemeClass::Http | SchemeClass::Https)
            .then(|| Url::parse(target.as_str()).ok())?
    };
    runs(shadow.screen())
        .into_iter()
        .filter_map(|(id, spans)| {
            Some(Link {
                url: web_address(id)?,
                spans,
            })
        })
        .collect()
}

type LinkId = std::num::NonZeroU16;

/// The cells of `screen` marked with one link without a break, going on over the edge of a row.
fn runs(screen: &ScreenBuffer) -> Vec<(LinkId, Vec<RowSpan>)> {
    let mut runs: Vec<(LinkId, Vec<RowSpan>)> = Vec::new();
    for row in 0..screen.rows() {
        for col in 0..screen.cols() {
            let Some(id) = screen.cell(row, col).and_then(|cell| cell.link) else {
                continue;
            };
            let (row, col) = (usize::from(row), usize::from(col));
            let edge = usize::from(screen.cols()) - 1;
            if let Some((last_id, spans)) = runs.last_mut()
                && *last_id == id
                && let Some(last) = spans.last_mut()
            {
                if last.row == row && last.last + 1 == col {
                    last.last = col;
                    continue;
                }
                if col == 0 && last.row + 1 == row && last.last == edge {
                    spans.push(RowSpan {
                        row,
                        first: col,
                        last: col,
                    });
                    continue;
                }
            }
            runs.push((
                id,
                vec![RowSpan {
                    row,
                    first: col,
                    last: col,
                }],
            ));
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use felis_grid::Grid;

    use super::*;

    fn spans(rows: u16, cols: u16, bytes: &str) -> Vec<Vec<(usize, usize, usize)>> {
        let mut grid = Grid::new(rows, cols);
        felis_vt::Parser::new().advance(&mut grid, bytes.as_bytes());
        runs(grid.screen())
            .into_iter()
            .map(|(_, spans)| {
                spans
                    .iter()
                    .map(|span| (span.row, span.first, span.last))
                    .collect()
            })
            .collect()
    }

    fn link(url: &str, text: &str) -> String {
        format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
    }

    #[test]
    fn a_link_is_the_cells_marked_with_it_over_the_edge_of_a_row() {
        let written = format!("a {} b", link("https://a.example", "links"));
        assert_eq!(spans(2, 5, &written), [vec![(0, 2, 4), (1, 0, 1)]]);
    }

    #[test]
    fn links_beside_each_other_and_two_places_of_one_link_are_told_apart() {
        let (a, b) = (
            link("https://a.example", "aa"),
            link("https://b.example", "bb"),
        );
        assert_eq!(
            spans(1, 10, &format!("{a}{b} {a}")),
            [vec![(0, 0, 1)], vec![(0, 2, 3)], vec![(0, 5, 6)]]
        );
    }
}
