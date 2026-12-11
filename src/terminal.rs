use std::num::NonZeroU32;

use anyhow::Context as _;
use egui::{
    Color32, ColorImage, Mesh, Rect, Rgba, Shape, TextureHandle, TextureOptions, pos2, vec2,
};
use felis_client_core::{ImageDraw, ImageLayout};
use felis_render_core::display_list::{AtlasKind, RowPaint};
use felis_render_core::glyphs::{
    AtlasView as _, GLYPH_ATLAS_SIDE, GlyphIndex, GridWalker, ShapeFrame, color_atlas_side,
};
use felis_render_core::painter::CellPainter;
use felis_render_core::palette::ResolvedTheme;
use felis_shaping::{GlyphPixels, Shaper};
use winit::event::KeyEvent;
use winit::event_loop::EventLoopProxy;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::Wake;
use crate::image_textures::{ImageTextures, source_uv};
use crate::look::Look;
use crate::pane_id::PaneId;
use crate::session::{Session, Start};

/// One felis session drawn through felis-render-core's cell painter into egui meshes.
pub struct TerminalPane {
    session: Session,
    index: GlyphIndex,
    walker: GridWalker,
    shaper: Shaper,
    shape_frame: ShapeFrame,
    theme: ResolvedTheme,
    paint: RowPaint,
    mono: TextureHandle,
    color: TextureHandle,
    image_layout: ImageLayout,
    image_textures: ImageTextures,
    grid: Option<(u16, u16)>,
}

/// What every terminal of a window starts from.
pub struct TerminalSpawner {
    /// The egui context the glyph atlases are uploaded to.
    pub egui: egui::Context,
    /// The runtime the felis connections run on.
    pub runtime: tokio::runtime::Handle,
    /// Where session events are delivered.
    pub events: EventLoopProxy<Wake>,
    /// The window's scale factor, which the font size is multiplied by.
    pub scale_factor: f32,
    /// The largest texture side the GPU accepts, in pixels.
    pub max_texture_side: usize,
    /// The font and colors from the felis config.
    pub look: Look,
}

impl TerminalSpawner {
    /// Discovers the configured font and starts or attaches a felis session, as `start` says, whose events name `pane`.
    ///
    /// # Errors
    /// Fails when no font can be discovered.
    pub fn spawn(&self, pane: PaneId, start: Start) -> anyhow::Result<TerminalPane> {
        let stack = self.look.font_stack().context("discover the font")?;
        let side = GLYPH_ATLAS_SIDE.min(u32::try_from(self.max_texture_side).unwrap_or(u32::MAX));
        let side = NonZeroU32::new(side).context("the GPU reports no texture size")?;
        let index = GlyphIndex::new(
            stack,
            self.look.font_size_logical_px() * self.scale_factor,
            side,
        )
        .with_cell_scale(self.look.cell_scale());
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
            session: Session::spawn(&self.runtime, self.events.clone(), pane, start, 24, 80),
            index,
            walker: GridWalker::default(),
            shaper: Shaper::new(),
            shape_frame: ShapeFrame::empty(),
            theme: ResolvedTheme::new(&self.look.theme()),
            paint: RowPaint::default(),
            mono,
            color,
            image_layout: ImageLayout::new(),
            image_textures: ImageTextures::new(
                self.egui.clone(),
                u32::try_from(self.max_texture_side).unwrap_or(u32::MAX),
            ),
            grid: None,
        })
    }
}

impl TerminalPane {
    /// The daemon's id for the session shown, once the daemon has created it.
    pub fn session_id(&self) -> Option<u128> {
        self.session.id()
    }

    /// Lays the terminal out in `rect`, given in points, and paints it.
    pub fn paint(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        pixels_per_point: f32,
        focused: bool,
    ) {
        let origin_px = (rect.min.to_vec2() * pixels_per_point).round();
        let size_px = rect.size() * pixels_per_point;
        self.follow_pane_size(size_px);

        let mut shadow = self.session.shadow();
        self.walker.walk(
            &mut self.index,
            shadow.screen(),
            &mut self.shaper,
            &[],
            &mut self.shape_frame,
        );
        // As felis-render-wgpu does: a reset mid-walk drops slots handed out earlier, and the second walk re-places them.
        if self.index.atlas_was_reset() {
            self.walker.walk(
                &mut self.index,
                shadow.screen(),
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
            shadow.screen(),
            self.index.cell_metrics(),
            &self.theme,
            &self.index,
            &self.shape_frame,
        )
        .with_cursor_visible(focused)
        .with_viewport(shadow.viewport(), shadow.viewport_max())
        .with_reverse_video(shadow.reverse_video())
        .extend_screen(&mut self.paint);
        let metrics = self.index.cell_metrics();
        let images = self.session.images();
        images.layout_into(
            &mut self.image_layout,
            shadow.screen(),
            (metrics.width as f32, metrics.height as f32),
            shadow.viewport(),
        );
        self.image_textures
            .sync(&images, self.image_layout.live_images());
        drop(images);
        shadow.clear_damage();
        drop(shadow);

        let painter = painter.with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, linear(self.theme.bg));
        let origin = (origin_px / pixels_per_point).to_pos2();
        let to_points = |[x, y]: [f32; 2], [w, h]: [f32; 2]| {
            Rect::from_min_size(
                origin + vec2(x, y) / pixels_per_point,
                vec2(w, h) / pixels_per_point,
            )
        };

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

    fn follow_pane_size(&mut self, size_px: egui::Vec2) {
        let metrics = self.index.cell_metrics();
        let fit = |extent: f32, cell: u32| ((extent / cell.max(1) as f32).floor() as u16).max(1);
        let grid = (
            fit(size_px.y, metrics.height),
            fit(size_px.x, metrics.width),
        );
        if self.grid != Some(grid) {
            self.grid = Some(grid);
            self.session
                .resize(grid.0, grid.1, size_px.x as u32, size_px.y as u32);
        }
    }

    /// Writes the bytes a key press stands for into the PTY.
    pub fn key(&self, event: &KeyEvent, modifiers: ModifiersState) {
        if !event.state.is_pressed() || modifiers.super_key() {
            return;
        }
        let application_cursor = self.session.shadow().application_cursor();
        if let Some(bytes) = key_bytes(event, modifiers, application_cursor) {
            self.session.send_bytes(bytes);
        }
    }

    /// Ends the session's shell; the returned task finishes once the daemon has been told.
    pub fn destroy(&self) -> Option<tokio::task::JoinHandle<()>> {
        self.session.destroy()
    }
}

fn key_bytes(
    event: &KeyEvent,
    modifiers: ModifiersState,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let arrow = |letter: u8| {
        let lead = if application_cursor { b'O' } else { b'[' };
        vec![0x1b, lead, letter]
    };
    match &event.logical_key {
        Key::Named(NamedKey::Enter) => Some(b"\r".to_vec()),
        Key::Named(NamedKey::Backspace) => Some(vec![0x7f]),
        Key::Named(NamedKey::Tab) => Some(b"\t".to_vec()),
        Key::Named(NamedKey::Escape) => Some(vec![0x1b]),
        Key::Named(NamedKey::ArrowUp) => Some(arrow(b'A')),
        Key::Named(NamedKey::ArrowDown) => Some(arrow(b'B')),
        Key::Named(NamedKey::ArrowRight) => Some(arrow(b'C')),
        Key::Named(NamedKey::ArrowLeft) => Some(arrow(b'D')),
        Key::Named(NamedKey::Space) => Some(b" ".to_vec()),
        Key::Character(text) if modifiers.control_key() => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphabetic() => {
                    Some(vec![c.to_ascii_lowercase() as u8 - b'a' + 1])
                }
                _ => None,
            }
        }
        _ => event.text.as_ref().map(|text| text.as_bytes().to_vec()),
    }
}

/// felis-render-core works in linear RGBA, egui's vertices in gamma-encoded sRGB.
fn linear([r, g, b, a]: [f32; 4]) -> Color32 {
    Color32::from(Rgba::from_rgba_unmultiplied(r, g, b, a))
}
