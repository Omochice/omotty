//! Terminals, pages and the dashboard in columns side by side that scroll horizontally to keep the focused one in view.

use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};
use omotty_core::app::strip_app::{Pane, StripApp};
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::strip::GAP;
use omotty_servo::{Browser, Button, WebPage, Wheel};
use winit::dpi::PhysicalPosition;
use winit::event::{MouseButton, MouseScrollDelta};

use crate::ui::dashboard;
use crate::ui::page::{PageViews, PromptAction};
use crate::ui::terminal::TerminalSpawner;

const BORDER: f32 = 2.0;
const FOCUSED_BORDER: Color32 = Color32::from_rgb(0x4c, 0x8b, 0xf5);
const BORDER_COLOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);

/// How far the strip of one window is scrolled, what the UI keeps of its page columns, and where the pointer is.
#[derive(Default)]
pub struct StripView {
    offset: f32,
    pages: PageViews,
    /// The pointer, in device pixels of the window.
    cursor: PhysicalPosition<f64>,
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
            let is_focused = index == focused;
            // Told before the visibility check, because Servo keeps a page's focus until told otherwise and a page scrolled out of view is never painted.
            if let Pane::Page { view, .. } = pane {
                view.set_focused(is_focused);
            }
            let outer = Rect::from_min_size(
                pos2(area.left() + placement.x - self.offset, area.top() + GAP),
                vec2(placement.width, height),
            );
            if !outer.intersects(area) {
                if let Pane::Page { id, .. } = pane {
                    self.pages.hide(*id);
                }
                continue;
            }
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
                    let action =
                        self.pages
                            .paint(*id, view, control, &painter, inner, pixels_per_point);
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

    /// `position` is in device pixels of the window.
    pub fn pointer_moved(
        &mut self,
        app: &StripApp<TerminalSpawner, Browser>,
        position: PhysicalPosition<f64>,
    ) {
        self.cursor = position;
        if let Some((_, page, local)) = self.page_under_cursor(app) {
            page.mouse_move(local);
        }
    }

    /// A press on a page also focuses its column, as there is no other way to reach a page with the pointer.
    ///
    /// Buttons other than the left, right and middle ones reach no page.
    pub fn mouse_button(
        &self,
        app: &mut StripApp<TerminalSpawner, Browser>,
        pressed: bool,
        button: MouseButton,
    ) {
        let button = match button {
            MouseButton::Left => Button::Left,
            MouseButton::Right => Button::Right,
            MouseButton::Middle => Button::Middle,
            MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => return,
        };
        let Some((pane, page, local)) = self.page_under_cursor(app) else {
            return;
        };
        page.mouse_button(pressed, button, local);
        if pressed {
            app.focus_pane(pane);
        }
    }

    /// Scrolls the page under the pointer.
    pub fn wheel(&self, app: &StripApp<TerminalSpawner, Browser>, delta: MouseScrollDelta) {
        let delta = match delta {
            MouseScrollDelta::LineDelta(x, y) => Wheel::Lines(x, y),
            MouseScrollDelta::PixelDelta(p) => Wheel::Pixels(p.x, p.y),
        };
        if let Some((_, page, local)) = self.page_under_cursor(app) {
            page.wheel(delta, local);
        }
    }

    fn page_under_cursor<'a>(
        &self,
        app: &'a StripApp<TerminalSpawner, Browser>,
    ) -> Option<(PaneId, &'a WebPage, PhysicalPosition<f64>)> {
        app.strip().items().find_map(|pane| match pane {
            Pane::Page { id, view, .. } => {
                Some((*id, view.as_ref(), self.pages.local(*id, self.cursor)?))
            }
            Pane::Terminal { .. } | Pane::Dashboard => None,
        })
    }
}

/// Follows the window to a display with another scale factor.
pub fn set_scale_factor(app: &mut StripApp<TerminalSpawner, Browser>, scale_factor: f64) {
    for pane in app.panes_mut().0 {
        if let Pane::Page { view, .. } = pane {
            view.set_scale_factor(scale_factor);
        }
    }
}
