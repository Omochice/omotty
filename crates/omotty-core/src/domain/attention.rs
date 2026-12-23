//! When what a program reports is worth calling the user for, who may be looking elsewhere.

use std::collections::HashMap;

use crate::domain::program_notification::ProgramNotification;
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

/// How many notifications of one session are passed on until the user has seen to it.
const MOST_SAID: usize = 3;

/// What the user was called for in each session and has not answered yet.
#[derive(Debug, Default)]
pub struct Attention {
    unseen: HashMap<u128, Unseen>,
}

/// What the user was called for in one session.
#[derive(Debug, Default)]
struct Unseen {
    /// The strongest status called for.
    status: Option<State>,
    /// The notifications of its programs that were passed on.
    said: Vec<ProgramNotification>,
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
        if !worth_it {
            return None;
        }
        let called_for = &mut self.unseen.entry(session).or_default().status;
        if called_for.is_some_and(|last| last >= news.state) {
            return None;
        }
        *called_for = Some(news.state);
        Some(news)
    }

    /// Returns whether to raise `said`, which a program in `session` sent while the user looked at `gaze`.
    ///
    /// The same words are not passed on again before the user has seen to the session, and different ones only up to a small number.
    // Without a state to weigh, it also interrupts what the user does in the window, where nothing else would show it.
    pub fn passes_on(&mut self, session: u128, said: &ProgramNotification, gaze: Gaze) -> bool {
        if gaze == Gaze::Terminal {
            self.see(session);
            return false;
        }
        let said_before = &mut self.unseen.entry(session).or_default().said;
        if said_before.len() >= MOST_SAID || said_before.contains(said) {
            return false;
        }
        said_before.push(said.clone());
        true
    }

    /// Notes that the user has seen to `session`, so that the next thing it reports may call them again.
    pub fn see(&mut self, session: u128) {
        self.unseen.remove(&session);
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

    fn said(body: &str) -> ProgramNotification {
        ProgramNotification::read(None, body).unwrap()
    }

    #[test]
    fn what_a_program_says_is_passed_on_unless_the_user_looks_at_its_terminal() {
        for (gaze, passed) in [
            (Gaze::Terminal, false),
            (Gaze::Window, true),
            (Gaze::Away, true),
        ] {
            let mut attention = Attention::default();
            let passes = attention.passes_on(SESSION, &said("done"), gaze);
            assert_eq!(passes, passed, "{gaze:?}");
        }
    }

    #[test]
    fn the_same_words_are_passed_on_again_only_once_the_user_has_seen_to_the_terminal() {
        let mut attention = Attention::default();
        assert!(attention.passes_on(SESSION, &said("one"), Gaze::Away));
        assert!(attention.passes_on(SESSION, &said("two"), Gaze::Away));
        assert!(!attention.passes_on(SESSION, &said("one"), Gaze::Away));
        attention.see(SESSION);
        assert!(attention.passes_on(SESSION, &said("one"), Gaze::Away));
    }

    #[test]
    fn a_program_that_never_says_the_same_twice_is_cut_off_until_the_user_has_seen_to_it() {
        let mut attention = Attention::default();
        let passed = |attention: &mut Attention| {
            let words = (0..100).map(|count| said(&format!("{count} left")));
            words
                .filter(|said| attention.passes_on(SESSION, said, Gaze::Away))
                .count()
        };
        assert_eq!(passed(&mut attention), MOST_SAID);
        attention.see(SESSION);
        assert_eq!(passed(&mut attention), MOST_SAID);
    }

    #[test]
    fn what_a_program_says_while_the_user_watches_counts_as_seen_to() {
        let mut attention = Attention::default();
        attention.passes_on(SESSION, &said("done"), Gaze::Away);
        attention.passes_on(SESSION, &said("more"), Gaze::Terminal);
        assert!(attention.passes_on(SESSION, &said("done"), Gaze::Away));
    }

    #[test]
    fn a_program_that_says_much_leaves_the_others_free_to_speak() {
        let mut attention = Attention::default();
        for count in 0..100 {
            attention.passes_on(1, &said(&format!("{count} left")), Gaze::Away);
        }
        assert!(attention.passes_on(2, &said("0 left"), Gaze::Away));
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
