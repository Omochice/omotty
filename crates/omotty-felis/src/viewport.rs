//! Turns the ways to scroll a terminal into requests to the daemon, which holds the history and says what of it is shown.

use felis_protocol::messages::{InputMsg, PromptJump as WireJump};
use omotty_core::domain::scroll::{Distance, PromptJump, Scroll};

/// The request that scrolls a terminal of `rows` rows as `scroll` says.
///
/// Steps are counted by the daemon from where it has the terminal, so that several sent before the first is answered add up.
pub(crate) fn request(scroll: Scroll, rows: u16) -> InputMsg {
    match scroll.distance(rows) {
        Distance::Rows(rows) => InputMsg::ViewportStep { rows },
        // The daemon stops at the oldest row it has.
        Distance::ToTop => to(u32::MAX),
        Distance::ToBottom => to(0),
    }
}

/// The request that scrolls a terminal to another prompt.
pub(crate) fn prompt_request(jump: PromptJump) -> InputMsg {
    InputMsg::JumpPrompt {
        direction: match jump {
            PromptJump::Previous => WireJump::Previous,
            PromptJump::Next => WireJump::Next,
        },
    }
}

fn to(lines_from_bottom: u32) -> InputMsg {
    InputMsg::Viewport {
        lines_from_bottom,
        anchor: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_up_is_one_towards_the_oldest_row() {
        assert_eq!(
            request(Scroll::StepUp, 24),
            InputMsg::ViewportStep { rows: 1 }
        );
    }

    #[test]
    fn the_top_is_as_far_as_the_daemon_goes_and_the_bottom_is_live() {
        assert_eq!(request(Scroll::Top, 24), to(u32::MAX));
        assert_eq!(request(Scroll::Bottom, 24), to(0));
    }
}
