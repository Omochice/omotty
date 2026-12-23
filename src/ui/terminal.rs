use std::num::NonZeroU32;
use std::sync::MutexGuard;

use anyhow::Context as _;
use egui::{
    Color32, ColorImage, Mesh, Rect, Rgba, Shape, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use felis_client_core::{ImageDraw, ImageLayout, ImageShadow, ShadowScreen};
use felis_grid::{Grid, ScreenBuffer};
use felis_render_core::display_list::{AtlasKind, RowPaint};
use felis_render_core::glyphs::{
    AtlasView as _, GLYPH_ATLAS_SIDE, GlyphIndex, GridWalker, ShapeFrame, color_atlas_side,
};
use felis_render_core::painter::CellPainter;
use felis_render_core::palette::ResolvedTheme;
use felis_shaping::{FontStack, GlyphPixels, Shaper};
use omotty_core::app::terminal_control::Reading;
use omotty_core::domain::cell_grid::CellGrid;
use omotty_core::domain::copy_mode::CopyMode;
use omotty_core::domain::font_size::FontSize;
use omotty_core::domain::geometry::Point;
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::links::Link;
use omotty_core::domain::mouse_report::MouseReport;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::screen_text::{RowSpan, ScreenText};
use omotty_core::domain::scroll::{PromptJump, Scroll};
use omotty_core::port::terminals::{
    History, Modes, PagerKey, PasteTooLong, Start, Terminal, Terminals,
};
use omotty_felis::daemon::Daemon;
use omotty_felis::history::History as Rows;
use omotty_felis::key_event::AltKey;
use omotty_felis::marked_links::marked_links;
use omotty_felis::screen_text::screen_text;
use omotty_felis::session::Session;

use crate::look::Look;
use crate::ui::backdrop;
use crate::ui::hint;
use crate::ui::image_textures::{ImageTextures, source_uv};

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
}

/// The history a copy mode moves over, and which part of it the picture shows.
struct Frozen {
    rows: Rows,
    /// The first of the rows in the picture, or `None` while the picture is still that of the snapshot.
    pictured: Option<usize>,
}

/// What the glyphs of a terminal are made with, whatever the font size.
struct GlyphMaker {
    scale_factor: f32,
    cell_scale: [f32; 2],
    atlas_side: NonZeroU32,
}

impl GlyphMaker {
    /// An empty index of the glyphs of `stack` in `font_size`.
    fn index(&self, stack: FontStack, font_size: FontSize) -> GlyphIndex {
        GlyphIndex::new(
            stack,
            font_size.logical_px() * self.scale_factor,
            self.atlas_side,
        )
        .with_cell_scale(self.cell_scale)
    }
}

/// What a terminal draws, built from its screen and kept until it is built again.
struct Picture {
    maker: GlyphMaker,
    index: GlyphIndex,
    walker: GridWalker,
    shaper: Shaper,
    shape_frame: ShapeFrame,
    theme: ResolvedTheme,
    /// How opaque the background is where no program colored it, from 0 to 1.
    opacity: f32,
    paint: RowPaint,
    mono: TextureHandle,
    color: TextureHandle,
    image_layout: ImageLayout,
    image_textures: ImageTextures,
}

/// What every terminal of a window starts from.
pub struct TerminalSpawner {
    /// The egui context the glyph atlases are uploaded to.
    pub egui: egui::Context,
    /// The daemon the felis sessions are created on and destroyed through.
    pub daemon: Daemon,
    /// The window's scale factor, which the font size is multiplied by.
    pub scale_factor: f32,
    /// The largest texture side the GPU accepts, in pixels.
    pub max_texture_side: usize,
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
        let stack = self.look.font_stack().context("discover the font")?;
        let max_side = u32::try_from(self.max_texture_side).unwrap_or(u32::MAX);
        let side = NonZeroU32::new(GLYPH_ATLAS_SIDE.min(max_side))
            .context("the GPU reports no texture size")?;
        let maker = GlyphMaker {
            scale_factor: self.scale_factor,
            cell_scale: self.look.cell_scale(),
            atlas_side: side,
        };
        let index = maker.index(stack, font_size);
        let color_side = color_atlas_side(side).get() as usize;
        let blank = |side: usize| ColorImage::filled([side, side], Color32::TRANSPARENT);
        let mono = self.egui.load_texture(
            "felis mono atlas",
            blank(side.get() as usize),
            TextureOptions::NEAREST,
        );
        let color = self.egui.load_texture(
            "felis color atlas",
            blank(color_side),
            TextureOptions::NEAREST,
        );
        Ok(TerminalPane {
            session: self.daemon.session(pane, start, 24, 80),
            picture: Picture {
                maker,
                index,
                walker: GridWalker::default(),
                shaper: Shaper::new(),
                shape_frame: ShapeFrame::empty(),
                theme: ResolvedTheme::new(&self.look.theme()),
                opacity: self.look.opacity(),
                paint: RowPaint::default(),
                mono,
                color,
                image_layout: ImageLayout::new(),
                image_textures: ImageTextures::new(self.egui.clone(), max_side),
            },
            grid: None,
            alt: if cfg!(target_os = "macos") && !self.look.option_as_alt() {
                AltKey::Composes
            } else {
                AltKey::Modifies
            },
            held: ScreenText::default(),
            marked: Vec::new(),
            frozen: None,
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
        let shadow = self.session.shadow();
        Modes {
            alternate_screen: shadow.alt_screen(),
            mouse: shadow.mouse_protocol_active(),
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
        let shadow = self.session.shadow();
        let fits = rows.cols() == shadow.screen().cols()
            && rows.len() >= usize::from(shadow.screen().rows());
        let below = usize::try_from(shadow.viewport()).unwrap_or(usize::MAX);
        drop(shadow);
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
        let picture = &mut self.picture;
        let stack = picture.index.stack().clone();
        picture.index = picture.maker.index(stack, font_size);
        // The rows walked so far point at glyphs of the old size until the session has sent the screen in its new size.
        picture.forget_walk();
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
                self.picture
                    .rebuild(self.session.shadow(), || self.session.images(), focused);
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
        let shadow = self.session.shadow();
        let height = shadow.screen().rows();
        let reverse_video = shadow.reverse_video();
        drop(shadow);
        let grid = frozen.rows.screen(top, height);
        let first = frozen.pictured.replace(top).is_none();
        // The picture of the snapshot is kept for as long as it shows the same rows, because the history comes without the images.
        if first && same_text(&screen_text(grid.screen()), &self.held) {
            return;
        }
        let rows = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        let below = frozen.rows.len().saturating_sub(top + usize::from(height));
        self.picture.show_cells_only(
            grid.screen(),
            View {
                below: rows(below),
                total: rows(frozen.rows.len()),
                reverse_video,
                cursor_visible: false,
            },
        );
    }

    /// Lets go of the history a copy mode moved over.
    fn thaw(&mut self) {
        if let Some(frozen) = self.frozen.take() {
            // One read for a copy mode that was left before it came.
            self.session.take_history();
            if frozen.pictured.is_some() {
                self.picture.forget_walk();
            }
        }
    }

    /// Sizes the grid to the cells that fit `rect`, given in points, and tells the session when that changes it.
    ///
    /// Returns whether the grid changed, after which a picture held for a copy mode is of a screen the pane no longer has.
    pub fn fit(&mut self, rect: Rect, pixels_per_point: f32) -> bool {
        let size_px = rect.size() * pixels_per_point;
        let metrics = self.picture.index.cell_metrics();
        let fit = |extent: f32, cell: u32| ((extent / cell.max(1) as f32).floor() as u16).max(1);
        let grid = (
            fit(size_px.y, metrics.height),
            fit(size_px.x, metrics.width),
        );
        let changed = self.grid != Some(grid);
        if changed {
            self.grid = Some(grid);
            self.session
                .resize(grid.0, grid.1, size_px.x as u32, size_px.y as u32);
        }
        changed
    }

    /// The color of the background where no program colored it, as if nothing showed through it.
    pub fn background(&self) -> Color32 {
        linear(self.picture.theme.bg)
    }

    /// Where the cells are once the terminal is painted into `rect`, given in points and already fitted with [`Self::fit`].
    pub fn cells(&self, rect: Rect, pixels_per_point: f32) -> CellGrid {
        let origin = origin_px(rect, pixels_per_point);
        let metrics = self.picture.index.cell_metrics();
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

/// The corner of `rect` in whole device pixels, where the first cell of a terminal painted there starts.
// Whole, as glyphs laid on a fraction of a pixel blur.
fn origin_px(rect: Rect, pixels_per_point: f32) -> Vec2 {
    (rect.min.to_vec2() * pixels_per_point).round()
}

/// How a screen is shown, apart from what its cells hold.
#[derive(Debug, Clone, Copy)]
struct View {
    /// How many rows lie under the screen.
    below: u32,
    /// How many rows there are, those of the screen included.
    total: u32,
    reverse_video: bool,
    cursor_visible: bool,
}

impl Picture {
    /// Builds the picture from the screen in `shadow` and the images `images` locks, uploading the glyphs it needs.
    // The images are locked only once the glyphs are done rather than handed over locked, as the session writes arriving image data under that lock and would wait out the shaping and the uploads.
    fn rebuild<'a>(
        &mut self,
        mut shadow: MutexGuard<'_, ShadowScreen>,
        images: impl FnOnce() -> MutexGuard<'a, ImageShadow>,
        cursor_visible: bool,
    ) {
        let view = View {
            below: shadow.viewport(),
            total: shadow.viewport_max(),
            reverse_video: shadow.reverse_video(),
            cursor_visible,
        };
        self.build_cells(shadow.screen(), view);
        let metrics = self.index.cell_metrics();
        let images = images();
        images.layout_into(
            &mut self.image_layout,
            shadow.screen(),
            (metrics.width as f32, metrics.height as f32),
            shadow.viewport(),
        );
        shadow.clear_damage();
        drop(shadow);
        self.image_textures
            .sync(&images, self.image_layout.live_images());
    }

    /// Builds the picture from `screen`, which is another one than the last time, and leaves the images out.
    fn show_cells_only(&mut self, screen: &ScreenBuffer, view: View) {
        self.forget_walk();
        self.build_cells(screen, view);
        self.image_layout = ImageLayout::new();
    }

    /// Has the next screen be walked in full rather than only where it says it changed, as it does not know what another screen left in the picture.
    // By walking a screen of another size, which is all felis-render-core offers to that end.
    fn forget_walk(&mut self) {
        let blank = Grid::new(1, 1);
        self.walker.walk(
            &mut self.index,
            blank.screen(),
            &mut self.shaper,
            &[],
            &mut self.shape_frame,
        );
    }

    /// Builds the cells of the picture from `screen`, uploading the glyphs it needs.
    fn build_cells(&mut self, screen: &ScreenBuffer, view: View) {
        self.walker.walk(
            &mut self.index,
            screen,
            &mut self.shaper,
            &[],
            &mut self.shape_frame,
        );
        // As felis-render-wgpu does: a reset mid-walk drops slots handed out earlier, and the second walk re-places them.
        if self.index.atlas_was_reset() {
            self.walker.walk(
                &mut self.index,
                screen,
                &mut self.shaper,
                &[],
                &mut self.shape_frame,
            );
        }
        for upload in self.index.drain_pending() {
            let alloc = upload.alloc;
            if alloc.width == 0 || alloc.height == 0 {
                continue;
            }
            let size = [alloc.width as usize, alloc.height as usize];
            let (texture, pixels): (&mut TextureHandle, Vec<Color32>) = match &upload.pixels {
                GlyphPixels::Coverage(bytes) => (
                    &mut self.mono,
                    bytes
                        .iter()
                        .map(|&c| Color32::from_rgba_premultiplied(c, c, c, c))
                        .collect(),
                ),
                GlyphPixels::Rgba(bytes) => (
                    &mut self.color,
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
                        .collect(),
                ),
            };
            if pixels.len() != size[0] * size[1] {
                continue;
            }
            texture.set_partial(
                [alloc.x as usize, alloc.y as usize],
                ColorImage::new(size, pixels),
                TextureOptions::NEAREST,
            );
        }
        self.paint.clear();
        CellPainter::new(
            screen,
            self.index.cell_metrics(),
            &self.theme,
            &self.index,
            &self.shape_frame,
        )
        .with_cursor_visible(view.cursor_visible)
        .with_viewport(view.below, view.total)
        .with_reverse_video(view.reverse_video)
        .extend_screen(&mut self.paint);
    }

    /// Paints the picture last built into `rect`, given in points.
    fn draw(&self, painter: &egui::Painter, rect: Rect, pixels_per_point: f32) {
        let painter = painter.with_clip_rect(rect);
        // The painter leaves out the cells no program colored, so this is all there is behind them.
        backdrop::paint(&painter, rect, linear(self.theme.bg), self.opacity);
        let to_points = to_points(rect, pixels_per_point);

        let mut backgrounds = Mesh::default();
        for r in &self.paint.rects {
            backgrounds.add_colored_rect(to_points(r.origin_px, r.size_px), linear(r.color));
        }
        let mut mono = Mesh::with_texture(self.mono.id());
        let mut color = Mesh::with_texture(self.color.id());
        let mono_side = self.index.sheet_side(AtlasKind::Mono) as f32;
        let color_side = self.index.sheet_side(AtlasKind::Color) as f32;
        for g in &self.paint.glyphs {
            let (mesh, side, tint) = match g.atlas {
                AtlasKind::Mono => (&mut mono, mono_side, linear(g.color)),
                AtlasKind::Color => (
                    &mut color,
                    color_side,
                    Color32::WHITE.gamma_multiply(g.color[3]),
                ),
            };
            let uv = Rect::from_min_max(
                pos2(g.src_min_px[0] / side, g.src_min_px[1] / side),
                pos2(g.src_max_px[0] / side, g.src_max_px[1] / side),
            );
            mesh.add_rect_with_uv(to_points(g.origin_px, g.size_px), uv, tint);
        }
        let mut decorations = Mesh::default();
        for d in &self.paint.decos {
            decorations.add_colored_rect(to_points(d.origin_px, d.size_px), linear(d.color));
        }
        // kitty's layers: images below the cell backgrounds, between the backgrounds and the text, and above everything.
        let layout = &self.image_layout;
        let images = |draws| self.image_meshes(draws, &to_points);
        let meshes = images(layout.under_bg())
            .chain([backgrounds])
            .chain(images(layout.under_text()))
            .chain([mono, color, decorations])
            .chain(images(layout.above_text()));
        for mesh in meshes {
            if !mesh.is_empty() {
                painter.add(Shape::mesh(mesh));
            }
        }
    }

    /// Where the picture drawn into `rect` has the cells of a span, in points.
    fn cells(&self, rect: Rect, pixels_per_point: f32) -> impl Fn(RowSpan) -> Rect + use<> {
        let metrics = self.index.cell_metrics();
        let (cell_w, cell_h) = (metrics.width as f32, metrics.height as f32);
        let to_points = to_points(rect, pixels_per_point);
        move |span| {
            let cells = (span.last + 1).saturating_sub(span.first) as f32;
            to_points(
                [span.first as f32 * cell_w, span.row as f32 * cell_h],
                [cells * cell_w, cell_h],
            )
        }
    }

    /// Shades the cells `copy_mode` selected, those that match its search and the one its cursor is on, over the picture drawn into `rect`.
    fn draw_copy_mode(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        pixels_per_point: f32,
        copy_mode: &CopyMode,
    ) {
        let to_points = self.cells(rect, pixels_per_point);
        // Translucent rather than swapping the colors of the cells, as a picture held since the snapshot can no longer be painted again with other colors.
        let [r, g, b, _] = self.theme.fg;
        let selection = linear([r, g, b, SELECTION_ALPHA]);
        let [r, g, b, _] = self.theme.cursor.unwrap_or(self.theme.fg);
        let cursor = linear([r, g, b, CURSOR_ALPHA]);
        let mut overlay = Mesh::default();
        for span in copy_mode.selection() {
            overlay.add_colored_rect(to_points(span), selection);
        }
        for span in copy_mode.matches() {
            overlay.add_colored_rect(to_points(span), MATCH);
        }
        overlay.add_colored_rect(to_points(copy_mode.cursor()), cursor);
        painter.with_clip_rect(rect).add(Shape::mesh(overlay));
    }

    fn image_meshes<'a>(
        &'a self,
        draws: &'a [ImageDraw],
        to_points: &'a impl Fn([f32; 2], [f32; 2]) -> Rect,
    ) -> impl Iterator<Item = Mesh> + 'a {
        draws.iter().filter_map(move |draw| {
            let texture = self.image_textures.texture(draw)?;
            let [x, y, w, h] = draw.dst;
            let mut mesh = Mesh::with_texture(texture);
            mesh.add_rect_with_uv(to_points([x, y], [w, h]), source_uv(draw), Color32::WHITE);
            Some(mesh)
        })
    }
}

fn same_text(a: &ScreenText, b: &ScreenText) -> bool {
    a.rows.len() == b.rows.len() && a.rows.iter().zip(&b.rows).all(|(a, b)| a.reads_as(b))
}

/// How opaque the shade over the cells selected in copy mode is.
const SELECTION_ALPHA: f32 = 0.3;

/// The shade over the cells that match a search, which leaves the characters under it readable.
const MATCH: Color32 = Color32::from_rgba_unmultiplied_const(0xf5, 0xd7, 0x6e, 0x60);

/// How opaque the copy-mode cursor is, which leaves the character under it readable.
const CURSOR_ALPHA: f32 = 0.5;

/// Turns a place and a size in pixels from the corner of `rect` into points.
fn to_points(rect: Rect, pixels_per_point: f32) -> impl Fn([f32; 2], [f32; 2]) -> Rect {
    let origin = (origin_px(rect, pixels_per_point) / pixels_per_point).to_pos2();
    move |[x, y], [w, h]| {
        Rect::from_min_size(
            origin + vec2(x, y) / pixels_per_point,
            vec2(w, h) / pixels_per_point,
        )
    }
}

/// felis-render-core works in linear RGBA, egui's vertices in gamma-encoded sRGB.
fn linear([r, g, b, a]: [f32; 4]) -> Color32 {
    Color32::from(Rgba::from_rgba_unmultiplied(r, g, b, a))
}
