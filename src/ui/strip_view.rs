//! Terminals, pages and the dashboard in columns side by side that scroll horizontally to keep the focused one in view.

use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};
use omotty_core::app::copying::Copying;
use omotty_core::app::strip_app::{Pane, StripApp};
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::strip::GAP;
use omotty_core::domain::text_search::Direction;
use omotty_servo::{Browser, Button, WebPage, Wheel};
use winit::dpi::PhysicalPosition;
use winit::event::{MouseButton, MouseScrollDelta};

use crate::system_clipboard::SystemClipboard;
use crate::ui::dashboard;
use crate::ui::notice;
use crate::ui::page::PageViews;
use crate::ui::prompt::{self, Prompt, PromptAction};
use crate::ui::terminal::TerminalSpawner;

/// The app of one window with the adapters the binary runs it on.
pub type WindowApp = StripApp<TerminalSpawner, Browser, SystemClipboard>;

const BORDER: f32 = 2.0;
const FOCUSED_BORDER: Color32 = Color32::from_rgb(0x4c, 0x8b, 0xf5);
const BORDER_COLOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);

/// How far the strip of one window is scrolled, what the UI keeps of its page columns, and where the pointer is.
pub struct StripView {
    offset: f32,
    /// How opaque the background of the dashboard is, from 0 to 1.
    opacity: f32,
    pages: PageViews,
    /// The text typed to look for in the focused terminal.
    search: Prompt,
    /// The pointer, in device pixels of the window.
    cursor: PhysicalPosition<f64>,
    capture: PointerCapture,
}

impl StripView {
    /// The view of a strip not painted yet, with the dashboard on a background as opaque as `opacity` says, from 0 to 1.
    pub fn new(opacity: f32) -> Self {
        Self {
            offset: 0.0,
            opacity,
            pages: PageViews::default(),
            search: Prompt::default(),
            cursor: PhysicalPosition::default(),
            capture: PointerCapture::default(),
        }
    }

    /// Lays the columns of `app` out across `ui`'s whole area and paints every one in view.
    pub fn paint(&mut self, app: &mut WindowApp, ui: &egui::Ui) {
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
        let mut searching = false;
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
                Pane::Terminal { view, control, .. } => {
                    // Left rather than kept over the old picture, as the programs are told the new size at once and the cells copy mode points at are no longer where it drew them.
                    if view.fit(inner, pixels_per_point) {
                        control.leave();
                    }
                    view.paint(
                        &painter,
                        inner,
                        pixels_per_point,
                        is_focused,
                        control.reading(),
                    );
                    if let Some(notice) = control.notice() {
                        notice::paint(&notice, &painter, inner);
                    }
                    if let Some((direction, text)) =
                        control.copying_mut().and_then(Copying::prompt_mut)
                    {
                        searching = true;
                        let caption = match direction {
                            Direction::Down => "/",
                            Direction::Up => "?",
                        };
                        let shown = self.search.show(
                            egui::Id::unique("search prompt"),
                            painter.ctx(),
                            prompt::along_bottom(inner),
                            caption,
                            text,
                        );
                        prompt_action = shown.inner.or(prompt_action);
                    }
                }
                Pane::Page {
                    id,
                    view,
                    control,
                    asked_by,
                } => {
                    let action =
                        self.pages
                            .paint(*id, view, control, &painter, inner, pixels_per_point);
                    prompt_action = action.or(prompt_action);
                    if let Some(asked_by) = asked_by {
                        notice::paint(asked_by, &painter, inner);
                    }
                }
                Pane::Dashboard => dashboard::paint(state, &painter, inner, self.opacity),
            }
        }
        if !searching {
            self.search.hide();
        }
        // Applied once the panes are no longer borrowed, because acting on the prompt reaches into the strip.
        match prompt_action {
            Some(PromptAction::Submit) => app.submit_prompt(),
            Some(PromptAction::Dismiss) => app.dismiss_prompt(),
            None => {}
        }
    }

    /// Renders every page with a new frame and frees the textures and the held buttons of closed ones, before egui lays out the frame.
    pub fn prepare_pages(
        &mut self,
        app: &mut WindowApp,
        device: &wgpu::Device,
        renderer: &mut egui_wgpu::Renderer,
    ) {
        let pages = app.panes_mut().0.filter_map(|pane| match pane {
            Pane::Page { id, view, .. } => Some((*id, view.as_mut())),
            Pane::Terminal { .. } | Pane::Dashboard => None,
        });
        self.pages.prepare(pages, device, renderer);
        let strip = app.strip();
        self.capture.retain(|pane| {
            strip
                .items()
                .any(|item| matches!(item, Pane::Page { id, .. } if *id == pane))
        });
    }

    /// Moves the pointer over the page under it, or over the page a held button was pressed on wherever the pointer is.
    ///
    /// `position` is in device pixels of the window.
    pub fn pointer_moved(&mut self, app: &WindowApp, position: PhysicalPosition<f64>) {
        self.cursor = position;
        if let Some((_, page, local)) = self.pointer_target(app) {
            page.mouse_move(local);
        }
    }

    /// A press on a page also focuses its column, as there is no other way to reach a page with the pointer.
    ///
    /// A release goes to the page its press went to, wherever the pointer is, and to no page when its press reached none.
    /// Buttons other than the left, right and middle ones reach no page.
    pub fn mouse_button(&mut self, app: &mut WindowApp, pressed: bool, button: MouseButton) {
        let button = match button {
            MouseButton::Left => Button::Left,
            MouseButton::Right => Button::Right,
            MouseButton::Middle => Button::Middle,
            MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => return,
        };
        let target = if pressed {
            self.pointer_target(app)
        } else {
            self.capture
                .release(button)
                .and_then(|pane| self.captured_page(app, pane))
        };
        let Some((pane, page, local)) = target else {
            return;
        };
        page.mouse_button(pressed, button, local);
        if pressed {
            self.capture.press(button, pane);
            app.focus_pane(pane);
        }
    }

    /// Scrolls the page under the pointer.
    pub fn wheel(&self, app: &WindowApp, delta: MouseScrollDelta) {
        let delta = match delta {
            MouseScrollDelta::LineDelta(x, y) => Wheel::Lines(x, y),
            MouseScrollDelta::PixelDelta(p) => Wheel::Pixels(p.x, p.y),
        };
        if let Some((_, page, local)) = self.page_under_cursor(app) {
            page.wheel(delta, local);
        }
    }

    /// The page a held button was pressed on, or else the page under the pointer.
    fn pointer_target<'a>(
        &self,
        app: &'a WindowApp,
    ) -> Option<(PaneId, &'a WebPage, PhysicalPosition<f64>)> {
        match self.capture.holder() {
            Some(pane) => self.captured_page(app, pane),
            None => self.page_under_cursor(app),
        }
    }

    fn captured_page<'a>(
        &self,
        app: &'a WindowApp,
        pane: PaneId,
    ) -> Option<(PaneId, &'a WebPage, PhysicalPosition<f64>)> {
        let page = app.strip().items().find_map(|item| match item {
            Pane::Page { id, view, .. } if *id == pane => Some(view.as_ref()),
            Pane::Page { .. } | Pane::Terminal { .. } | Pane::Dashboard => None,
        })?;
        Some((pane, page, self.pages.nearest_local(pane, self.cursor)?))
    }

    fn page_under_cursor<'a>(
        &self,
        app: &'a WindowApp,
    ) -> Option<(PaneId, &'a WebPage, PhysicalPosition<f64>)> {
        app.strip().items().find_map(|pane| match pane {
            Pane::Page { id, view, .. } => {
                Some((*id, view.as_ref(), self.pages.local(*id, self.cursor)?))
            }
            Pane::Terminal { .. } | Pane::Dashboard => None,
        })
    }
}

/// Which page each held button was pressed on, so that the page keeps the pointer until the button is let go, as a browser captures it.
#[derive(Debug, Default)]
struct PointerCapture(Vec<(Button, PaneId)>);

impl PointerCapture {
    /// The page the earliest button still held was pressed on.
    fn holder(&self) -> Option<PaneId> {
        self.0.first().map(|&(_, pane)| pane)
    }

    fn press(&mut self, button: Button, pane: PaneId) {
        match self.0.iter_mut().find(|(held, _)| *held == button) {
            Some(entry) => entry.1 = pane,
            None => self.0.push((button, pane)),
        }
    }

    /// Lets go of `button` and names the page it was pressed on, if any.
    fn release(&mut self, button: Button) -> Option<PaneId> {
        let index = self.0.iter().position(|&(held, _)| held == button)?;
        Some(self.0.remove(index).1)
    }

    /// Forgets the buttons pressed on pages for which `open` says no.
    fn retain(&mut self, mut open: impl FnMut(PaneId) -> bool) {
        self.0.retain(|&(_, pane)| open(pane));
    }
}

/// Follows the window to a display with another scale factor.
pub fn set_scale_factor(app: &mut WindowApp, scale_factor: f64) {
    for pane in app.panes_mut().0 {
        if let Pane::Page { view, .. } = pane {
            view.set_scale_factor(scale_factor);
        }
    }
}

#[cfg(test)]
mod tests {
    use omotty_core::domain::pane_id::PaneIds;

    use super::*;

    fn two_panes() -> (PaneId, PaneId) {
        let mut ids = PaneIds::default();
        (ids.allocate(), ids.allocate())
    }

    #[test]
    fn nothing_holds_the_pointer_before_a_press() {
        assert_eq!(PointerCapture::default().holder(), None);
    }

    #[test]
    fn a_release_names_the_page_its_press_went_to_and_lets_go() {
        let (page, _) = two_panes();
        let mut capture = PointerCapture::default();
        capture.press(Button::Left, page);
        assert_eq!(capture.holder(), Some(page));
        assert_eq!(capture.release(Button::Left), Some(page));
        assert_eq!(capture.holder(), None);
    }

    #[test]
    fn a_release_without_a_press_names_no_page() {
        let (page, _) = two_panes();
        let mut capture = PointerCapture::default();
        capture.press(Button::Left, page);
        assert_eq!(capture.release(Button::Right), None);
        assert_eq!(capture.holder(), Some(page));
    }

    #[test]
    fn the_earliest_button_still_held_decides_the_holder() {
        let (first, second) = two_panes();
        let mut capture = PointerCapture::default();
        capture.press(Button::Left, first);
        capture.press(Button::Middle, second);
        assert_eq!(capture.holder(), Some(first));
        capture.release(Button::Left);
        assert_eq!(capture.holder(), Some(second));
    }

    #[test]
    fn pressing_a_held_button_again_moves_it_to_the_new_page() {
        let (first, second) = two_panes();
        let mut capture = PointerCapture::default();
        capture.press(Button::Left, first);
        capture.press(Button::Left, second);
        assert_eq!(capture.release(Button::Left), Some(second));
        assert_eq!(capture.holder(), None);
    }

    #[test]
    fn a_closed_page_holds_no_button() {
        let (closed, open) = two_panes();
        let mut capture = PointerCapture::default();
        capture.press(Button::Left, closed);
        capture.press(Button::Right, open);
        capture.retain(|pane| pane == open);
        assert_eq!(capture.release(Button::Left), None);
        assert_eq!(capture.holder(), Some(open));
    }
}
