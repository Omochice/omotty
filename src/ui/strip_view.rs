//! Terminals, pages and the dashboard in columns side by side that scroll horizontally to keep the focused one in view.

use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};
use omotty_core::app::strip_app::{Pane, StripApp};
use omotty_core::domain::strip::GAP;
use omotty_servo::Browser;

use crate::ui::dashboard;
use crate::ui::page::{PageViews, PromptAction};
use crate::ui::terminal::TerminalSpawner;

const BORDER: f32 = 2.0;
const FOCUSED_BORDER: Color32 = Color32::from_rgb(0x4c, 0x8b, 0xf5);
const BORDER_COLOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);

/// How far the strip of one window is scrolled, and what the UI keeps of its page columns.
#[derive(Default)]
pub struct StripView {
    offset: f32,
    pages: PageViews,
}

impl StripView {
    /// Lays the columns of `app` out across `ui`'s whole area and paints every one in view.
    pub fn paint(&mut self, app: &mut StripApp<TerminalSpawner, Browser>, ui: &egui::Ui) {
        app.list_columns_on_the_dashboard();
        let area = ui.max_rect();
        let painter = ui.painter().with_clip_rect(area);
        let pixels_per_point = ui.ctx().pixels_per_point();
        let strip = app.strip();
        self.offset = strip.view_offset(self.offset, area.width());
        let layout = strip.layout(area.width());
        let focused = strip.focused_index();
        let height = (area.height() - 2.0 * GAP).max(0.0);
        let (panes, state) = app.panes_mut();
        let columns = layout.columns.iter().zip(panes);
        let mut prompt_action = None;
        for (index, (placement, pane)) in columns.enumerate() {
            let outer = Rect::from_min_size(
                pos2(area.left() + placement.x - self.offset, area.top() + GAP),
                vec2(placement.width, height),
            );
            if !outer.intersects(area) {
                continue;
            }
            let is_focused = index == focused;
            let color = if is_focused {
                FOCUSED_BORDER
            } else {
                BORDER_COLOR
            };
            painter.rect_stroke(outer, 0.0, Stroke::new(BORDER, color), StrokeKind::Inside);
            let inner = outer.shrink(BORDER);
            match pane {
                Pane::Terminal { view, .. } => {
                    view.paint(&painter, inner, pixels_per_point, is_focused);
                }
                Pane::Page { id, view, control } => {
                    let action = self.pages.paint(
                        *id,
                        view,
                        control,
                        &painter,
                        inner,
                        pixels_per_point,
                        is_focused,
                    );
                    prompt_action = action.or(prompt_action);
                }
                Pane::Dashboard => dashboard::paint(state, &painter, inner),
            }
        }
        // Applied once the panes are no longer borrowed, because acting on the prompt reaches into the strip.
        match prompt_action {
            Some(PromptAction::Submit) => app.submit_prompt(),
            Some(PromptAction::Dismiss) => app.dismiss_prompt(),
            None => {}
        }
    }

    /// Renders every page with a new frame and frees the textures of closed ones, before egui lays out the frame.
    pub fn prepare_pages(
        &mut self,
        app: &mut StripApp<TerminalSpawner, Browser>,
        device: &wgpu::Device,
        renderer: &mut egui_wgpu::Renderer,
    ) {
        let pages = app.panes_mut().0.filter_map(|pane| match pane {
            Pane::Page { id, view, .. } => Some((*id, view.as_mut())),
            Pane::Terminal { .. } | Pane::Dashboard => None,
        });
        self.pages.prepare(pages, device, renderer);
    }

    /// Follows the window to a display with another scale factor.
    pub fn set_scale_factor(app: &mut StripApp<TerminalSpawner, Browser>, scale_factor: f64) {
        for pane in app.panes_mut().0 {
            if let Pane::Page { view, .. } = pane {
                view.set_scale_factor(scale_factor);
            }
        }
    }
}
