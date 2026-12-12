//! A pane listing the other columns of the strip with the status of each.

use std::sync::Arc;

use egui::text::{Galley, LayoutJob, TextWrapping};
use egui::{Color32, FontId, Painter, Rect, pos2};
use omotty_core::app::workspace::RowContent;
use omotty_core::domain::display_text::without_bidi_controls;
use omotty_core::domain::program_status::{State, Summary};
use omotty_core::domain::row_selection::RowSelection;
use omotty_core::domain::strip_keys::{Chord, Modifiers};

use omotty_core::domain::pane_id::PaneId;

const BACKGROUND: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
const TEXT: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd4);
const HEADER: Color32 = Color32::from_rgb(0x8a, 0x8a, 0x8a);
const DETAIL: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
const SELECTED: Color32 = Color32::from_rgb(0x37, 0x37, 0x3d);
const UNAVAILABLE: Color32 = Color32::from_rgb(0xf4, 0x87, 0x71);
const NO_STATUS: Color32 = Color32::from_rgb(0x5a, 0x5a, 0x5a);

const FONT_SIZE: f32 = 14.0;
const PADDING: f32 = 8.0;
const ROW_GAP: f32 = 4.0;
const ROW_PADDING_X: f32 = 8.0;
const ROW_PADDING_Y: f32 = 4.0;
const DOT_SIZE: f32 = 8.0;
const DOT_TOP: f32 = 5.0;
const DOT_GAP: f32 = 8.0;

/// One column of the strip as the dashboard lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Names the column the row stands for.
    pub key: PaneId,
    /// What the row shows.
    pub content: RowContent,
}

/// The rows of the dashboard, which one is selected, and why program status may be missing.
#[derive(Debug, Default)]
pub struct DashboardPane {
    rows: Vec<Row>,
    selection: RowSelection,
    unavailable: Option<String>,
}

impl DashboardPane {
    /// Replaces the rows.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
    }

    /// Notes why program status no longer arrives.
    pub fn set_unavailable(&mut self, reason: String) {
        self.unavailable = Some(reason);
    }

    /// Moves the selection on `j` and `k`, and on `enter` returns the column of the selected row.
    ///
    /// Any modifier leaves the key alone.
    pub fn key(&mut self, chord: Chord<'_>) -> Option<PaneId> {
        if chord.modifiers != Modifiers::default() {
            return None;
        }
        let len = self.rows.len();
        match chord.key {
            "j" => self.selection.down(len),
            "k" => self.selection.up(len),
            "enter" => return self.selection.index(len).map(|index| self.rows[index].key),
            _ => {}
        }
        None
    }

    /// Paints the dashboard into `rect`, given in points.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, BACKGROUND);
        let content = rect.shrink(PADDING);
        let mut top = content.top();

        let header = painter.layout_no_wrap("dashboard".to_owned(), font(), HEADER);
        let header_height = header.size().y;
        painter.galley(pos2(content.left(), top), header, HEADER);
        top += header_height + ROW_GAP;

        let selected = self.selection.index(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            let height = paint_row(&painter, row, content, top, selected == Some(index));
            top += height + ROW_GAP;
        }

        if let Some(reason) = &self.unavailable {
            let text = format!("program status is unavailable: {reason}");
            let galley = painter.layout(text, font(), UNAVAILABLE, content.width());
            painter.galley(pos2(content.left(), top), galley, UNAVAILABLE);
        }
    }
}

/// Paints `row` across `content` from `top`, returning the height it took.
fn paint_row(painter: &Painter, row: &Row, content: Rect, top: f32, selected: bool) -> f32 {
    let (dot, headline, detail) = row_text(&row.content);
    let text_left = content.left() + ROW_PADDING_X + DOT_SIZE + DOT_GAP;
    let text_width = (content.right() - ROW_PADDING_X - text_left).max(0.0);
    let headline = single_line(painter, headline, TEXT, text_width);
    let detail = detail.map(|detail| single_line(painter, detail, DETAIL, text_width));
    let headline_height = headline.size().y;
    let text_height = headline_height + detail.as_ref().map_or(0.0, |detail| detail.size().y);
    let height = text_height + 2.0 * ROW_PADDING_Y;

    if selected {
        let area = Rect::from_min_max(
            pos2(content.left(), top),
            pos2(content.right(), top + height),
        );
        painter.rect_filled(area, 2.0, SELECTED);
    }
    let radius = DOT_SIZE / 2.0;
    let dot_center = pos2(
        content.left() + ROW_PADDING_X + radius,
        top + ROW_PADDING_Y + DOT_TOP + radius,
    );
    painter.circle_filled(dot_center, radius, dot);
    let text_top = top + ROW_PADDING_Y;
    painter.galley(pos2(text_left, text_top), headline, TEXT);
    if let Some(detail) = detail {
        painter.galley(pos2(text_left, text_top + headline_height), detail, DETAIL);
    }
    height
}

/// Lays `text` out on one line, cut short with an ellipsis where it would pass `width`.
fn single_line(painter: &Painter, text: String, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text, font(), color);
    job.wrap = TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

fn font() -> FontId {
    FontId::proportional(FONT_SIZE)
}

/// The dot colour, the headline and the optional detail line `content` is shown with.
fn row_text(content: &RowContent) -> (Color32, String, Option<String>) {
    match content {
        RowContent::Terminal { status, directory } => (
            status
                .as_ref()
                .map_or(NO_STATUS, |status| state_color(status.state)),
            terminal_headline(status.as_ref(), directory.as_deref()),
            status
                .as_ref()
                .and_then(|status| status.msg.as_deref())
                .map(without_bidi_controls),
        ),
    }
}

fn terminal_headline(status: Option<&Summary>, directory: Option<&str>) -> String {
    let directory = directory.map(without_bidi_controls);
    let Some(summary) = status else {
        return directory.unwrap_or_else(|| "terminal".to_owned());
    };
    let mut parts = vec![state_name(summary.state).to_owned()];
    parts.extend(summary.app.clone());
    parts.extend(summary.title.as_deref().map(without_bidi_controls));
    parts.extend(directory);
    parts.join(" · ")
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Idle => "idle",
        State::Done => "done",
        State::Working => "working",
        State::Error => "error",
        State::Blocked => "blocked",
    }
}

fn state_color(state: State) -> Color32 {
    match state {
        State::Idle => Color32::from_rgb(0x8a, 0x8a, 0x8a),
        State::Done => Color32::from_rgb(0x4e, 0xc9, 0x6b),
        State::Working => Color32::from_rgb(0x4c, 0x8b, 0xf5),
        State::Error => Color32::from_rgb(0xf1, 0x4c, 0x4c),
        State::Blocked => Color32::from_rgb(0xf5, 0xa6, 0x23),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omotty_core::domain::pane_id::PaneIds;

    fn blocked() -> Summary {
        Summary {
            state: State::Blocked,
            app: Some("claude".to_owned()),
            title: Some("permission".to_owned()),
            msg: None,
        }
    }

    #[test]
    fn a_terminal_without_status_is_named_by_its_directory() {
        assert_eq!(terminal_headline(None, Some("~/src")), "~/src");
    }

    #[test]
    fn a_terminal_with_status_shows_its_directory_after_the_status() {
        assert_eq!(
            terminal_headline(Some(&blocked()), Some("~/src")),
            "blocked · claude · permission · ~/src"
        );
    }

    #[test]
    fn a_terminal_without_a_directory_keeps_its_headline() {
        assert_eq!(terminal_headline(None, None), "terminal");
        assert_eq!(
            terminal_headline(Some(&blocked()), None),
            "blocked · claude · permission"
        );
    }

    fn plain(key: &str) -> Chord<'_> {
        Chord {
            modifiers: Modifiers::default(),
            key,
        }
    }

    fn dashboard_of(keys: &[PaneId]) -> DashboardPane {
        let mut dashboard = DashboardPane::default();
        dashboard.set_rows(
            keys.iter()
                .map(|&key| Row {
                    key,
                    content: RowContent::Terminal {
                        status: None,
                        directory: None,
                    },
                })
                .collect(),
        );
        dashboard
    }

    #[test]
    fn enter_picks_the_column_of_the_row_j_and_k_select() {
        let mut ids = PaneIds::default();
        let keys = [ids.allocate(), ids.allocate(), ids.allocate()];
        let mut dashboard = dashboard_of(&keys);
        assert_eq!(dashboard.key(plain("j")), None);
        assert_eq!(dashboard.key(plain("j")), None);
        assert_eq!(dashboard.key(plain("k")), None);
        assert_eq!(dashboard.key(plain("enter")), Some(keys[1]));
    }

    #[test]
    fn a_modified_key_or_an_empty_list_picks_nothing() {
        let mut ids = PaneIds::default();
        let mut dashboard = dashboard_of(&[ids.allocate()]);
        let shifted = Chord {
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            key: "enter",
        };
        assert_eq!(dashboard.key(shifted), None);
        assert_eq!(DashboardPane::default().key(plain("enter")), None);
    }
}
