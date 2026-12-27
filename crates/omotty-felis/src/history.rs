//! Everything a session showed, read from the daemon at one moment and kept here from then on.

use std::fmt::Write as _;

use anyhow::Context as _;
use felis_client_core::Offer;
use felis_grid::Grid;
use felis_protocol::MessageKind;
use felis_protocol::messages::{
    ConnToClientMsg, RegionSource, RegionToClientMsg, RegionToDaemonMsg,
};
use felis_transport::{Delivery, Incoming};
use felis_vt::Parser;
use omotty_core::domain::screen_text::{Position, ScreenText, TextRow};

use crate::feed::Dial;
use crate::screen_text::screen_text;

/// The rows a session showed, from the oldest the daemon kept to the bottom of the screen, with their colors.
// Kept as the escape sequences they came in, because laying them out takes a grid of cells many times their size, and only a screenful is ever on screen.
#[derive(Debug, Default)]
pub struct History {
    cols: u16,
    rows: Vec<Row>,
}

#[derive(Debug)]
struct Row {
    /// The text with the escape sequences that color it.
    styled: String,
    /// Whether the row goes on from the one above because the text ran past the edge.
    continued: bool,
}

/// How many rows are laid out at a time when the text of all of them is read, as a grid has room for no more than 65535.
const CHUNK: usize = 1000;

impl History {
    /// Reads the history of `session`, whose screen is `cols` cells wide.
    ///
    /// # Errors
    /// Fails when no daemon is running, or the one running does not have the session.
    pub(crate) async fn read(session: u128, cols: u16) -> anyhow::Result<Self> {
        let mut conn = Dial::OnlyRunning.connect(Offer::ops()).await?;
        conn.open_session_stream(&RegionToDaemonMsg::Rows {
            source: RegionSource::Scrollback,
            ansi: true,
            max_rows: None,
            session: Some(session),
        })
        .await
        .context("ask for the history of the session")?;
        let mut rows = Vec::new();
        while let Some(frame) = conn.next_frame().await? {
            match conn.driver.classify(&frame)? {
                Incoming::Control(ConnToClientMsg::End { .. }) => return Ok(Self { cols, rows }),
                Incoming::Control(ConnToClientMsg::Error { detail, .. }) => {
                    anyhow::bail!("read the history of the session: {detail}")
                }
                Incoming::Payload(payload) if payload.kind == MessageKind::Region => {
                    let delivery = conn.driver.decode::<RegionToClientMsg>(&payload)?;
                    if let Delivery::Deliver(delivered) = delivery
                        && let RegionToClientMsg::Row {
                            text,
                            ansi,
                            soft_wrap_continued,
                            ..
                        } = delivered.msg
                    {
                        rows.push(Row {
                            styled: ansi.unwrap_or(text),
                            continued: soft_wrap_continued,
                        });
                    }
                }
                _ => {}
            }
        }
        anyhow::bail!("the daemon hung up in the middle of the history")
    }

    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// How many cells wide the rows are.
    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// The text of every row, with the cursor at its top-left cell.
    pub fn text(&self) -> ScreenText {
        let mut rows = Vec::with_capacity(self.rows.len());
        for chunk in self.rows.chunks(CHUNK) {
            let laid_out = screen_text(self.lay_out(chunk, chunk.len()).screen());
            let continued = chunk.iter().map(|row| row.continued);
            rows.extend(
                laid_out
                    .rows
                    .into_iter()
                    .zip(continued)
                    .map(|(TextRow { cells, .. }, continued)| TextRow { cells, continued }),
            );
        }
        ScreenText {
            cols: usize::from(self.cols),
            rows,
            cursor: Position::default(),
        }
    }

    /// A grid showing the `height` rows from `top` on.
    pub fn screen(&self, top: usize, height: u16) -> Grid {
        let rows = self.rows.get(top..).unwrap_or_default();
        self.lay_out(rows, usize::from(height))
    }

    fn lay_out(&self, rows: &[Row], height: usize) -> Grid {
        let mut grid = Grid::new(u16::try_from(height).unwrap_or(u16::MAX).max(1), self.cols);
        let mut written = String::new();
        for (index, row) in rows.iter().take(height).enumerate() {
            // Placed one by one rather than joined with line breaks, because a row as wide as the grid would otherwise be followed by an empty one or not, depending on how it ends.
            let _ = write!(written, "\x1b[{};1H{}", index + 1, row.styled);
        }
        Parser::new().advance(&mut grid, written.as_bytes());
        grid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omotty_core::domain::screen_text::TextCell;

    fn history(cols: u16, rows: &[(&str, bool)]) -> History {
        History {
            cols,
            rows: rows
                .iter()
                .map(|&(styled, continued)| Row {
                    styled: styled.to_owned(),
                    continued,
                })
                .collect(),
        }
    }

    fn read(text: &ScreenText) -> Vec<String> {
        text.rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|cell| match cell {
                        TextCell::Char(text) => text.as_str(),
                        TextCell::Blank => "_",
                        TextCell::Spacer => "",
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_text_is_that_of_every_row_without_its_colors() {
        let text = history(
            4,
            &[
                ("abcd", false),
                ("\x1b[31mef\x1b[0m", true),
                ("", false),
                ("字x ", false),
            ],
        )
        .text();
        assert_eq!(read(&text), ["abcd", "ef", "", "字x "]);
        let continued: Vec<bool> = text.rows.iter().map(|row| row.continued).collect();
        assert_eq!(continued, [false, true, false, false]);
        assert_eq!(text.cols, 4);
    }

    #[test]
    fn rows_past_the_first_chunk_are_read_too() {
        let numbers: Vec<String> = (0..CHUNK * 2 + 1).map(|row| row.to_string()).collect();
        let rows: Vec<(&str, bool)> = numbers.iter().map(|row| (row.as_str(), false)).collect();
        assert_eq!(read(&history(5, &rows).text()), numbers);
    }

    #[test]
    fn a_screen_shows_the_rows_from_its_top_on() {
        let history = history(
            3,
            &[("a", false), ("bcd", false), ("e", true), ("f", false)],
        );
        let shown = |top, height| read(&screen_text(history.screen(top, height).screen()));
        assert_eq!(shown(1, 2), ["bcd", "e"]);
        assert_eq!(shown(3, 2), ["f", ""]);
        assert_eq!(shown(9, 1), [""]);
    }
}
