//! When what a program reports is worth calling the user for, who may be looking elsewhere.

use std::collections::HashMap;
use std::time::{Duration, Instant};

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

/// How far apart a status and a notification of one session may come and still be about one thing.
const ONE_THING_WITHIN: Duration = Duration::from_secs(2);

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
    /// The notifications of its programs that the user knows of.
    said: Vec<ProgramNotification>,
    /// What was told last, unless the other voice has told of the same thing since.
    unpaired: Option<Telling>,
}

/// Something a program told the user.
#[derive(Debug, Clone, Copy)]
struct Telling {
    voice: Voice,
    at: Instant,
    /// Whether the user was called for it.
    called: bool,
}

/// How a program tells the user something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Voice {
    /// With the status it reports.
    Status,
    /// With a notification of its own.
    Notification,
}

impl Unseen {
    /// Returns whether to call the user for what `voice` tells `at` some time, which on its own is `worth_it` or not.
    ///
    /// It is not when the other voice just called for the same thing.
    // By the time between them, because the daemon tells of the two in either order and nothing in them says that they belong together.
    // Also what calls nobody is kept, because the next thing the other voice tells would otherwise count as the same as something it has nothing to do with.
    fn calls(&mut self, voice: Voice, at: Instant, worth_it: bool) -> bool {
        let near = |told: &Telling| at.saturating_duration_since(told.at) <= ONE_THING_WITHIN;
        match self.unpaired.take().filter(near) {
            Some(told) if told.voice != voice => worth_it && !told.called,
            before => {
                // A program that tells the same twice at once has still called for it.
                let still_called = before.filter(|told| told.called && !worth_it);
                let called = worth_it;
                self.unpaired = still_called.or(Some(Telling { voice, at, called }));
                worth_it
            }
        }
    }

    /// Notes that the program went on, so that a status it reports from now on is not what it sent a notification about before.
    fn go_on(&mut self) {
        self.unpaired
            .take_if(|told| told.voice == Voice::Notification);
    }
}

impl Attention {
    /// Returns what to call the user for, given the `news` a report of `session` brought `at` some time while they looked at `gaze`.
    ///
    /// A session calls again only once the user has seen to it, or for something that claims them more strongly than the last call.
    /// It does not call for what a notification passed on just before told them already.
    // Held back until the user comes rather than for a while, because no pause is right for both a program that flips every second and one that asks twice in a minute.
    pub fn calls(
        &mut self,
        session: u128,
        news: Option<Summary>,
        gaze: Gaze,
        at: Instant,
    ) -> Option<Summary> {
        if gaze == Gaze::Terminal {
            self.see(session);
            return None;
        }
        let ends_or_waits = |news: &Summary| !matches!(news.state, State::Working | State::Idle);
        let Some(news) = news.filter(ends_or_waits) else {
            if let Some(unseen) = self.unseen.get_mut(&session) {
                unseen.go_on();
            }
            return None;
        };
        let unseen = self.unseen.entry(session).or_default();
        // Unless something waits on the user, it does not interrupt what they do in the window, where the dashboard lists it.
        let worth_it = (news.state == State::Blocked || gaze == Gaze::Away)
            && unseen.status.is_none_or(|last| last < news.state);
        if worth_it {
            unseen.status = Some(news.state);
        }
        unseen.calls(Voice::Status, at, worth_it).then_some(news)
    }

    /// Returns whether to raise `said`, which a program in `session` sent `at` some time while the user looked at `gaze`.
    ///
    /// The same words are not passed on again before the user has seen to the session, and different ones only up to a small number.
    /// Neither are words that come with a status the user was called for.
    // Without a state to weigh, it also interrupts what the user does in the window, where nothing else would show it.
    // Not weighed against the status the session holds, because the daemon keeps that of a program that is gone, even one that waited, when others have long taken over the terminal.
    pub fn passes_on(
        &mut self,
        session: u128,
        said: &ProgramNotification,
        gaze: Gaze,
        at: Instant,
    ) -> bool {
        if gaze == Gaze::Terminal {
            self.see(session);
            return false;
        }
        let unseen = self.unseen.entry(session).or_default();
        let worth_it = unseen.said.len() < MOST_SAID && !unseen.said.contains(said);
        if worth_it {
            unseen.said.push(said.clone());
        }
        unseen.calls(Voice::Notification, at, worth_it)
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
                .calls(SESSION, Some(status(state)), gaze, Instant::now())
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
    fn a_program_that_never_called_leaves_nothing_to_remember() {
        let mut attention = Attention::default();
        last_calls(&mut attention, &[State::Working, State::Idle], Gaze::Away);
        attention.calls(SESSION, None, Gaze::Away, Instant::now());
        assert!(attention.unseen.is_empty());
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
        assert_eq!(
            Attention::default().calls(SESSION, None, Gaze::Away, Instant::now()),
            None
        );
    }

    fn said(body: &str) -> ProgramNotification {
        ProgramNotification::read(None, body).unwrap()
    }

    /// Whether `said` is passed on when it is sent now.
    fn passes(
        attention: &mut Attention,
        session: u128,
        said: &ProgramNotification,
        gaze: Gaze,
    ) -> bool {
        attention.passes_on(session, said, gaze, Instant::now())
    }

    #[test]
    fn what_a_program_says_is_passed_on_unless_the_user_looks_at_its_terminal() {
        for (gaze, passed) in [
            (Gaze::Terminal, false),
            (Gaze::Window, true),
            (Gaze::Away, true),
        ] {
            let mut attention = Attention::default();
            let passes = passes(&mut attention, SESSION, &said("done"), gaze);
            assert_eq!(passes, passed, "{gaze:?}");
        }
    }

    #[test]
    fn the_same_words_are_passed_on_again_only_once_the_user_has_seen_to_the_terminal() {
        let mut attention = Attention::default();
        assert!(passes(&mut attention, SESSION, &said("one"), Gaze::Away));
        assert!(passes(&mut attention, SESSION, &said("two"), Gaze::Away));
        assert!(!passes(&mut attention, SESSION, &said("one"), Gaze::Away));
        attention.see(SESSION);
        assert!(passes(&mut attention, SESSION, &said("one"), Gaze::Away));
    }

    #[test]
    fn a_program_that_never_says_the_same_twice_is_cut_off_until_the_user_has_seen_to_it() {
        let mut attention = Attention::default();
        let passed = |attention: &mut Attention| {
            let words = (0..100).map(|count| said(&format!("{count} left")));
            words
                .filter(|said| passes(attention, SESSION, said, Gaze::Away))
                .count()
        };
        assert_eq!(passed(&mut attention), MOST_SAID);
        attention.see(SESSION);
        assert_eq!(passed(&mut attention), MOST_SAID);
    }

    #[test]
    fn what_a_program_says_while_the_user_watches_counts_as_seen_to() {
        let mut attention = Attention::default();
        passes(&mut attention, SESSION, &said("done"), Gaze::Away);
        passes(&mut attention, SESSION, &said("more"), Gaze::Terminal);
        assert!(passes(&mut attention, SESSION, &said("done"), Gaze::Away));
    }

    #[test]
    fn a_program_that_says_much_leaves_the_others_free_to_speak() {
        let mut attention = Attention::default();
        for count in 0..100 {
            passes(
                &mut attention,
                1,
                &said(&format!("{count} left")),
                Gaze::Away,
            );
        }
        assert!(passes(&mut attention, 2, &said("0 left"), Gaze::Away));
    }

    #[test]
    fn one_session_calling_leaves_the_others_free_to_call() {
        let mut attention = Attention::default();
        for session in [1, 2] {
            let news = Some(status(State::Blocked));
            assert_eq!(
                attention.calls(session, news.clone(), Gaze::Away, Instant::now()),
                news
            );
        }
    }

    /// What a program tells the user, one way or the other.
    #[derive(Debug, Clone, Copy)]
    enum Told {
        Status(State),
        Words(&'static str),
    }

    /// How often `told`, each with the seconds it comes after the first, calls a user who looks at `gaze`.
    fn times_called(told: &[(Told, u64)], gaze: Gaze) -> usize {
        let start = Instant::now();
        let mut attention = Attention::default();
        let mut called = 0;
        for &(told, after) in told {
            let at = start + Duration::from_secs(after);
            let calls = match told {
                Told::Status(state) => {
                    let news = Some(status(state));
                    attention.calls(SESSION, news, gaze, at).is_some()
                }
                Told::Words(words) => attention.passes_on(SESSION, &said(words), gaze, at),
            };
            called += usize::from(calls);
        }
        called
    }

    #[test]
    fn a_status_and_a_notification_that_come_together_call_once_in_either_order() {
        for state in [State::Blocked, State::Done, State::Error] {
            let report = Told::Status(state);
            for told in [
                [(report, 0), (Told::Words("look"), 1)],
                [(Told::Words("look"), 0), (report, 1)],
            ] {
                assert_eq!(times_called(&told, Gaze::Away), 1, "{told:?}");
            }
        }
    }

    #[test]
    fn a_notification_calls_when_the_status_it_comes_with_does_not() {
        for state in [State::Done, State::Error, State::Working, State::Idle] {
            let told = [(Told::Status(state), 0), (Told::Words("look"), 0)];
            assert_eq!(times_called(&told, Gaze::Window), 1, "{state:?}");
        }
    }

    #[test]
    fn a_status_an_earlier_program_left_behind_silences_no_later_one() {
        for state in [State::Blocked, State::Done, State::Error, State::Idle] {
            let mut told = vec![(Told::Status(state), 0)];
            let before = times_called(&told, Gaze::Away);
            told.push((Told::Words("later"), 60));
            assert_eq!(times_called(&told, Gaze::Away), before + 1, "{state:?}");
        }
    }

    #[test]
    fn a_notification_right_before_the_program_ends_calls_though_it_waited_until_then() {
        let done = Told::Status(State::Done);
        for (first, second) in [(Told::Words("done"), done), (done, Told::Words("done"))] {
            let told = [(Told::Status(State::Blocked), 0), (first, 60), (second, 60)];
            assert_eq!(times_called(&told, Gaze::Away), 2, "{told:?}");
        }
    }

    #[test]
    fn a_notification_silences_no_status_that_comes_later() {
        let told = [
            (Told::Words("tests passed"), 0),
            (Told::Status(State::Blocked), 60),
        ];
        assert_eq!(times_called(&told, Gaze::Away), 2);
    }

    #[test]
    fn one_call_stands_for_no_more_than_one_of_the_other_kind() {
        let status_first = [
            (Told::Status(State::Done), 0),
            (Told::Words("done"), 0),
            (Told::Words("something else"), 1),
        ];
        assert_eq!(times_called(&status_first, Gaze::Away), 2);
        let words_first = [
            (Told::Words("done"), 0),
            (Told::Status(State::Done), 0),
            (Told::Status(State::Blocked), 1),
        ];
        assert_eq!(times_called(&words_first, Gaze::Away), 2);
    }

    #[test]
    fn a_program_that_comes_to_wait_calls_right_after_a_notification_about_something_else() {
        let words = Told::Words("tests passed");
        for state in [State::Done, State::Error] {
            for told in [[Told::Status(state), words], [words, Told::Status(state)]] {
                let [first, second] = told;
                let told = [(first, 0), (second, 0), (Told::Status(State::Blocked), 1)];
                for gaze in [Gaze::Window, Gaze::Away] {
                    assert_eq!(times_called(&told, gaze), 2, "{told:?} {gaze:?}");
                }
            }
        }
        for state in [State::Working, State::Idle] {
            let told = [
                (words, 0),
                (Told::Status(state), 0),
                (Told::Status(State::Blocked), 1),
            ];
            assert_eq!(times_called(&told, Gaze::Window), 2, "{told:?}");
        }
    }

    #[test]
    fn a_report_that_is_no_news_parts_a_notification_from_the_status_after_it() {
        let mut attention = Attention::default();
        let now = Instant::now();
        assert!(attention.passes_on(SESSION, &said("tests passed"), Gaze::Away, now));
        attention.calls(SESSION, None, Gaze::Away, now);
        assert!(last_calls(&mut attention, &[State::Blocked], Gaze::Away));
    }

    #[test]
    fn a_status_the_user_was_called_for_before_still_belongs_to_the_notification_beside_it() {
        let told = [
            (Told::Status(State::Done), 0),
            (Told::Words("done again"), 60),
            (Told::Status(State::Done), 60),
            (Told::Status(State::Blocked), 61),
        ];
        assert_eq!(times_called(&told, Gaze::Away), 3);
    }

    #[test]
    fn a_program_that_tells_the_same_twice_at_once_calls_once_for_it_and_its_counterpart() {
        let report = Told::Status(State::Blocked);
        let words = Told::Words("may I?");
        for told in [[report, report, words], [words, words, report]] {
            let told = told.map(|told| (told, 0));
            assert_eq!(times_called(&told, Gaze::Away), 1, "{told:?}");
        }
    }

    #[test]
    fn words_held_back_beside_a_status_do_not_call_later_either() {
        let told = [
            (Told::Status(State::Done), 0),
            (Told::Words("done"), 0),
            (Told::Words("done"), 60),
        ];
        assert_eq!(times_called(&told, Gaze::Away), 1);
    }

    #[test]
    fn a_program_that_starts_to_work_and_waits_at_once_calls_once() {
        let told = [
            (Told::Status(State::Working), 0),
            (Told::Words("may I?"), 1),
            (Told::Status(State::Blocked), 1),
        ];
        assert_eq!(times_called(&told, Gaze::Away), 1);
    }
}
