//! Painting of the pane listing the other columns of the strip with the status of each.

use std::sync::Arc;

use egui::text::{Galley, LayoutJob, TextWrapping};
use egui::{Color32, FontId, Painter, Rect, pos2};
use omotty_core::app::dashboard::{Dashboard, Row, terminal_headline, terminal_progress};
use omotty_core::app::workspace::RowContent;
use omotty_core::domain::display_text::without_bidi_controls;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::program_status::State;

use crate::ui::backdrop;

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
const PROGRESS_HEIGHT: f32 = 2.0;

/// Paints `dashboard` into `rect`, given in points, on a background as opaque as `opacity` says, from 0 to 1.
///
/// Returns where each row went, in points, with the column it stands for.
pub fn paint(
    dashboard: &Dashboard,
    painter: &Painter,
    rect: Rect,
    opacity: f32,
) -> Vec<(PaneId, Rect)> {
    let painter = painter.with_clip_rect(rect);
    backdrop::paint(&painter, rect, BACKGROUND, opacity);
    let content = rect.shrink(PADDING);
    let mut top = content.top();

    let header = painter.layout_no_wrap("dashboard".to_owned(), font(), HEADER);
    let header_height = header.size().y;
    painter.galley(pos2(content.left(), top), header, HEADER);
    top += header_height + ROW_GAP;

    let selected = dashboard.selected();
    let mut rows = Vec::new();
    for (index, row) in dashboard.rows().iter().enumerate() {
        let area = paint_row(&painter, row, content, top, selected == Some(index));
        top += area.height() + ROW_GAP;
        rows.push((row.key, area));
    }

    if let Some(reason) = dashboard.unavailable() {
        let text = format!("program status is unavailable: {reason}");
        let galley = painter.layout(text, font(), UNAVAILABLE, content.width());
        painter.galley(pos2(content.left(), top), galley, UNAVAILABLE);
    }
    rows
}

/// Paints `row` across `content` from `top`, returning the area it took.
fn paint_row(painter: &Painter, row: &Row, content: Rect, top: f32, selected: bool) -> Rect {
    let (dot, headline, detail) = row_text(&row.content);
    let RowContent::Terminal { status, .. } = &row.content;
    let text_left = content.left() + ROW_PADDING_X + DOT_SIZE + DOT_GAP;
    let text_width = (content.right() - ROW_PADDING_X - text_left).max(0.0);
    let headline = single_line(painter, headline, TEXT, text_width);
    let detail = detail.map(|detail| single_line(painter, detail, DETAIL, text_width));
    let headline_height = headline.size().y;
    let text_height = headline_height + detail.as_ref().map_or(0.0, |detail| detail.size().y);
    let height = text_height + 2.0 * ROW_PADDING_Y;

    let area = Rect::from_min_max(
        pos2(content.left(), top),
        pos2(content.right(), top + height),
    );
    if selected {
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
    if let Some(fraction) = terminal_progress(status.as_ref()) {
        let bar = Rect::from_min_max(
            pos2(content.left(), top + height - PROGRESS_HEIGHT),
            pos2(content.left() + content.width() * fraction, top + height),
        );
        painter.rect_filled(bar, 0.0, state_color(State::Working));
    }
    area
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

fn state_color(state: State) -> Color32 {
    match state {
        State::Idle => Color32::from_rgb(0x8a, 0x8a, 0x8a),
        State::Done => Color32::from_rgb(0x4e, 0xc9, 0x6b),
        State::Working => Color32::from_rgb(0x4c, 0x8b, 0xf5),
        State::Error => Color32::from_rgb(0xf1, 0x4c, 0x4c),
        State::Blocked => Color32::from_rgb(0xf5, 0xa6, 0x23),
    }
}
