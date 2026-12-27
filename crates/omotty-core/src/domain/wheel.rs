//! How far a turn of the wheel scrolls what counts by whole steps.

/// A turn of a wheel or a swipe over a trackpad, positive for up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    /// By the notches of a wheel.
    Notches(f64),
    /// By device pixels, as a trackpad tells it.
    Pixels(f64),
}

/// The part of a step that the turns so far left over, so that slow ones add up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelRemainder(f64);

impl WheelRemainder {
    /// The whole steps `turn` comes to with what was left over, positive for up, where a notch is `per_notch` steps and a step is `step_height` device pixels high.
    ///
    /// What was left over is dropped when the wheel turns the other way.
    pub fn steps(&mut self, turn: Turn, per_notch: f64, step_height: f64) -> i32 {
        let steps = match turn {
            // macOS scales notches by the speed they are turned at, so that a slow one comes as a fraction, and yet it is a notch.
            Turn::Notches(notches) if notches != 0.0 => {
                notches.signum() * notches.abs().max(1.0) * per_notch
            }
            Turn::Notches(_) => 0.0,
            Turn::Pixels(pixels) => pixels / step_height.max(1.0),
        };
        if steps * self.0 < 0.0 {
            self.0 = 0.0;
        }
        let total = self.0 + steps;
        self.0 = total.fract();
        total.trunc() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(turns: &[Turn], per_notch: f64) -> Vec<i32> {
        let mut remainder = WheelRemainder::default();
        turns
            .iter()
            .map(|&turn| remainder.steps(turn, per_notch, 20.0))
            .collect()
    }

    use Turn::{Notches, Pixels};

    #[test]
    fn a_notch_is_as_many_steps_as_asked_for_however_slowly_it_is_turned() {
        assert_eq!(
            steps(&[Notches(1.0), Notches(-2.0), Notches(0.1)], 3.0),
            [3, -6, 3]
        );
    }

    #[test]
    fn a_notch_of_less_than_a_step_adds_up_to_one() {
        assert_eq!(steps(&[Notches(1.0); 4], 0.25), [0, 0, 0, 1]);
    }

    #[test]
    fn a_slow_swipe_adds_up_to_a_step() {
        assert_eq!(steps(&[Pixels(8.0); 5], 3.0), [0, 0, 1, 0, 1]);
        assert_eq!(steps(&[Pixels(-50.0), Pixels(-10.0)], 3.0), [-2, -1]);
    }

    #[test]
    fn turning_back_does_not_have_to_make_up_for_what_was_left_over() {
        assert_eq!(steps(&[Pixels(19.0), Pixels(-20.0)], 3.0), [0, -1]);
    }

    #[test]
    fn no_turn_is_no_step() {
        assert_eq!(steps(&[Notches(0.0), Pixels(0.0)], 3.0), [0, 0]);
    }
}
