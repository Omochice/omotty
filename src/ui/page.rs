//! Page columns: each page's frame as an egui texture, and the prompt or hints its keys have open over it.

use std::collections::{HashMap, HashSet};

use egui::{Color32, Pos2, Rect, TextureId, Vec2, pos2, vec2};
use omotty_core::app::page_control::{Overlay, PageControl, Purpose};
use omotty_core::domain::hints::HintPicker;
use omotty_core::domain::pane_id::PaneId;
use omotty_servo::WebPage;
use winit::dpi::{PhysicalPosition, PhysicalSize};

use crate::ui::hint;
use crate::ui::prompt::{self, Prompt, PromptAction};

const EMPTY: Color32 = Color32::from_rgb(0x03, 0x03, 0x03);

/// What the UI keeps of each page column between frames.
#[derive(Default)]
pub struct PageViews(HashMap<PaneId, PageView>);

#[derive(Default)]
struct PageView {
    /// egui's texture for the page's frame, and the surface generation it was made from.
    texture: Option<(u64, TextureId)>,
    prompt: Prompt,
    /// Where the page was last painted, in device pixels of the window, or nothing while its column is out of view.
    rect_px: Option<Rect>,
    /// Where the prompt over the page was last painted, in device pixels of the window, or nothing while no prompt is painted.
    prompt_px: Option<Rect>,
}

impl PageViews {
    /// Renders every page with a new frame and makes egui's textures follow their surfaces, before egui lays out the frame.
    ///
    /// `pages` are all the pages in the strip; the textures of pages no longer among them are freed.
    pub fn prepare<'a>(
        &mut self,
        pages: impl Iterator<Item = (PaneId, &'a mut WebPage)>,
        device: &wgpu::Device,
        renderer: &mut egui_wgpu::Renderer,
    ) {
        let mut live = HashSet::new();
        for (pane, page) in pages {
            live.insert(pane);
            page.prepare();
            let view = self.0.entry(pane).or_default();
            match page.texture(device) {
                Ok(Some((generation, texture))) => {
                    view.follow(generation, texture, device, renderer);
                }
                Ok(None) => {}
                Err(err) => eprintln!("omotty: show the page to wgpu: {err:#}"),
            }
        }
        self.0.retain(|pane, view| {
            live.contains(pane) || {
                if let Some((_, id)) = view.texture {
                    renderer.free_texture(&id);
                }
                false
            }
        });
    }

    /// Sizes `page` to `rect`, given in points, paints it there with whatever `control` has open over it, and reports what the prompt asks for.
    pub fn paint(
        &mut self,
        pane: PaneId,
        page: &mut WebPage,
        control: &mut PageControl,
        painter: &egui::Painter,
        rect: Rect,
        pixels_per_point: f32,
    ) -> Option<PromptAction> {
        let rect_px = device_rect(rect, pixels_per_point);
        page.resize(PhysicalSize::new(
            rect_px.width() as u32,
            rect_px.height() as u32,
        ));
        let view = self.0.entry(pane).or_default();
        view.rect_px = Some(rect_px);
        view.prompt_px = None;
        // Pages are opaque even where they show nothing, such as before their first frame.
        painter.rect_filled(rect, 0.0, EMPTY);
        if let Some((_, id)) = view.texture {
            // OpenGL writes rows bottom first, so the top of the page is at the bottom of the texture.
            let flipped = Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 0.0));
            painter.image(id, rect, flipped, Color32::WHITE);
        }
        match control.overlay() {
            Overlay::None => {
                view.prompt.hide();
                None
            }
            Overlay::Hints { picker, targets } => {
                view.prompt.hide();
                paint_hints(painter, rect, pixels_per_point, targets, picker);
                None
            }
            Overlay::Prompt { purpose, .. } => {
                let purpose = *purpose;
                let text = control.prompt_mut()?;
                let shown = view.prompt.show(
                    egui::Id::unique(("page prompt", pane)),
                    painter.ctx(),
                    prompt_rect(purpose, rect),
                    caption(purpose),
                    text,
                );
                view.prompt_px = Some(device_rect(shown.response.rect, pixels_per_point));
                shown.inner
            }
        }
    }

    /// Forgets where the page in `pane` was painted, for a frame in which its column is out of view.
    pub fn hide(&mut self, pane: PaneId) {
        if let Some(view) = self.0.get_mut(&pane) {
            view.rect_px = None;
            view.prompt_px = None;
        }
    }

    /// The point of the page in `pane` nearest to `position`, in device pixels relative to the page's top-left corner, or nothing while the page is out of view.
    ///
    /// `position` is in device pixels of the window.
    pub fn nearest_local(
        &self,
        pane: PaneId,
        position: PhysicalPosition<f64>,
    ) -> Option<PhysicalPosition<f64>> {
        let rect_px = self.0.get(&pane)?.rect_px?;
        Some(nearest_on_page(
            rect_px.size(),
            relative_to(rect_px, position),
        ))
    }

    /// `position`, in device pixels of the window, relative to the top-left corner of the page in `pane`, when it lies on the page and off the prompt over it.
    pub fn local(
        &self,
        pane: PaneId,
        position: PhysicalPosition<f64>,
    ) -> Option<PhysicalPosition<f64>> {
        let view = self.0.get(&pane)?;
        let rect_px = view.rect_px?;
        let at = pos2(position.x as f32, position.y as f32);
        view.takes_pointer_at(at)
            .then(|| relative_to(rect_px, position))
    }
}

/// `position` relative to the top-left corner of `rect_px`, both in device pixels of the window.
fn relative_to(rect_px: Rect, position: PhysicalPosition<f64>) -> PhysicalPosition<f64> {
    PhysicalPosition::new(
        position.x - f64::from(rect_px.min.x),
        position.y - f64::from(rect_px.min.y),
    )
}

/// `local`, relative to the top-left corner of a page `size` device pixels large, moved onto the page and at least one pixel inside its far edges.
///
/// The true position is not sent instead, because Servo drops a pointer event whose point hits nothing in the page, so a release off the page would never reach it.
fn nearest_on_page(size: Vec2, local: PhysicalPosition<f64>) -> PhysicalPosition<f64> {
    let last = |side: f32| (f64::from(side) - 1.0).max(0.0);
    PhysicalPosition::new(
        local.x.clamp(0.0, last(size.x)),
        local.y.clamp(0.0, last(size.y)),
    )
}

impl PageView {
    /// Whether the pointer at `at`, in device pixels of the window, is on the page rather than off it or on the prompt that egui handles.
    fn takes_pointer_at(&self, at: Pos2) -> bool {
        self.rect_px.is_some_and(|page| page.contains(at))
            && !self.prompt_px.is_some_and(|prompt| prompt.contains(at))
    }

    fn follow(
        &mut self,
        generation: u64,
        texture: &wgpu::Texture,
        device: &wgpu::Device,
        renderer: &mut egui_wgpu::Renderer,
    ) {
        if self
            .texture
            .is_some_and(|(made_from, _)| made_from == generation)
        {
            return;
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Reusing the id keeps egui from piling up one texture per resize.
        let id = match self.texture {
            Some((_, id)) => {
                renderer.update_egui_texture_from_wgpu_texture(
                    device,
                    &view,
                    wgpu::FilterMode::Nearest,
                    id,
                );
                id
            }
            None => renderer.register_native_texture(device, &view, wgpu::FilterMode::Nearest),
        };
        self.texture = Some((generation, id));
    }
}

/// `rect`, given in points, in whole device pixels.
fn device_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    let px = |v: f32| (v * pixels_per_point).round();
    Rect::from_min_max(
        pos2(px(rect.min.x), px(rect.min.y)),
        pos2(px(rect.max.x), px(rect.max.y)),
    )
}

fn paint_hints(
    painter: &egui::Painter,
    rect: Rect,
    pixels_per_point: f32,
    targets: &[omotty_core::domain::geometry::Rect],
    picker: &HintPicker,
) {
    for (index, label) in picker.visible() {
        let target = &targets[index];
        let at = rect.min + vec2(target.left as f32, target.top as f32) / pixels_per_point;
        hint::paint(label, painter, at.max(rect.min));
    }
}

fn caption(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Address => "open",
        Purpose::Search => "/",
    }
}

/// Where the prompt for `purpose` goes: the address bar floats two fifths of the way down the page like the Surfingkeys omnibar, the search bar lies along the bottom of the page like its find bar.
fn prompt_rect(purpose: Purpose, page: Rect) -> Rect {
    match purpose {
        Purpose::Address => Rect::from_center_size(
            pos2(page.center().x, page.top() + page.height() * 0.4),
            vec2(page.width() * 0.8, prompt::HEIGHT),
        ),
        Purpose::Search => Rect::from_min_size(
            pos2(page.left(), page.bottom() - prompt::HEIGHT),
            vec2(page.width(), prompt::HEIGHT),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_with_prompt(prompt_px: Option<Rect>) -> PageView {
        PageView {
            rect_px: Some(Rect::from_min_max(pos2(100.0, 0.0), pos2(500.0, 400.0))),
            prompt_px,
            ..PageView::default()
        }
    }

    fn prompt() -> Option<Rect> {
        Some(Rect::from_min_max(pos2(140.0, 150.0), pos2(460.0, 180.0)))
    }

    #[test]
    fn the_pointer_on_a_page_without_a_prompt_reaches_it() {
        assert!(page_with_prompt(None).takes_pointer_at(pos2(300.0, 160.0)));
    }

    #[test]
    fn the_pointer_beside_the_prompt_reaches_the_page() {
        assert!(page_with_prompt(prompt()).takes_pointer_at(pos2(300.0, 300.0)));
    }

    #[test]
    fn the_pointer_on_the_prompt_stays_off_the_page() {
        assert!(!page_with_prompt(prompt()).takes_pointer_at(pos2(300.0, 160.0)));
    }

    #[test]
    fn the_pointer_off_the_page_stays_off_it() {
        assert!(!page_with_prompt(None).takes_pointer_at(pos2(50.0, 160.0)));
    }

    #[test]
    fn a_page_out_of_view_takes_no_pointer() {
        assert!(!PageView::default().takes_pointer_at(pos2(300.0, 160.0)));
    }

    #[test]
    fn a_point_on_the_page_stays_where_it_is() {
        let at = PhysicalPosition::new(120.5, 80.0);
        assert_eq!(nearest_on_page(vec2(400.0, 300.0), at), at);
    }

    #[test]
    fn a_point_left_of_or_above_the_page_moves_to_its_near_edges() {
        assert_eq!(
            nearest_on_page(vec2(400.0, 300.0), PhysicalPosition::new(-30.0, -5.0)),
            PhysicalPosition::new(0.0, 0.0),
        );
    }

    #[test]
    fn a_point_right_of_or_below_the_page_moves_a_pixel_inside_its_far_edges() {
        assert_eq!(
            nearest_on_page(vec2(400.0, 300.0), PhysicalPosition::new(400.0, 950.0)),
            PhysicalPosition::new(399.0, 299.0),
        );
    }

    #[test]
    fn a_page_without_area_keeps_the_point_at_its_corner() {
        assert_eq!(
            nearest_on_page(vec2(0.0, 0.0), PhysicalPosition::new(10.0, -10.0)),
            PhysicalPosition::new(0.0, 0.0),
        );
    }
}
