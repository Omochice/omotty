use std::sync::Arc;

use egui::{Color32, Rect};
use felis_grid::Grid;
use omotty_core::app::terminal_control::Reading;
use omotty_core::domain::cell_grid::CellGrid;
use omotty_core::domain::font_size::FontSize;
use omotty_core::domain::geometry::Point;
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::links::Link;
use omotty_core::domain::mouse_report::MouseReport;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::screen_text::ScreenText;
use omotty_core::domain::scroll::{PromptJump, Scroll};
use omotty_core::port::terminals::{
    History, Modes, PagerKey, PasteTooLong, Start, Terminal, Terminals,
};
use omotty_felis::daemon::Daemon;
use omotty_felis::history::History as Rows;
use omotty_felis::kept::Kept;
use omotty_felis::key_event::AltKey;
use omotty_felis::marked_links::marked_links;
use omotty_felis::screen_text::screen_text;
use omotty_felis::session::Session;

use crate::look::Look;
use crate::ui::hint;
use crate::ui::picture::{Picture, Resolution, View, origin_px};

/// One felis session drawn through felis-render-core's cell painter into egui meshes.
pub struct TerminalPane {
    session: Session,
    picture: Picture,
    grid: Option<(u16, u16)>,
    alt: AltKey,
    /// The text the snapshot was taken of, while the picture is still that of the snapshot.
    held: ScreenText,
    /// The links marked in the snapshot.
    marked: Vec<Link>,
    /// What a copy mode moves over, once it goes past the snapshot.
    frozen: Option<Frozen>,
    /// The first of the rows in the picture, while that is of what the terminal kept rather than of the shadow screen.
    pictured: Option<usize>,
}

/// The history a copy mode moves over, and which part of it the picture shows.
struct Frozen {
    rows: Arc<Rows>,
    /// The first of the rows in the picture, or `None` while the picture is still that of the snapshot.
    pictured: Option<usize>,
}

/// What every terminal of a window starts from.
pub struct TerminalSpawner {
    /// The egui context the glyph atlases are uploaded to.
    pub egui: egui::Context,
    /// The daemon the felis sessions are created on and destroyed through.
    pub daemon: Daemon,
    /// What the window can show.
    pub resolution: Resolution,
    /// What the felis config says of the terminals.
    pub look: Look,
}

impl Terminals for TerminalSpawner {
    type Terminal = TerminalPane;
    type Error = anyhow::Error;

    /// Discovers the configured font at `font_size` and starts or attaches a felis session, as `start` says, whose events name `pane`.
    ///
    /// # Errors
    /// Fails when no font can be discovered.
    fn open(
        &mut self,
        pane: PaneId,
        start: Start,
        font_size: FontSize,
    ) -> anyhow::Result<TerminalPane> {
        // Before the session is started, as one nobody holds would go on by itself when this fails.
        let picture = Picture::new(&self.egui, &self.look, self.resolution, font_size)?;
        Ok(TerminalPane {
            session: self.daemon.session(pane, start, 24, 80),
            picture,
            grid: None,
            alt: if cfg!(target_os = "macos") && !self.look.option_as_alt() {
                AltKey::Composes
            } else {
                AltKey::Modifies
            },
            held: ScreenText::default(),
            marked: Vec::new(),
            frozen: None,
            pictured: None,
        })
    }

    /// Ends `session` and its shell, which quitting waits for through [`Self::daemon`].
    fn destroy(&mut self, session: u128) {
        self.daemon.destroy(session);
    }

    fn destroy_once_known(&mut self, terminal: TerminalPane) {
        self.daemon.destroy_once_known(terminal.session);
    }
}

impl Terminal for TerminalPane {
    fn session(&self) -> Option<u128> {
        self.session.id()
    }

    fn key(&self, stroke: &KeyStroke) {
        self.session.send_key(stroke, self.alt);
    }

    fn modes(&self) -> Modes {
        // What the program made of the terminal went with it.
        if self.session.kept().is_some() {
            return Modes::default();
        }
        let shadow = self.session.shadow();
        Modes {
            alternate_screen: shadow.alt_screen(),
            mouse: shadow.mouse_protocol_active(),
        }
    }

    // Not asked of the intent to scroll, which goes on saying so after the bottom was reached line by line.
    fn scrolled_back(&self) -> bool {
        match self.session.kept() {
            Some(kept) => kept.below() != 0,
            None => self.session.shadow().viewport() != 0,
        }
    }

    fn press_pager_key(&self, key: PagerKey, times: u32) {
        self.session.press_pager_key(key, times);
    }

    fn report_mouse(&self, report: MouseReport) {
        self.session.report_mouse(report);
    }

    fn paste(&self, text: String) -> Result<(), PasteTooLong> {
        self.session.paste(text)
    }

    fn scroll(&self, scroll: Scroll) {
        self.session.scroll(scroll);
    }

    fn scroll_lines(&self, lines: i32) {
        self.session.scroll_lines(lines);
    }

    fn jump_to_prompt(&self, jump: PromptJump) {
        self.session.jump_to_prompt(jump);
    }

    // The picture is rebuilt here, from the same lock as the text, rather than kept from the last frame, so that output arriving since that frame cannot make the two differ.
    fn snapshot(&mut self) -> ScreenText {
        // Not left to the next frame that shows the terminal live, as copy mode may be left and started again before one is painted.
        self.thaw();
        // One still being read for an earlier copy mode may lack what was printed since, and copy mode would go back to what it showed.
        self.session.forget_history();
        if let Some(kept) = self.kept_apart() {
            self.held = kept.screen_text();
            self.marked = Vec::new();
            self.picture_kept();
            return self.held.clone();
        }
        self.forget_kept();
        let shadow = self.session.shadow();
        let text = screen_text(shadow.screen());
        self.marked = marked_links(&shadow);
        // Without the terminal's own cursor, as copy mode draws its own and links are picked without one.
        self.picture
            .rebuild(shadow, || self.session.images(), false);
        self.held = text.clone();
        text
    }

    fn marked_links(&self) -> Vec<Link> {
        self.marked.clone()
    }

    fn read_history(&self) {
        self.session.read_history();
    }

    fn take_history(&mut self) -> Option<History> {
        let (text, rows) = self.session.take_history()?;
        let (height, cols, below) = if let Some(kept) = self.session.kept() {
            (kept.height(), kept.rows().cols(), kept.below())
        } else {
            let shadow = self.session.shadow();
            let below = usize::try_from(shadow.viewport()).unwrap_or(usize::MAX);
            (shadow.screen().rows(), shadow.screen().cols(), below)
        };
        let fits = rows.cols() == cols && rows.len() >= usize::from(height);
        fits.then(|| {
            self.frozen = Some(Frozen {
                rows,
                pictured: None,
            });
            History { text, below }
        })
    }

    // The grid follows when the terminal is next fitted, as it does after the window was resized.
    fn set_font_size(&mut self, font_size: FontSize) {
        self.picture.set_font_size(font_size);
        self.pictured = None;
    }

    fn keep_screen(&mut self) {
        self.session.keep_screen();
    }

    fn keep_history(&mut self) {
        self.session.keep_history();
    }

    fn take_up_history(&mut self) {
        self.session.take_up_history();
        self.forget_kept();
    }
}

impl TerminalPane {
    /// Paints the terminal into `rect`, given in points and already fitted with [`Self::fit`], with what `reading` puts over it.
    ///
    /// While it is read the terminal paints the picture its snapshot was taken of, whatever its screen has become since.
    // Whether to hold the picture is read from `reading` rather than kept as a flag here, as a flag would be a second copy of what the app already knows and could fall out of step with it.
    pub fn paint(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        pixels_per_point: f32,
        focused: bool,
        reading: Option<&Reading>,
    ) {
        match reading {
            Some(Reading::CopyMode(copying)) => self.picture_rows(copying.mode().top()),
            Some(Reading::Links(_)) => {}
            None => {
                self.thaw();
                if self.kept_apart().is_some() {
                    self.picture_kept();
                } else {
                    self.forget_kept();
                    self.picture
                        .rebuild(self.session.shadow(), || self.session.images(), focused);
                }
            }
        }
        self.picture.draw(painter, rect, pixels_per_point);
        match reading {
            Some(Reading::CopyMode(copying)) => {
                self.picture
                    .draw_copy_mode(painter, rect, pixels_per_point, copying.mode());
            }
            Some(Reading::Links(links)) => {
                let cells = self.picture.cells(rect, pixels_per_point);
                for (label, spans) in links.labels() {
                    if let Some(&span) = spans.first() {
                        hint::paint(label, &painter.with_clip_rect(rect), cells(span).min);
                    }
                }
            }
            None => {}
        }
    }

    /// Has the picture show the rows of the history from `top` on, if a copy mode moves over one.
    fn picture_rows(&mut self, top: usize) {
        let Some(frozen) = &mut self.frozen else {
            return;
        };
        if frozen.pictured == Some(top) {
            return;
        }
        let height = match self.session.kept() {
            Some(kept) => kept.height(),
            None => self.session.shadow().screen().rows(),
        };
        let grid = frozen.rows.screen(top, height);
        let first = frozen.pictured.replace(top).is_none();
        // The picture of the snapshot is kept for as long as it shows the same rows, because the history comes without the images.
        if first && same_text(&screen_text(grid.screen()), &self.held) {
            return;
        }
        let total = frozen.rows.len();
        self.show_rows(&grid, top, total);
    }

    /// Shows `grid` in the picture, which has the rows from `top` on out of `total`.
    fn show_rows(&mut self, grid: &Grid, top: usize, total: usize) {
        let rows = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        let below = total.saturating_sub(top + usize::from(grid.rows()));
        let reverse_video = self.session.shadow().reverse_video();
        self.picture.show_cells_only(
            grid.screen(),
            View {
                below: rows(below),
                total: rows(total),
                reverse_video,
                cursor_visible: false,
            },
        );
    }

    /// What the terminal kept, unless what is in view of it is the last screen, which the shadow screen has with its images.
    fn kept_apart(&self) -> Option<&Kept> {
        let kept = self.session.kept()?;
        (!kept.shows_last_screen()).then_some(kept)
    }

    /// Has the picture show what is in view of what the terminal kept.
    fn picture_kept(&mut self) {
        let Some(kept) = self.session.kept() else {
            return;
        };
        let top = kept.top();
        if self.pictured == Some(top) {
            return;
        }
        let (grid, total) = (kept.screen(), kept.rows().len());
        self.show_rows(&grid, top, total);
        self.pictured = Some(top);
    }

    /// Has what the terminal kept be drawn anew, and the shadow screen in full if that comes first.
    fn forget_kept(&mut self) {
        if self.pictured.take().is_some() {
            self.picture.forget_walk();
        }
    }

    /// Lets go of the history a copy mode moved over.
    fn thaw(&mut self) {
        if let Some(frozen) = self.frozen.take()
            && frozen.pictured.is_some()
        {
            self.picture.forget_walk();
            self.pictured = None;
        }
    }

    /// Sizes the grid to the cells that fit `rect`, given in points, and tells the session when that changes it.
    ///
    /// Returns whether the grid changed, after which a picture held for a copy mode is of a screen the pane no longer has.
    pub fn fit(&mut self, rect: Rect, pixels_per_point: f32) -> bool {
        let size_px = rect.size() * pixels_per_point;
        let metrics = self.picture.cell_metrics();
        let fit = |extent: f32, cell: u32| ((extent / cell.max(1) as f32).floor() as u16).max(1);
        let grid = (
            fit(size_px.y, metrics.height),
            fit(size_px.x, metrics.width),
        );
        let changed = self.grid != Some(grid);
        if changed {
            self.grid = Some(grid);
            self.forget_kept();
            self.session
                .resize(grid.0, grid.1, size_px.x as u32, size_px.y as u32);
        }
        changed
    }

    /// The color of the background where no program colored it, as if nothing showed through it.
    pub fn background(&self) -> Color32 {
        self.picture.background()
    }

    /// Where the cells are once the terminal is painted into `rect`, given in points and already fitted with [`Self::fit`].
    pub fn cells(&self, rect: Rect, pixels_per_point: f32) -> CellGrid {
        let origin = origin_px(rect, pixels_per_point);
        let metrics = self.picture.cell_metrics();
        let (rows, cols) = self.grid.unwrap_or_default();
        CellGrid {
            origin: Point {
                x: f64::from(origin.x),
                y: f64::from(origin.y),
            },
            cell_width: f64::from(metrics.width),
            cell_height: f64::from(metrics.height),
            rows: usize::from(rows),
            cols: usize::from(cols),
        }
    }
}

fn same_text(a: &ScreenText, b: &ScreenText) -> bool {
    a.rows.len() == b.rows.len() && a.rows.iter().zip(&b.rows).all(|(a, b)| a.reads_as(b))
}
