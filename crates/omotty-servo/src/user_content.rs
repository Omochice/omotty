//! What omotty adds to every page it shows.

use std::rc::Rc;

use servo::user_contents::UserStyleSheet;
use servo::{Servo, UserContentManager};
use url::Url;

// Only the names that the advertising networks' own snippets give their slots, so that nothing a page wrote for itself is hidden.
// `!important`, because the usual snippet sets `display: block` on the slot inline, and a user style sheet otherwise loses to the page's own.
const HIDE_AD_SLOTS: &str = r#"
ins.adsbygoogle,
[data-ad-slot],
[id^="div-gpt-ad"],
[id^="google_ads_iframe"],
[id^="taboola-"],
.OUTBRAIN {
  display: none !important;
}
"#;

/// The content every page of `servo` is shown with: a style sheet that hides the slots advertisements are put in.
pub(crate) fn user_content(servo: &Servo) -> Rc<UserContentManager> {
    let manager = UserContentManager::new(servo);
    let location = Url::parse("omotty:hide-ad-slots.css").expect("a constant URL parses");
    manager.add_stylesheet(Rc::new(UserStyleSheet::new(
        HIDE_AD_SLOTS.to_owned(),
        location,
    )));
    Rc::new(manager)
}
