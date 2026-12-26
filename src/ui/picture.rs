//! What a terminal looks like: its cells, glyphs and images as egui meshes.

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
use felis_shaping::{CellMetrics, FontStack, GlyphPixels, Shaper};
use omotty_core::domain::copy_mode::CopyMode;
use omotty_core::domain::font_size::FontSize;
use omotty_core::domain::screen_text::RowSpan;

use crate::look::Look;
use crate::ui::backdrop;
use crate::ui::cell_colors::CellColors;
use crate::ui::image_textures::{ImageTextures, source_uv};

/// What a terminal draws, built from its screen and kept until it is built again.
pub struct Picture {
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

/// What the window can show, which the glyphs are made for.
#[derive(Debug, Clone, Copy)]
pub struct Resolution {
    /// The window's scale factor, which the font size is multiplied by.
    pub scale_factor: f32,
    /// The largest texture side the GPU accepts, in pixels.
    pub max_texture_side: usize,
}

/// How a screen is shown, apart from what its cells hold.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// How many rows lie under the screen.
    pub below: u32,
    /// How many rows there are, those of the screen included.
    pub total: u32,
    /// Whether the colors of the text and of what is behind it are swapped.
    pub reverse_video: bool,
    /// Whether the cursor of the terminal is drawn.
    pub cursor_visible: bool,
}

impl Picture {
    /// An empty picture of a terminal that looks like `look` in `font_size`.
    ///
    /// # Errors
    /// Fails when no font can be discovered.
    pub fn new(
        egui: &egui::Context,
        look: &Look,
        resolution: Resolution,
        font_size: FontSize,
    ) -> anyhow::Result<Self> {
        let stack = look.font_stack().context("discover the font")?;
        let max_side = u32::try_from(resolution.max_texture_side).unwrap_or(u32::MAX);
        let side = NonZeroU32::new(GLYPH_ATLAS_SIDE.min(max_side))
            .context("the GPU reports no texture size")?;
        let maker = GlyphMaker {
            scale_factor: resolution.scale_factor,
            cell_scale: look.cell_scale(),
            atlas_side: side,
        };
        let index = maker.index(stack, font_size);
        let atlas = |name: &str, side: NonZeroU32| {
            let side = side.get() as usize;
            let blank = ColorImage::filled([side, side], Color32::TRANSPARENT);
            egui.load_texture(name, blank, TextureOptions::NEAREST)
        };
        Ok(Self {
            maker,
            index,
            walker: GridWalker::default(),
            shaper: Shaper::new(),
            shape_frame: ShapeFrame::empty(),
            theme: ResolvedTheme::new(&look.theme()),
            opacity: look.opacity(),
            paint: RowPaint::default(),
            mono: atlas("felis mono atlas", side),
            color: atlas("felis color atlas", color_atlas_side(side)),
            image_layout: ImageLayout::new(),
            image_textures: ImageTextures::new(egui.clone(), max_side),
        })
    }

    /// Has the glyphs drawn in `font_size` from the next time the picture is built.
    pub fn set_font_size(&mut self, font_size: FontSize) {
        self.index = self.maker.index(self.index.stack().clone(), font_size);
        // The rows walked so far point at glyphs of the old size until the session has sent the screen in its new size.
        self.forget_walk();
    }

    /// The size of a cell, in device pixels.
    pub fn cell_metrics(&self) -> CellMetrics {
        self.index.cell_metrics()
    }

    /// The color behind the cells no program colored, as if nothing showed through it.
    pub fn background(&self) -> Color32 {
        linear(self.theme.bg)
    }

    /// Builds the picture from the screen in `shadow` and the images `images` locks, uploading the glyphs it needs.
    // The images are locked only once the glyphs are done rather than handed over locked, as the session writes arriving image data under that lock and would wait out the shaping and the uploads.
    pub fn rebuild<'a>(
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
    pub fn show_cells_only(&mut self, screen: &ScreenBuffer, view: View) {
        self.forget_walk();
        self.build_cells(screen, view);
        self.image_layout = ImageLayout::new();
    }

    /// Has the next screen be walked in full rather than only where it says it changed, as it does not know what another screen left in the picture.
    // By walking a screen of another size, which is all felis-render-core offers to that end.
    pub fn forget_walk(&mut self) {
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
    pub fn draw(&self, painter: &egui::Painter, rect: Rect, pixels_per_point: f32) {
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
    pub fn cells(&self, rect: Rect, pixels_per_point: f32) -> impl Fn(RowSpan) -> Rect + use<> {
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
    pub fn draw_copy_mode(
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
        let metrics = self.index.cell_metrics();
        let cell = [metrics.width as f32, metrics.height as f32];
        let mut colors = CellColors::new(&self.paint.rects, cell, self.background());
        let mut overlay = Mesh::default();
        let mut shade = |span, color| {
            for (run, color) in colors.shade(span, color) {
                overlay.add_colored_rect(to_points(run), color);
            }
        };
        for span in copy_mode.selection() {
            shade(span, selection);
        }
        for span in copy_mode.matches() {
            shade(span, MATCH);
        }
        shade(copy_mode.cursor(), cursor);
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

/// The corner of `rect` in whole device pixels, where the first cell of a terminal painted there starts.
// Whole, as glyphs laid on a fraction of a pixel blur.
pub fn origin_px(rect: Rect, pixels_per_point: f32) -> Vec2 {
    (rect.min.to_vec2() * pixels_per_point).round()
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
pub fn linear([r, g, b, a]: [f32; 4]) -> Color32 {
    Color32::from(Rgba::from_rgba_unmultiplied(r, g, b, a))
}
