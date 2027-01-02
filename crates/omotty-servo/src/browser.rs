//! The one Servo of a window, started for the first page it is asked for.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Context as _;
use dpi::PhysicalSize;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::pages::{Pages, Url};
use servo::{
    Opts, Preferences, RenderingContext, Servo, ServoBuilder, Theme, UserContentManager,
    WebViewBuilder,
};

use crate::context::PageContext;
use crate::user_content::user_content;
use crate::web_page::{Delegate, Shared, WebPage};

/// Opens pages, starting the window's one Servo for the first of them.
pub struct Browser {
    events: Arc<dyn EventSink>,
    waker: Arc<dyn Fn() + Send + Sync>,
    /// How large a page is until its column has been painted.
    new_page: PhysicalSize<u32>,
    scale_factor: f64,
    /// Where the pages keep what they remember between starts, if anywhere.
    directory: Option<PathBuf>,
    theme: Theme,
    // Started on demand, because Servo is slow to start and many windows never show a page.
    engine: Option<Engine>,
}

/// The window's one Servo and what every page of it is shown with.
struct Engine {
    servo: Servo,
    content: Rc<UserContentManager>,
}

impl Engine {
    fn start(waker: &Arc<dyn Fn() + Send + Sync>, directory: Option<PathBuf>) -> Self {
        // A second install fails only because a provider is already in place, which is what is needed.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let servo = ServoBuilder::default()
            .opts(Opts {
                config_dir: directory,
                ..Opts::default()
            })
            .preferences(Preferences {
                // A script of GitHub stops at the first of these two that is missing, and the parts of a page it loads later never arrive.
                // The other experimental preferences stay off, because each turns on an implementation Servo calls partial and no page was seen to need one.
                dom_adoptedstylesheet_enabled: true,
                dom_intersection_observer_enabled: true,
                ..Preferences::default()
            })
            .event_loop_waker(Box::new(Waker(Arc::clone(waker))))
            .build();
        servo.setup_logging();
        let content = user_content(&servo);
        Self { servo, content }
    }
}

impl Browser {
    /// A browser reporting through `events`, whose `waker` is called from any thread when Servo has work for [`Self::spin`].
    ///
    /// Pages keep their cookies and storage in `directory`, which must exist and be writable, and with `None` forget them when the browser is dropped.
    /// The cookies are written there only as the browser is dropped.
    /// Pages that come in light and dark show themselves in `theme`.
    pub fn new(
        events: Arc<dyn EventSink>,
        waker: Arc<dyn Fn() + Send + Sync>,
        directory: Option<PathBuf>,
        theme: Theme,
    ) -> Self {
        Self {
            events,
            waker,
            new_page: PhysicalSize::new(1, 1),
            scale_factor: 1.0,
            directory,
            theme,
            engine: None,
        }
    }

    /// Has new pages start with `size`, in device pixels, and with the window's `scale_factor`.
    pub fn set_new_page(&mut self, size: PhysicalSize<u32>, scale_factor: f64) {
        self.new_page = size;
        self.scale_factor = scale_factor;
    }

    /// Runs the work Servo asked to be woken for.
    pub fn spin(&self) {
        if let Some(engine) = &self.engine {
            engine.servo.spin_event_loop();
        }
    }

    /// The page of the column `pane`, shown by the webview `builder` makes on `context`.
    fn build(&self, pane: PaneId, builder: WebViewBuilder, context: Rc<PageContext>) -> WebPage {
        let shared = Shared::default();
        let delegate = Delegate {
            pane,
            events: Arc::clone(&self.events),
            shared: shared.clone(),
        };
        let webview = builder
            .hidpi_scale_factor(euclid::Scale::new(self.scale_factor as f32))
            .delegate(Rc::new(delegate))
            .build();
        webview.notify_theme_change(self.theme);
        let size = context.size();
        WebPage::new(
            pane,
            Arc::clone(&self.events),
            webview,
            context,
            shared,
            size,
        )
    }
}

/// What a new page of `size` is painted into.
///
/// # Errors
/// Fails when the OpenGL context cannot be made.
fn new_context(size: PhysicalSize<u32>) -> anyhow::Result<Rc<PageContext>> {
    // Servo refuses an empty surface; the first paint resizes it to the column.
    let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
    let context = PageContext::new(size).context("create the page's GL context")?;
    Ok(Rc::new(context))
}

impl Pages for Browser {
    type Page = WebPage;
    type Error = anyhow::Error;

    /// Opens `url` in a new webview.
    ///
    /// # Errors
    /// Fails when the page's OpenGL context cannot be made.
    fn open(&mut self, pane: PaneId, url: Url) -> anyhow::Result<WebPage> {
        let engine = self
            .engine
            .get_or_insert_with(|| Engine::start(&self.waker, self.directory.clone()));
        let context = new_context(self.new_page)?;
        let builder = WebViewBuilder::new(
            &engine.servo,
            Rc::clone(&context) as Rc<dyn RenderingContext>,
        )
        .url(url.clone())
        .user_content_manager(Rc::clone(&engine.content));
        Ok(self.build(pane, builder, context).opened_with(url))
    }

    fn open_requested(&mut self, pane: PaneId, opener: &WebPage) -> Option<WebPage> {
        let engine = self.engine.as_ref()?;
        let request = opener.take_requested()?;
        // A page that its opener writes into goes by the opener's size until Servo hears of another.
        // Servo takes no notice of a size the page has already, so the page starts a pixel wider than it is to be.
        let PhysicalSize { width, height } = self.new_page;
        let context = new_context(PhysicalSize::new(width + 1, height))
            .inspect_err(|err| eprintln!("omotty: open a page another asked for: {err:#}"))
            .ok()?;
        // Built from the request rather than from the address, which Servo tells only once the page loads it, and so that the new page knows its opener.
        let builder = request
            .builder(Rc::clone(&context) as Rc<dyn RenderingContext>)
            .user_content_manager(Rc::clone(&engine.content));
        let mut page = self.build(pane, builder, context);
        page.resize(self.new_page);
        Some(page)
    }

    /// Ends `page`, whose webview goes with it.
    fn close(&mut self, page: WebPage) {
        drop(page);
    }
}

struct Waker(Arc<dyn Fn() + Send + Sync>);

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(Self(Arc::clone(&self.0)))
    }

    fn wake(&self) {
        (self.0)();
    }
}
