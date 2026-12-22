//! Page columns: each page's frame as an egui texture, and the prompt or hints its keys have open over it.

use std::collections::{HashMap, HashSet};

use egui::{Color32, Rect, TextureId, pos2, vec2};
use omotty_core::app::page_control::{Overlay, PageControl, Purpose};
use omotty_core::domain::hints::HintPicker;
use omotty_core::domain::pane_id::PaneId;
use omotty_servo::WebPage;
use winit::dpi::PhysicalSize;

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
}

/// What came of painting a page.
pub struct Painted {
    /// Where the page is, in device pixels of the window.
    pub page_px: Rect,
    /// Where the prompt over the page is, in device pixels of the window, if one is open.
    pub prompt_px: Option<Rect>,
    /// What the prompt asks for.
    pub action: Option<PromptAction>,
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

    /// Sizes `page` to `rect`, given in points, paints it there with whatever `control` has open over it, and reports where that is and what the prompt asks for.
    pub fn paint(
        &mut self,
        pane: PaneId,
        page: &mut WebPage,
        control: &mut PageControl,
        painter: &egui::Painter,
        rect: Rect,
        pixels_per_point: f32,
    ) -> Painted {
        let rect_px = device_rect(rect, pixels_per_point);
        page.resize(PhysicalSize::new(
            rect_px.width() as u32,
            rect_px.height() as u32,
        ));
        let view = self.0.entry(pane).or_default();
        let mut painted = Painted {
            page_px: rect_px,
            prompt_px: None,
            action: None,
        };
        // Pages are opaque even where they show nothing, such as before their first frame.
        painter.rect_filled(rect, 0.0, EMPTY);
        if let Some((_, id)) = view.texture {
            // OpenGL writes rows bottom first, so the top of the page is at the bottom of the texture.
            let flipped = Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 0.0));
            painter.image(id, rect, flipped, Color32::WHITE);
        }
        match control.overlay() {
            Overlay::None => view.prompt.hide(),
            Overlay::Hints { picker, targets } => {
                view.prompt.hide();
                paint_hints(painter, rect, pixels_per_point, targets, picker);
            }
            Overlay::Prompt { purpose, .. } => {
                let purpose = *purpose;
                let Some(text) = control.prompt_mut() else {
                    return painted;
                };
                let shown = view.prompt.show(
                    egui::Id::unique(("page prompt", pane)),
                    painter.ctx(),
                    prompt_rect(purpose, rect),
                    caption(purpose),
                    text,
                );
                painted.prompt_px = Some(device_rect(shown.response.rect, pixels_per_point));
                painted.action = shown.inner;
            }
        }
        painted
    }
}

impl PageView {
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
