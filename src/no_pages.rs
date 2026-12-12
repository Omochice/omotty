//! Stands in for a browser engine until one is built in, so that the strip can be asked for a page and answer that there is none.

use anyhow::anyhow;
use omotty_core::domain::geometry::Point;
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::port::pages::{Page, Pages, Scroll, Url};

/// Opens no page.
pub struct NoPages;

/// The page `NoPages` never opens, so no value of it exists.
pub enum NoPage {}

impl Pages for NoPages {
    type Page = NoPage;
    type Error = anyhow::Error;

    fn open(&mut self, _: PaneId, url: Url) -> anyhow::Result<NoPage> {
        Err(anyhow!("no browser engine is built in to show {url}"))
    }

    fn close(&mut self, page: NoPage) {
        match page {}
    }
}

impl Page for NoPage {
    fn title(&self) -> Option<String> {
        match *self {}
    }

    fn url(&self) -> Option<Url> {
        match *self {}
    }

    fn load(&self, _: Url) {
        match *self {}
    }

    fn back(&self) {
        match *self {}
    }

    fn forward(&self) {
        match *self {}
    }

    fn reload(&self) {
        match *self {}
    }

    fn scroll(&self, _: Scroll) {
        match *self {}
    }

    fn key(&self, _: &KeyStroke) {
        match *self {}
    }

    fn click(&self, _: Point) {
        match *self {}
    }

    fn find_clickables(&self) {
        match *self {}
    }

    fn find(&self, _: &str) {
        match *self {}
    }

    fn next_match(&self) {
        match *self {}
    }

    fn previous_match(&self) {
        match *self {}
    }

    fn editing(&self) -> bool {
        match *self {}
    }

    fn leave_editing(&self) {
        match *self {}
    }
}
