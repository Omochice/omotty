//! Terminals, pages and the dashboard in columns side by side or below one another that scroll to keep the focused one in view.

use std::time::Instant;

use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, vec2};
use omotty_core::app::copying::Copying;
use omotty_core::app::pane::{Origin, Pane};
use omotty_core::app::pointer::{Area, OnPage, Outcome, Pointer, Shows};
use omotty_core::app::strip_app::StripApp;
use omotty_core::app::terminal_control::TerminalControl;
use omotty_core::domain::axis::Axis;
use omotty_core::domain::geometry::{self, Point};
use omotty_core::domain::pointer::PointerButton;
use omotty_core::domain::strip::{Placement, Strip, Viewport};
use omotty_core::domain::strip_offset::StripOffset;
use omotty_core::domain::text_search::Direction;
use omotty_core::domain::wheel::Turn;
use omotty_servo::{Browser, Button, WebPage, Wheel};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{MouseButton, MouseScrollDelta};
use winit::keyboard::ModifiersState;

use crate::input::chord::modifiers as held;
use crate::system_clipboard::SystemClipboard;
use crate::ui::dashboard;
use crate::ui::finder::FinderView;
use crate::ui::notice;
use crate::ui::page::PageViews;
use crate::ui::prompt::{self, Prompt, PromptAction};
use crate::ui::terminal::{TerminalPane, TerminalSpawner};

/// The app of one window with the adapters the binary runs it on.
pub type WindowApp = StripApp<TerminalSpawner, Browser, SystemClipboard>;

const BORDER: f32 = 2.0;
const FOCUSED_BORDER: Color32 = Color32::from_rgb(0x4c, 0x8b, 0xf5);
const BORDER_COLOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);

/// How much of the window's height the terminal over the columns takes, as the rest shows what it was brought up over.
const DROP_DOWN_SHARE: f32 = 0.5;

/// How far the strip of one window is scrolled, what the UI keeps of its page columns, and where the pointer is.
pub struct StripView {
    offset: StripOffset,
    /// How opaque the background of the dashboard is, from 0 to 1.
    opacity: f32,
    pages: PageViews,
    /// The text typed to look for in the focused terminal.
    search: Prompt,
    finder: FinderView,
    pointer: Pointer,
}

impl StripView {
    /// The view of a strip not painted yet, with the dashboard on a background as opaque as `opacity` says, from 0 to 1, and the wheel scrolling terminals by `lines_per_notch`.
    pub fn new(opacity: f32, lines_per_notch: f64) -> Self {
        Self {
            offset: StripOffset::default(),
            opacity,
            pages: PageViews::default(),
            search: Prompt::default(),
            finder: FinderView::default(),
            pointer: Pointer::new(lines_per_notch),
        }
    }

    /// Lays the columns of `app` out across `ui`'s whole area and paints every one in view, with the terminal over them on top.
    pub fn paint(&mut self, app: &mut WindowApp, ui: &egui::Ui) {
        app.list_columns_on_the_dashboard();
        let area = ui.max_rect();
        let painter = ui.painter().with_clip_rect(area);
        let pixels_per_point = ui.ctx().pixels_per_point();
        let (strip, axis) = (app.strip(), app.axis());
        let viewport = Viewport {
            width: area.width(),
            height: area.height(),
        };
        self.offset
            .follow(strip, axis, viewport, self.pointer.is_held());
        let (right, down) = self.offset.beginning();
        let beginning = area.min + vec2(right, down);
        let placements = strip.layout(axis, viewport);
        let focused = strip.focused_index();
        let covered = app.drop_down().is_some();
        let (panes, state) = app.panes_mut();
        let columns = placements.iter().zip(panes);
        let mut prompt_action = None;
        let mut prompt_px = None;
        let mut searching = false;
        let mut areas = Vec::new();
        for (index, (placement, pane)) in columns.enumerate() {
            let is_focused = index == focused && !covered;
            // Told before the visibility check, because Servo keeps a page's focus until told otherwise and a page scrolled out of view is never painted.
            if let Pane::Page { view, .. } = pane {
                view.set_focused(is_focused);
            }
            let outer = in_window(*placement, beginning);
            if !outer.intersects(area) {
                continue;
            }
            let color = if is_focused {
                FOCUSED_BORDER
            } else {
                BORDER_COLOR
            };
            painter.rect_stroke(outer, 0.0, Stroke::new(BORDER, color), StrokeKind::Inside);
            let inner = outer.shrink(BORDER);
            let shows = match pane {
                Pane::Terminal {
                    id,
                    view,
                    control,
                    origin,
                    ..
                } => {
                    let search = &mut self.search;
                    let prompt =
                        paint_terminal(view, control, origin, search, &painter, inner, is_focused);
                    if let Some(shown) = prompt {
                        searching = true;
                        prompt_action = shown.inner.or(prompt_action);
                        prompt_px = Some(shown.response.rect * pixels_per_point);
                    }
                    Shows::Terminal {
                        pane: *id,
                        grid: view.cells(inner, pixels_per_point),
                    }
                }
                Pane::Page {
                    id,
                    view,
                    control,
                    asked_by,
                    ..
                } => {
                    let painted =
                        self.pages
                            .paint(*id, view, control, &painter, inner, pixels_per_point);
                    prompt_action = painted.action.or(prompt_action);
                    prompt_px = painted.prompt_px.or(prompt_px);
                    if let Some(notice) = control.notice().as_ref().or(asked_by.as_ref()) {
                        notice::paint(notice, &painter, inner);
                    }
                    Shows::Page {
                        pane: *id,
                        page: core_rect(painted.page_px),
                    }
                }
                Pane::Dashboard => {
                    let rows = dashboard::paint(state, &painter, inner, self.opacity);
                    Shows::Dashboard {
                        rows: rows
                            .into_iter()
                            .map(|(pane, row)| (pane, core_rect(row * pixels_per_point)))
                            .collect(),
                    }
                }
            };
            areas.push(Area {
                column: core_rect(outer * pixels_per_point),
                shows,
            });
        }
        if let Some(Pane::Terminal {
            id,
            view,
            control,
            origin,
        }) = app.drop_down_mut()
        {
            let outer = drop_down_rect(area);
            // What lies behind the window may show through a terminal, but not the columns, which would run into its text.
            painter.rect_filled(outer, 0.0, view.background());
            let border = Stroke::new(BORDER, FOCUSED_BORDER);
            painter.rect_stroke(outer, 0.0, border, StrokeKind::Inside);
            let inner = outer.shrink(BORDER);
            let search = &mut self.search;
            let prompt = paint_terminal(view, control, origin, search, &painter, inner, true);
            if let Some(shown) = prompt {
                searching = true;
                prompt_action = shown.inner.or(prompt_action);
                prompt_px = Some(shown.response.rect * pixels_per_point);
            }
            let shows = Shows::Terminal {
                pane: *id,
                grid: view.cells(inner, pixels_per_point),
            };
            // Ahead of the columns it lies over, as the pointer is on the first area it is in.
            let column = core_rect(outer * pixels_per_point);
            areas.insert(0, Area { column, shows });
        }
        if !searching {
            self.search.hide();
        }
        if self.finder.paint(app, ui) {
            // All of the window rather than the finder alone, because a press beside it closes it and is not meant for what lies there.
            prompt_px = Some(area * pixels_per_point);
        }
        self.pointer.painted(areas, prompt_px.map(core_rect));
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
        self.pointer.forget_closed(|pane| app.has_pane(pane));
    }

    /// Moves the pointer over the column under it, or over the one a held button was pressed on wherever the pointer is.
    ///
    /// `position` is in device pixels of the window.
    /// Tells whether the strip is to be painted anew.
    pub fn pointer_moved(
        &mut self,
        app: &mut WindowApp,
        position: PhysicalPosition<f64>,
        modifiers: ModifiersState,
    ) -> bool {
        let at = Point {
            x: position.x,
            y: position.y,
        };
        let outcome = self.pointer.moved(app, at, held(modifiers));
        settle(app, outcome, |page, at| page.mouse_move(at))
    }

    /// A press also focuses the column it is on.
    ///
    /// A release goes to the page or the program its press went to, wherever the pointer is, and nowhere when its press reached none.
    /// Buttons other than the left, right and middle ones do nothing.
    /// The strip is to be painted anew in any case, as a press may have moved the focus.
    pub fn mouse_button(
        &mut self,
        app: &mut WindowApp,
        pressed: bool,
        button: MouseButton,
        modifiers: ModifiersState,
    ) {
        let (button, of_page) = match button {
            MouseButton::Left => (PointerButton::Left, Button::Left),
            MouseButton::Right => (PointerButton::Right, Button::Right),
            MouseButton::Middle => (PointerButton::Middle, Button::Middle),
            MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => return,
        };
        let modifiers = held(modifiers);
        let outcome = if pressed {
            self.pointer.press(app, button, modifiers, Instant::now())
        } else {
            self.pointer.release(app, button, modifiers)
        };
        settle(app, outcome, |page, at| {
            page.mouse_button(pressed, of_page, at);
        });
    }

    /// Scrolls on under a selection held beyond the edge of a terminal, telling whether the strip is to be painted anew.
    ///
    /// To be called whenever something happened and again at [`Self::until`].
    pub fn tick(&mut self, app: &mut WindowApp, now: Instant) -> bool {
        self.pointer.tick(app, now) == Outcome::Strip
    }

    /// When [`Self::tick`] has something to do again without anything else happening, if at all.
    pub fn until(&self) -> Option<Instant> {
        self.pointer.until()
    }

    /// Scrolls the column under the pointer, telling whether the strip is to be painted anew.
    pub fn wheel(
        &self,
        app: &mut WindowApp,
        delta: MouseScrollDelta,
        modifiers: ModifiersState,
    ) -> bool {
        let (turn, of_page) = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                let notches = turned(x, y, modifiers.shift_key());
                (Turn::Notches(f64::from(notches)), Wheel::Lines(x, y))
            }
            MouseScrollDelta::PixelDelta(p) => (Turn::Pixels(p.y), Wheel::Pixels(p.x, p.y)),
        };
        let outcome = self.pointer.wheel(app, turn, held(modifiers));
        settle(app, outcome, |page, at| page.wheel(of_page, at))
    }
}

/// How far a wheel with notches was turned that is reported as `x` and `y`, in lines.
// macOS reports a wheel turned while Shift is held as one that scrolls sideways, which nothing but a page does.
fn turned(x: f32, y: f32, shift: bool) -> f32 {
    if shift && y == 0.0 { x } else { y }
}

/// Has `tell` tell the page of the pointer when that is what came of it, with where on the page it is, and says whether the strip is to be painted anew.
fn settle(
    app: &WindowApp,
    outcome: Outcome,
    tell: impl FnOnce(&WebPage, PhysicalPosition<f64>),
) -> bool {
    let OnPage { pane, at } = match outcome {
        Outcome::Page(on_page) => on_page,
        Outcome::Strip => return true,
        Outcome::Nothing => return false,
    };
    let page = app.strip().items().find_map(|item| match item {
        Pane::Page { id, view, .. } if *id == pane => Some(view.as_ref()),
        Pane::Page { .. } | Pane::Terminal { .. } | Pane::Dashboard => None,
    });
    if let Some(page) = page {
        tell(page, PhysicalPosition::new(at.x, at.y));
    }
    // A page with something new to show asks for its own redraw.
    false
}

/// Where in the window the column at `placement` in a strip lies that begins at `beginning`, in points.
fn in_window(placement: Placement, beginning: Pos2) -> Rect {
    Rect::from_min_size(
        beginning + vec2(placement.left, placement.top),
        vec2(placement.width, placement.height),
    )
}

/// How large a page in a new column is shown, in a strip along `axis` in a window of the inner size `window`, both in device pixels.
// A page opened out of view is not painted, and would run its scripts and pick its layout for whatever size it started from.
pub fn new_page(window: PhysicalSize<u32>, scale_factor: f64, axis: Axis) -> PhysicalSize<u32> {
    let pixels_per_point = scale_factor as f32;
    let viewport = Viewport {
        width: window.width as f32 / pixels_per_point,
        height: window.height as f32 / pixels_per_point,
    };
    let column = Strip::new(()).layout(axis, viewport)[0];
    let page = in_window(column, Pos2::ZERO).shrink(BORDER) * pixels_per_point;
    PhysicalSize::new(page.width().round() as u32, page.height().round() as u32)
}

/// Where the terminal over the columns lies in the window's `area`, in points.
fn drop_down_rect(area: Rect) -> Rect {
    Rect::from_min_size(area.min, area.size() * vec2(1.0, DROP_DOWN_SHARE))
}

/// Paints a terminal into `rect` with all that is open over it, and returns the prompt a search is typed in as it was shown, if one is open.
fn paint_terminal(
    view: &mut TerminalPane,
    control: &mut TerminalControl,
    origin: &Origin,
    search: &mut Prompt,
    painter: &egui::Painter,
    rect: Rect,
    is_focused: bool,
) -> Option<egui::InnerResponse<Option<PromptAction>>> {
    let pixels_per_point = painter.ctx().pixels_per_point();
    // Left rather than kept over the old picture, as the programs are told the new size at once and the cells copy mode points at are no longer where it drew them.
    if view.fit(rect, pixels_per_point) {
        control.leave();
    }
    view.paint(
        painter,
        rect,
        pixels_per_point,
        is_focused,
        control.reading(),
    );
    if let Some(notice) = origin.notice(control) {
        notice::paint(&notice, painter, rect);
    }
    let (direction, text) = control.copying_mut().and_then(Copying::prompt_mut)?;
    let caption = match direction {
        Direction::Down => "/",
        Direction::Up => "?",
    };
    Some(search.show(
        egui::Id::unique("search prompt"),
        painter.ctx(),
        prompt::along_bottom(rect),
        caption,
        text,
    ))
}

/// `rect` as the core has rectangles.
fn core_rect(rect: Rect) -> geometry::Rect {
    geometry::Rect {
        left: f64::from(rect.left()),
        top: f64::from(rect.top()),
        width: f64::from(rect.width()),
        height: f64::from(rect.height()),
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
    use super::*;

    #[test]
    fn a_new_page_has_half_the_window_along_the_strip_and_all_of_it_across() {
        for (window, axis, page) in [
            ((3612, 1624), Axis::Horizontal, (1780, 1592)),
            ((1624, 3612), Axis::Vertical, (1592, 1780)),
        ] {
            let started = new_page(PhysicalSize::from(window), 2.0, axis);
            assert_eq!(started, PhysicalSize::from(page), "{axis:?}");
        }
    }

    #[test]
    fn a_wheel_that_shift_makes_scroll_sideways_is_still_turned() {
        assert_eq!(turned(-2.0, 0.0, true), -2.0);
        assert_eq!(turned(0.0, 3.0, true), 3.0);
        assert_eq!(turned(-2.0, 0.0, false), 0.0);
    }
}
