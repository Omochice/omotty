//! The Vim-like keys of a page and what they open over it, run from omotty rather than from a script in the page.
//!
//! Kept outside the page so that no page script can swallow the keys, they work before a page has loaded, and addresses are read by the same rules everywhere.

use std::collections::HashSet;

use crate::domain::address::{self, is_web};
use crate::domain::display_text;
use crate::domain::geometry::Rect;
use crate::domain::hints::{HintPicker, Pick};
use crate::domain::key_input::Key;
use crate::domain::key_stroke::{KeyCode, KeyStroke};
use crate::domain::page_keys::{PageCommand, PageKeys};
use crate::domain::sequences::{Typed, Typing};
use crate::domain::strip_keys::Chord;
use crate::port::default_browser::DefaultBrowser;
use crate::port::pages::{ClickablesRequest, Page, Url};

/// What a prompt over a page asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// An address or search to load, as `o` asks.
    Address,
    /// Text to find on the page, as `/` asks.
    Search,
}

/// What is open over a page.
#[derive(Debug, Default)]
pub enum Overlay {
    /// Nothing; keys go to the commands or the page.
    #[default]
    None,
    /// A line of text being typed, which the UI edits in place.
    Prompt {
        /// What the text is for.
        purpose: Purpose,
        /// The text typed so far.
        text: String,
    },
    /// Labels over what can be clicked, one of which is being typed.
    Hints {
        /// The labels and what has been typed towards one.
        picker: HintPicker,
        /// Where the labelled targets are, in the picker's order.
        targets: Vec<Rect>,
    },
}

/// What a key press on a page leaves for the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAsks {
    /// Nothing, as the press was the page's own or is done with.
    Nothing,
    /// To have the text of the field that holds the focus edited.
    EditField,
}

/// The address of a page with nothing on it.
pub(super) fn blank() -> Url {
    Url::parse("about:blank").expect("it is an address")
}

/// An address the page is not at yet, because the app ended while a page was loading there.
#[derive(Debug)]
struct HeldBack {
    url: Url,
    /// Whether the page is on its way there by now.
    asked: bool,
}

/// The keys of one page and whatever they have open over it.
#[derive(Debug, Default)]
pub struct PageControl {
    /// Kept until the page is at an address of its own, so that it goes by this one until then.
    held_back: Option<HeldBack>,
    typing: Typing,
    /// Keys whose press reached the page, so that only their release follows it there.
    forwarded: HashSet<KeyCode>,
    overlay: Overlay,
    /// The request for clickables `f` sent last, from which the next is numbered.
    last_request: ClickablesRequest,
    /// The request for clickables whose answer may still open hints, so that a late answer, or one to an earlier request, opens nothing.
    awaited: Option<ClickablesRequest>,
}

impl PageControl {
    /// The keys of a page that is blank until the user asks for `url`.
    pub fn holding_back(url: Url) -> Self {
        Self {
            held_back: Some(HeldBack { url, asked: false }),
            ..Self::default()
        }
    }

    /// The address that is held back, until the page has arrived there or anywhere else.
    pub fn held_back(&self) -> Option<&Url> {
        self.held_back.as_ref().map(|held| &held.url)
    }

    /// Where `page` is, or is to be once the address held back is asked for.
    pub fn address(&self, page: &impl Page) -> Option<Url> {
        self.held_back().cloned().or_else(|| page.url())
    }

    /// What `page` is called, which is by its address while that is held back.
    pub fn title(&self, page: &impl Page) -> Option<String> {
        match self.held_back() {
            Some(url) => Some(url.to_string()),
            None => page.title(),
        }
    }

    /// What to tell the user over the page: that it is held back, until they ask for it.
    pub fn notice(&self) -> Option<String> {
        let held = self.held_back.as_ref().filter(|held| !held.asked)?;
        let url = display_text::line(held.url.as_str())?;
        Some(format!(
            "omotty ended while {url} was loading · Enter loads it"
        ))
    }

    /// Lets go of the address held back once `page` has arrived at one that it was asked for.
    pub fn arrive(&mut self, page: &impl Page) {
        self.held_back.take_if(|held| {
            let arrived = |url| url != blank() || held.url == url;
            held.asked && page.url().is_some_and(arrived)
        });
    }

    /// Loads the address held back, telling whether there is one not asked for yet.
    fn load_held_back(&mut self, page: &impl Page) -> bool {
        let Some(HeldBack { url, asked: false }) = &self.held_back else {
            return false;
        };
        self.load(page, url.clone());
        true
    }

    fn load(&mut self, page: &impl Page, url: Url) {
        if let Some(held) = &mut self.held_back {
            *held = HeldBack {
                url: url.clone(),
                asked: true,
            };
        }
        page.load(url);
    }

    /// Runs the command a key completes, or hands the key to `page` when it belongs there.
    ///
    /// `chord` is the press read without the modifiers' effect on the key, or `None` when no chord names the key.
    /// `bound` says which keys ask for which command, and `browser` is where a command shows the page outside the app.
    /// A release reaches the page only when its press did, so that the page sees every key it saw go down go up, and no other.
    pub fn key(
        &mut self,
        page: &impl Page,
        browser: &dyn DefaultBrowser,
        bound: &PageKeys,
        chord: Option<Chord<'_>>,
        stroke: &KeyStroke,
    ) -> PageAsks {
        if !stroke.pressed {
            if self.forwarded.remove(&stroke.code) {
                page.key(stroke);
            }
            return PageAsks::Nothing;
        }
        match self.overlay {
            // The UI edits the prompt text from the same key events.
            Overlay::Prompt { .. } => return PageAsks::Nothing,
            Overlay::Hints { .. } => {
                self.pick(page, stroke);
                return PageAsks::Nothing;
            }
            Overlay::None => {}
        }
        if stroke.input.key == Key::Enter && self.load_held_back(page) {
            return PageAsks::Nothing;
        }
        let escape = stroke.input.key == Key::Escape;
        let command = chord.and_then(|chord| bound.pressed.action(chord));
        if page.editing() {
            if escape {
                page.leave_editing();
            } else if command == Some(PageCommand::EditField) {
                return PageAsks::EditField;
            } else {
                self.forward(page, stroke);
            }
            return PageAsks::Nothing;
        }
        if let Some(command) = command {
            self.typing.cancel();
            return self.run(page, browser, command);
        }
        let typed = match &stroke.input.key {
            Key::Character(text) if !stroke.input.modifiers.make_command() => text.as_str(),
            _ => {
                if escape {
                    self.typing.cancel();
                    self.awaited = None;
                }
                self.forward(page, stroke);
                return PageAsks::Nothing;
            }
        };
        match self.typing.press(&bound.typed, typed) {
            Typed::Complete(command) => return self.run(page, browser, command),
            Typed::Begun => {}
            Typed::Unbound => self.forward(page, stroke),
        }
        PageAsks::Nothing
    }

    /// Labels `targets`, the page's answer to `request`, unless the answer is no longer wanted.
    ///
    /// Only the answer to the latest `f` is wanted, and not once Escape, a focus change or something else opening over the page has moved on from it.
    pub fn clickables(&mut self, request: ClickablesRequest, targets: Vec<Rect>) {
        if self.awaited != Some(request) {
            return;
        }
        self.awaited = None;
        if !matches!(self.overlay, Overlay::None) {
            return;
        }
        if !targets.is_empty() {
            self.overlay = Overlay::Hints {
                picker: HintPicker::new(targets.len()),
                targets,
            };
        }
    }

    /// Closes whatever is open over the page and forgets any answer still awaited.
    pub fn dismiss(&mut self) {
        self.overlay = Overlay::None;
        self.awaited = None;
    }

    /// Acts on the prompt's text and closes it: loads the address or search typed, or finds the text on `page`.
    ///
    /// Text that names nothing to load, such as blanks, closes the prompt and loads nothing.
    pub fn submit(&mut self, page: &impl Page) {
        let Overlay::Prompt { purpose, text } = std::mem::take(&mut self.overlay) else {
            return;
        };
        match purpose {
            Purpose::Address => {
                if let Some(url) = address::resolve(&text) {
                    self.load(page, url);
                }
            }
            Purpose::Search => page.find(&text),
        }
    }

    /// The text of the open prompt, for the UI to edit in place.
    pub fn prompt_mut(&mut self) -> Option<&mut String> {
        match &mut self.overlay {
            Overlay::Prompt { text, .. } => Some(text),
            Overlay::None | Overlay::Hints { .. } => None,
        }
    }

    /// What is open over the page, for the UI to draw.
    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    fn forward(&mut self, page: &impl Page, stroke: &KeyStroke) {
        self.forwarded.insert(stroke.code);
        page.key(stroke);
    }

    fn run(
        &mut self,
        page: &impl Page,
        browser: &dyn DefaultBrowser,
        command: PageCommand,
    ) -> PageAsks {
        match command {
            PageCommand::Scroll(by) => page.scroll(by),
            PageCommand::Back => page.back(),
            PageCommand::Forward => page.forward(),
            PageCommand::Reload => {
                if !self.load_held_back(page) {
                    page.reload();
                }
            }
            PageCommand::OpenAddress => {
                self.overlay = Overlay::Prompt {
                    purpose: Purpose::Address,
                    text: self.address(page).map(String::from).unwrap_or_default(),
                };
            }
            PageCommand::Search => {
                self.overlay = Overlay::Prompt {
                    purpose: Purpose::Search,
                    text: String::new(),
                };
            }
            PageCommand::NextMatch => page.next_match(),
            PageCommand::PreviousMatch => page.previous_match(),
            PageCommand::Hints => {
                self.last_request = self.last_request.next();
                self.awaited = Some(self.last_request);
                page.find_clickables(self.last_request);
            }
            PageCommand::EditField => return PageAsks::EditField,
            PageCommand::OpenOutside => {
                // A page can be at an address of its own choosing, and one off the web would open a local file or start whichever application claims it.
                if let Some(url) = self.address(page).filter(is_web) {
                    browser.open(&url);
                }
            }
        }
        PageAsks::Nothing
    }

    fn pick(&mut self, page: &impl Page, stroke: &KeyStroke) {
        let Overlay::Hints { picker, targets } = &mut self.overlay else {
            return;
        };
        let key = match &stroke.input.key {
            Key::Character(text) => text.chars().next(),
            _ => None,
        };
        match key.map(|key| picker.type_key(key)) {
            Some(Pick::Narrowed) => {}
            Some(Pick::Chosen(index)) => {
                page.click(targets[index].center());
                self.overlay = Overlay::None;
            }
            Some(Pick::Missed) | None => self.overlay = Overlay::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::app::fake_default_browser::FakeDefaultBrowser;
    use crate::app::fake_page::{Call, FakePage, PageLog, PageState, rect, release};
    use crate::domain::geometry::Point;
    use crate::domain::key_input::KeyInput;
    use crate::domain::key_stroke::Code;
    use crate::domain::pane_id::PaneIds;
    use crate::domain::scroll::Scroll;
    use crate::domain::strip_keys::{ALT, Modifiers};

    const CONTROL: Modifiers = Modifiers {
        control: true,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };

    struct Rig {
        keys: PageKeys,
        control: PageControl,
        page: FakePage,
        state: Rc<PageState>,
        log: Rc<RefCell<PageLog>>,
        browser: FakeDefaultBrowser,
    }

    fn rig() -> Rig {
        let log = Rc::new(RefCell::new(PageLog::default()));
        let (page, state) = FakePage::new(PaneIds::default().allocate(), Rc::clone(&log));
        Rig {
            keys: PageKeys::default(),
            control: PageControl::default(),
            page,
            state,
            log,
            browser: FakeDefaultBrowser::default(),
        }
    }

    impl Rig {
        fn key(&mut self, stroke: &KeyStroke) -> PageAsks {
            let input = &stroke.input;
            let chord = match &input.key {
                Key::Character(text) => Some(text.as_str()),
                key => key.name(),
            }
            .map(|key| Chord::new(input.modifiers, key));
            self.control
                .key(&self.page, &self.browser, &self.keys, chord, stroke)
        }

        fn type_text(&mut self, text: &str) {
            for character in text.chars() {
                self.key(&press(&character.to_string()));
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.log.borrow().calls.clone()
        }

        fn forwarded(&self) -> Vec<KeyStroke> {
            self.log
                .borrow()
                .calls
                .iter()
                .filter_map(|call| match call {
                    Call::Key(stroke) => Some(stroke.clone()),
                    _ => None,
                })
                .collect()
        }

        /// Every request for clickables the page received, in order.
        fn requests(&self) -> Vec<ClickablesRequest> {
            self.log.borrow().clickables_requests.clone()
        }

        /// Answers the latest request for clickables with `targets`.
        fn answer(&mut self, targets: Vec<Rect>) {
            let request = *self.requests().last().expect("no request to answer");
            self.control.clickables(request, targets);
        }

        fn hints_open(&self) -> bool {
            matches!(self.control.overlay(), Overlay::Hints { .. })
        }
    }

    /// The press of the key typing `text`, on a physical key of its own.
    fn press(text: &str) -> KeyStroke {
        with_modifiers(text, Modifiers::default())
    }

    fn with_modifiers(text: &str, modifiers: Modifiers) -> KeyStroke {
        let code = text.chars().next().map_or(0, u32::from);
        KeyStroke {
            input: KeyInput {
                key: Key::Character(text.to_owned()),
                text: Some(text.to_owned()),
                modifiers,
            },
            code: KeyCode(code),
            position: Code::Unidentified,
            pressed: true,
            repeat: false,
        }
    }

    fn named(key: Key) -> KeyStroke {
        KeyStroke {
            input: KeyInput {
                key,
                text: None,
                modifiers: Modifiers::default(),
            },
            code: KeyCode(1000),
            position: Code::Unidentified,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn j_scrolls_down_a_step_without_reaching_the_page() {
        let mut rig = rig();
        rig.key(&press("j"));
        assert_eq!(rig.calls(), vec![Call::Scroll(Scroll::StepDown)]);
    }

    #[test]
    fn gg_scrolls_to_the_top_and_the_first_g_is_held_back() {
        let mut rig = rig();
        rig.key(&press("g"));
        assert_eq!(rig.calls(), vec![]);
        rig.key(&press("g"));
        assert_eq!(rig.calls(), vec![Call::Scroll(Scroll::Top)]);
    }

    #[test]
    fn gx_shows_the_address_in_the_default_browser_and_leaves_the_page_alone() {
        let mut rig = rig();
        let address = Url::parse("https://where.test/now").unwrap();
        *rig.state.url.borrow_mut() = Some(address.clone());
        rig.type_text("gx");
        assert_eq!(*rig.browser.0.borrow(), vec![address]);
        assert_eq!(rig.calls(), vec![]);
    }

    #[test]
    fn gx_on_a_page_off_the_web_shows_nothing() {
        let mut rig = rig();
        *rig.state.url.borrow_mut() = Url::parse("file:///Applications/Calculator.app").ok();
        rig.type_text("gx");
        assert_eq!(*rig.browser.0.borrow(), vec![]);
    }

    #[test]
    fn gx_on_a_page_without_an_address_shows_nothing() {
        let mut rig = rig();
        rig.type_text("gx");
        assert_eq!(*rig.browser.0.borrow(), vec![]);
        assert_eq!(rig.calls(), vec![]);
    }

    #[test]
    fn an_unbound_key_and_a_chord_go_to_the_page() {
        let mut rig = rig();
        let x = press("x");
        let ctrl_f = with_modifiers("f", CONTROL);
        rig.key(&x);
        rig.key(&ctrl_f);
        assert_eq!(rig.forwarded(), vec![x, ctrl_f]);
    }

    #[test]
    fn slash_opens_an_empty_search_prompt_that_swallows_keys_until_submitted() {
        let mut rig = rig();
        rig.key(&press("/"));
        assert!(matches!(
            rig.control.overlay(),
            Overlay::Prompt {
                purpose: Purpose::Search,
                text
            } if text.is_empty()
        ));
        rig.key(&press("j"));
        rig.key(&release(&press("j")));
        assert_eq!(rig.calls(), vec![]);
        rig.control.prompt_mut().unwrap().push_str("foo");
        rig.control.submit(&rig.page);
        assert_eq!(rig.calls(), vec![Call::Find("foo".to_owned())]);
        assert!(matches!(rig.control.overlay(), Overlay::None));
    }

    #[test]
    fn o_opens_a_prompt_holding_the_address_and_loads_what_is_submitted() {
        let mut rig = rig();
        *rig.state.url.borrow_mut() = Some(Url::parse("https://where.test/now").unwrap());
        rig.key(&press("o"));
        assert_eq!(
            rig.control.prompt_mut().map(|text| text.as_str()),
            Some("https://where.test/now")
        );
        *rig.control.prompt_mut().unwrap() = "example.com".to_owned();
        rig.control.submit(&rig.page);
        assert_eq!(
            rig.calls(),
            vec![Call::Load(Url::parse("https://example.com/").unwrap())]
        );
    }

    #[test]
    fn submitting_blanks_as_an_address_loads_nothing_and_closes_the_prompt() {
        let mut rig = rig();
        rig.key(&press("o"));
        *rig.control.prompt_mut().unwrap() = "  ".to_owned();
        rig.control.submit(&rig.page);
        assert_eq!(rig.calls(), vec![]);
        assert!(matches!(rig.control.overlay(), Overlay::None));
    }

    #[test]
    fn dismissing_the_prompt_discards_its_text() {
        let mut rig = rig();
        rig.key(&press("/"));
        rig.control.prompt_mut().unwrap().push_str("foo");
        rig.control.dismiss();
        rig.control.submit(&rig.page);
        assert_eq!(rig.calls(), vec![]);
        assert_eq!(rig.control.prompt_mut(), None);
    }

    #[test]
    fn a_key_held_with_a_modifier_asks_for_what_the_user_bound_to_it() {
        let mut rig = rig();
        let chord = Chord::new(CONTROL, "u");
        rig.keys
            .pressed
            .bind(chord, PageCommand::Scroll(Scroll::HalfPageUp));
        rig.type_text("g");
        let control_u = with_modifiers("u", CONTROL);
        rig.key(&control_u);
        rig.type_text("g");
        assert_eq!(rig.calls(), [Call::Scroll(Scroll::HalfPageUp)]);
        rig.state.editing.set(true);
        rig.key(&control_u);
        assert_eq!(rig.forwarded(), [control_u]);
    }

    #[test]
    fn alt_e_asks_to_have_the_field_edited_while_it_takes_keys_or_not() {
        for editing in [true, false] {
            let mut rig = rig();
            rig.state.editing.set(editing);
            let asks = rig.key(&with_modifiers("e", ALT));
            assert_eq!(asks, PageAsks::EditField);
            assert_eq!(rig.calls(), []);
        }
    }

    #[test]
    fn escape_cancels_a_half_typed_sequence_and_reaches_the_page() {
        let mut rig = rig();
        rig.key(&press("g"));
        let escape = named(Key::Escape);
        rig.key(&escape);
        rig.key(&press("j"));
        assert_eq!(
            rig.calls(),
            vec![Call::Key(escape), Call::Scroll(Scroll::StepDown)]
        );
    }

    #[test]
    fn while_editing_escape_leaves_the_field_and_every_other_key_reaches_the_page() {
        let mut rig = rig();
        rig.state.editing.set(true);
        let j = press("j");
        rig.key(&j);
        rig.key(&named(Key::Escape));
        assert_eq!(rig.calls(), vec![Call::Key(j), Call::LeaveEditing]);
    }

    #[test]
    fn f_asks_for_the_clickables_and_typing_a_label_clicks_its_target() {
        let mut rig = rig();
        rig.key(&press("f"));
        assert_eq!(rig.calls(), vec![Call::FindClickables]);
        rig.answer(vec![rect(0.0, 0.0), rect(100.0, 200.0), rect(300.0, 400.0)]);
        assert!(rig.hints_open());
        rig.type_text("s");
        assert_eq!(
            rig.calls(),
            vec![
                Call::FindClickables,
                Call::Click(Point { x: 105.0, y: 210.0 })
            ]
        );
        assert!(!rig.hints_open());
    }

    #[test]
    fn a_key_no_label_starts_with_closes_the_hints_without_a_click() {
        let mut rig = rig();
        rig.key(&press("f"));
        rig.answer(vec![rect(0.0, 0.0), rect(1.0, 1.0)]);
        rig.type_text("z");
        assert_eq!(rig.calls(), vec![Call::FindClickables]);
        assert!(!rig.hints_open());
    }

    #[test]
    fn no_clickables_open_no_hints() {
        let mut rig = rig();
        rig.key(&press("f"));
        rig.answer(Vec::new());
        assert!(!rig.hints_open());
        rig.key(&press("j"));
        assert_eq!(
            rig.calls(),
            vec![Call::FindClickables, Call::Scroll(Scroll::StepDown)]
        );
    }

    #[test]
    fn clickables_arriving_after_escape_or_a_dismissal_open_nothing() {
        let mut rig = rig();
        rig.key(&press("f"));
        rig.key(&named(Key::Escape));
        rig.answer(vec![rect(0.0, 0.0)]);
        assert!(!rig.hints_open());
        rig.key(&press("f"));
        rig.control.dismiss();
        rig.answer(vec![rect(0.0, 0.0)]);
        assert!(!rig.hints_open());
    }

    #[test]
    fn only_the_answer_to_the_latest_request_opens_the_hints() {
        let mut rig = rig();
        rig.key(&press("f"));
        rig.key(&named(Key::Escape));
        rig.key(&press("f"));
        let [first, latest] = rig.requests()[..] else {
            panic!("expected two requests, got {:?}", rig.requests());
        };
        rig.control.clickables(first, vec![rect(0.0, 0.0)]);
        assert!(!rig.hints_open());
        rig.control.clickables(latest, vec![rect(0.0, 0.0)]);
        assert!(rig.hints_open());
    }

    #[test]
    fn clickables_never_asked_for_open_nothing() {
        let mut other = rig();
        other.key(&press("f"));
        let mut rig = rig();
        rig.control
            .clickables(other.requests()[0], vec![rect(0.0, 0.0)]);
        assert!(!rig.hints_open());
    }

    #[test]
    fn the_release_of_a_held_key_is_kept_from_the_page_and_a_forwarded_one_is_not() {
        let mut rig = rig();
        let j = press("j");
        let x = press("x");
        rig.key(&j);
        rig.key(&release(&j));
        rig.key(&x);
        rig.key(&release(&x));
        assert_eq!(rig.forwarded(), vec![x.clone(), release(&x)]);
    }

    #[test]
    fn a_key_held_while_a_prompt_opens_still_reaches_the_page_going_up() {
        let mut rig = rig();
        let down = named(Key::ArrowDown);
        rig.key(&down);
        rig.key(&press("/"));
        rig.key(&release(&down));
        assert_eq!(rig.forwarded(), vec![down.clone(), release(&down)]);
    }

    #[test]
    fn the_key_that_submits_the_prompt_sends_no_release_to_the_page() {
        let mut rig = rig();
        rig.key(&press("/"));
        let enter = named(Key::Enter);
        rig.key(&enter);
        rig.control.submit(&rig.page);
        rig.key(&release(&enter));
        assert_eq!(rig.forwarded(), vec![]);
    }

    #[test]
    fn the_key_that_dismisses_the_prompt_sends_no_release_to_the_page() {
        let mut rig = rig();
        rig.key(&press("/"));
        let escape = named(Key::Escape);
        rig.key(&escape);
        rig.control.dismiss();
        rig.key(&release(&escape));
        assert_eq!(rig.forwarded(), vec![]);
    }

    #[test]
    fn the_release_of_a_hint_key_is_kept_from_the_page() {
        let mut rig = rig();
        rig.key(&press("f"));
        rig.answer(vec![rect(0.0, 0.0), rect(1.0, 1.0)]);
        let a = press("a");
        rig.key(&a);
        rig.key(&release(&a));
        assert_eq!(rig.forwarded(), vec![]);
    }
}
