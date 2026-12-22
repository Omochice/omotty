//! What the pointer is on in the strip as it was painted last, and where a press, a release or a move of it goes.

use crate::app::strip_app::StripApp;
use crate::domain::geometry::{Point, Rect};
use crate::domain::pane_id::PaneId;
use crate::domain::pointer::{HeldButtons, PointerButton};
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

/// Where the last paint put what one column shows, in device pixels of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Area {
    /// A page.
    Page {
        /// Names the column.
        pane: PaneId,
        /// The page itself.
        page: Rect,
        /// The prompt over the page, which has the pointer to itself.
        prompt: Option<Rect>,
    },
}

/// A place on a page that is to hear of the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnPage {
    /// Names the column of the page.
    pub pane: PaneId,
    /// Where the pointer is, from the top-left corner of the page.
    pub at: Point,
}

/// The pointer over the strip of one window.
#[derive(Debug)]
pub struct Pointer {
    /// Where it is in the window.
    at: Point,
    /// The columns in view.
    areas: Vec<Area>,
    held: HeldButtons<PaneId>,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            at: Point { x: 0.0, y: 0.0 },
            areas: Vec::new(),
            held: HeldButtons::default(),
        }
    }
}

impl Pointer {
    /// Notes what the strip was painted as, with an area for every column in view.
    pub fn painted(&mut self, areas: Vec<Area>) {
        self.areas = areas;
    }

    /// Forgets the buttons pressed on the columns for which `open` says no.
    pub fn forget_closed(&mut self, mut open: impl FnMut(PaneId) -> bool) {
        self.held.retain(|&pane| open(pane));
    }

    /// Moves the pointer to `at`, which the page under it hears of, or the page a held button was pressed on wherever the pointer is.
    pub fn moved(&mut self, at: Point) -> Option<OnPage> {
        self.at = at;
        self.target()
    }

    /// Presses `button`, which focuses the page under the pointer.
    pub fn press<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        button: PointerButton,
    ) -> Option<OnPage> {
        let on_page = self.target()?;
        self.held.press(button, on_page.pane);
        app.focus_pane(on_page.pane);
        Some(on_page)
    }

    /// Lets go of `button`, which the page its press went to hears of wherever the pointer is, and no page when its press reached none.
    pub fn release(&mut self, button: PointerButton) -> Option<OnPage> {
        let pane = self.held.release(button)?;
        self.nearest(pane)
    }

    /// The page the wheel scrolls.
    pub fn wheel(&self) -> Option<OnPage> {
        self.under()
    }

    /// The page a held button was pressed on, or else the page under the pointer.
    fn target(&self) -> Option<OnPage> {
        match self.held.first() {
            Some((_, &pane)) => self.nearest(pane),
            None => self.under(),
        }
    }

    /// The page under the pointer.
    fn under(&self) -> Option<OnPage> {
        self.areas.iter().find_map(|area| {
            let &Area::Page { pane, page, prompt } = area;
            let on_prompt = prompt.is_some_and(|prompt| prompt.contains(self.at));
            (page.contains(self.at) && !on_prompt).then(|| OnPage {
                pane,
                at: relative_to(page, self.at),
            })
        })
    }

    /// The point of the page in `pane` nearest to the pointer, or nothing while the page is out of view.
    fn nearest(&self, pane: PaneId) -> Option<OnPage> {
        self.areas.iter().find_map(|area| {
            let &Area::Page { pane: id, page, .. } = area;
            (id == pane).then(|| OnPage {
                pane,
                at: nearest_on_page(page, self.at),
            })
        })
    }
}

/// `at` relative to the top-left corner of `rect`.
fn relative_to(rect: Rect, at: Point) -> Point {
    Point {
        x: at.x - rect.left,
        y: at.y - rect.top,
    }
}

/// `at` relative to the top-left corner of `page`, moved onto the page and at least one pixel inside its far edges.
// The true position is not told instead, because an engine drops a release whose point hits nothing in the page.
fn nearest_on_page(page: Rect, at: Point) -> Point {
    let last = |side: f64| (side - 1.0).max(0.0);
    let local = relative_to(page, at);
    Point {
        x: local.x.clamp(0.0, last(page.width)),
        y: local.y.clamp(0.0, last(page.height)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pane_id::PaneIds;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// The pointer over a page from 100, 0 to 500, 400, with a prompt over it or not.
    fn over_page(prompt: Option<Rect>) -> (Pointer, PaneId) {
        let pane = PaneIds::default().allocate();
        let mut pointer = Pointer::default();
        pointer.painted(vec![Area::Page {
            pane,
            page: rect(100.0, 0.0, 400.0, 400.0),
            prompt,
        }]);
        (pointer, pane)
    }

    fn prompt() -> Option<Rect> {
        Some(rect(140.0, 150.0, 320.0, 30.0))
    }

    #[test]
    fn a_page_hears_where_on_it_the_pointer_is() {
        let (mut pointer, pane) = over_page(None);
        let at = point(200.0, 160.0);
        assert_eq!(
            pointer.moved(point(300.0, 160.0)),
            Some(OnPage { pane, at })
        );
    }

    #[test]
    fn the_pointer_beside_the_prompt_reaches_the_page_and_on_the_prompt_does_not() {
        let (mut pointer, _) = over_page(prompt());
        assert!(pointer.moved(point(300.0, 300.0)).is_some());
        assert_eq!(pointer.moved(point(300.0, 160.0)), None);
    }

    #[test]
    fn the_pointer_off_every_page_reaches_none() {
        let (mut pointer, _) = over_page(None);
        assert_eq!(pointer.moved(point(50.0, 160.0)), None);
    }

    #[test]
    fn a_page_out_of_view_takes_no_pointer() {
        let (mut pointer, _) = over_page(None);
        pointer.painted(Vec::new());
        assert_eq!(pointer.moved(point(300.0, 160.0)), None);
    }

    #[test]
    fn a_point_on_the_page_stays_where_it_is() {
        let page = rect(100.0, 50.0, 400.0, 300.0);
        assert_eq!(
            nearest_on_page(page, point(220.5, 130.0)),
            point(120.5, 80.0)
        );
    }

    #[test]
    fn a_point_left_of_or_above_the_page_moves_to_its_near_edges() {
        let page = rect(100.0, 50.0, 400.0, 300.0);
        assert_eq!(nearest_on_page(page, point(70.0, 45.0)), point(0.0, 0.0));
    }

    #[test]
    fn a_point_right_of_or_below_the_page_moves_a_pixel_inside_its_far_edges() {
        let page = rect(100.0, 50.0, 400.0, 300.0);
        assert_eq!(
            nearest_on_page(page, point(500.0, 1000.0)),
            point(399.0, 299.0)
        );
    }

    #[test]
    fn a_page_without_area_keeps_the_point_at_its_corner() {
        let page = rect(0.0, 0.0, 0.0, 0.0);
        assert_eq!(nearest_on_page(page, point(10.0, -10.0)), point(0.0, 0.0));
    }
}
