//! When what a program reports is worth calling the user for, who may be looking elsewhere.

use std::collections::HashMap;

use crate::domain::program_status::{State, Summary};

/// Where the user looks, as seen from one terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gaze {
    /// At the terminal itself.
    Terminal,
    /// At another column of the window.
    Window,
    /// At something other than the window.
    Away,
}

/// What the user was called for in each session and has not answered yet.
#[derive(Debug, Default)]
pub struct Attention {
    called: HashMap<u128, State>,
}

impl Attention {
    /// Returns what to call the user for, given the `news` a report of `session` brought while they looked at `gaze`.
    ///
    /// A session calls again only once the user has seen to it, or for something that claims them more strongly than the last call.
    // Held back until the user comes rather than for a while, because no pause is right for both a program that flips every second and one that asks twice in a minute.
    pub fn calls(&mut self, session: u128, news: Option<Summary>, gaze: Gaze) -> Option<Summary> {
        if gaze == Gaze::Terminal {
            self.see(session);
            return None;
        }
        let news = news?;
        let worth_it = match news.state {
            State::Blocked => true,
            // Nothing waits on the user here, so it does not interrupt what they do in the window, where the dashboard lists it.
            State::Error | State::Done => gaze == Gaze::Away,
            State::Working | State::Idle => false,
        };
        let called_already = self
            .called
            .get(&session)
            .is_some_and(|&last| last >= news.state);
        if !worth_it || called_already {
            return None;
        }
        self.called.insert(session, news.state);
        Some(news)
    }

    /// Notes that the user has seen to `session`, so that the next thing it reports may call them again.
    pub fn see(&mut self, session: u128) {
        self.called.remove(&session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: u128 = 1;

    fn status(state: State) -> Summary {
        Summary {
            state,
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    /// Whether the last of `states` calls, each reported after the one before while the user looks at `gaze`.
    fn last_calls(attention: &mut Attention, states: &[State], gaze: Gaze) -> bool {
        let mut calls = false;
        for &state in states {
            calls = attention
                .calls(SESSION, Some(status(state)), gaze)
                .is_some();
        }
        calls
    }

    #[test]
    fn a_program_that_waits_calls_unless_the_user_looks_at_its_terminal() {
        for (gaze, calls) in [
            (Gaze::Terminal, false),
            (Gaze::Window, true),
            (Gaze::Away, true),
        ] {
            assert_eq!(
                last_calls(&mut Attention::default(), &[State::Blocked], gaze),
                calls,
                "{gaze:?}"
            );
        }
    }

    #[test]
    fn a_program_that_ends_calls_only_when_the_user_is_away_from_the_window() {
        for state in [State::Done, State::Error] {
            for (gaze, calls) in [
                (Gaze::Terminal, false),
                (Gaze::Window, false),
                (Gaze::Away, true),
            ] {
                assert_eq!(
                    last_calls(&mut Attention::default(), &[state], gaze),
                    calls,
                    "{state:?} {gaze:?}"
                );
            }
        }
    }

    #[test]
    fn a_program_that_works_or_idles_never_calls() {
        for state in [State::Working, State::Idle] {
            assert!(!last_calls(&mut Attention::default(), &[state], Gaze::Away));
        }
    }

    #[test]
    fn a_program_that_flips_its_status_calls_once() {
        let mut attention = Attention::default();
        assert!(last_calls(&mut attention, &[State::Blocked], Gaze::Away));
        for _ in 0..3 {
            assert!(!last_calls(
                &mut attention,
                &[State::Working, State::Blocked],
                Gaze::Away
            ));
        }
    }

    #[test]
    fn a_program_that_comes_to_wait_calls_even_after_it_called_for_less() {
        let mut attention = Attention::default();
        assert!(last_calls(&mut attention, &[State::Done], Gaze::Away));
        assert!(last_calls(
            &mut attention,
            &[State::Working, State::Blocked],
            Gaze::Away
        ));
        assert!(!last_calls(
            &mut attention,
            &[State::Working, State::Done],
            Gaze::Away
        ));
    }

    #[test]
    fn a_program_calls_again_once_the_user_has_seen_to_it() {
        let mut attention = Attention::default();
        last_calls(&mut attention, &[State::Blocked], Gaze::Away);
        attention.see(SESSION);
        assert!(last_calls(
            &mut attention,
            &[State::Working, State::Blocked],
            Gaze::Away
        ));
    }

    #[test]
    fn a_report_the_user_watches_come_in_counts_as_seen_to() {
        let mut attention = Attention::default();
        last_calls(&mut attention, &[State::Blocked], Gaze::Away);
        last_calls(&mut attention, &[State::Working], Gaze::Terminal);
        assert!(last_calls(&mut attention, &[State::Blocked], Gaze::Away));
    }

    #[test]
    fn a_report_that_is_no_news_does_not_call() {
        assert_eq!(Attention::default().calls(SESSION, None, Gaze::Away), None);
    }

    #[test]
    fn one_session_calling_leaves_the_others_free_to_call() {
        let mut attention = Attention::default();
        for session in [1, 2] {
            let news = Some(status(State::Blocked));
            assert_eq!(attention.calls(session, news.clone(), Gaze::Away), news);
        }
    }
}
