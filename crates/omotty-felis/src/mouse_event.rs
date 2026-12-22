//! Turns the app's view of the mouse into the event the daemon encodes for a session's PTY.

use felis_protocol::messages::{
    InputMods, MouseAction as WireAction, MouseButton as WireButton, MouseEvent,
};
use omotty_core::domain::mouse_report::{MouseAction, MouseReport};
use omotty_core::domain::pointer::PointerButton;
use omotty_core::domain::strip_keys::Modifiers;

/// The mouse event `report` stands for.
pub(crate) fn mouse_event(report: MouseReport) -> MouseEvent {
    let (button, action) = match report.action {
        MouseAction::Press(button) => (Some(wire_button(button)), WireAction::Press),
        MouseAction::Release(button) => (Some(wire_button(button)), WireAction::Release),
        MouseAction::Move { held: Some(button) } => (Some(wire_button(button)), WireAction::Drag),
        MouseAction::Move { held: None } => (None, WireAction::Motion),
        MouseAction::WheelUp => (Some(WireButton::WheelUp), WireAction::Press),
        MouseAction::WheelDown => (Some(WireButton::WheelDown), WireAction::Press),
    };
    MouseEvent {
        button,
        action,
        mods: input_mods(report.modifiers),
        x: from_one(report.cell.col),
        y: from_one(report.cell.row),
        px: from_one(report.pixel.x as usize),
        py: from_one(report.pixel.y as usize),
    }
}

fn wire_button(button: PointerButton) -> WireButton {
    match button {
        PointerButton::Left => WireButton::Left,
        PointerButton::Middle => WireButton::Middle,
        PointerButton::Right => WireButton::Right,
    }
}

/// `index`, counted from 0, as the wire counts, from 1.
fn from_one(index: usize) -> u16 {
    u16::try_from(index.saturating_add(1)).unwrap_or(u16::MAX)
}

fn input_mods(modifiers: Modifiers) -> InputMods {
    let mut mods = InputMods::empty();
    mods.set(InputMods::SHIFT, modifiers.shift);
    mods.set(InputMods::ALT, modifiers.alt);
    mods.set(InputMods::CTRL, modifiers.control);
    mods
}

#[cfg(test)]
mod tests {
    use super::*;
    use omotty_core::domain::geometry::Point;
    use omotty_core::domain::screen_text::Position;

    fn report(action: MouseAction) -> MouseReport {
        MouseReport {
            action,
            modifiers: Modifiers::default(),
            cell: Position { row: 2, col: 4 },
            pixel: Point { x: 33.7, y: 40.2 },
        }
    }

    #[test]
    fn cells_and_pixels_are_counted_from_one() {
        let event = mouse_event(report(MouseAction::WheelUp));
        assert_eq!((event.x, event.y), (5, 3));
        assert_eq!((event.px, event.py), (34, 41));
    }

    #[test]
    fn a_pixel_left_of_the_cells_is_the_first_one_and_one_too_far_the_last_there_is() {
        let event = mouse_event(MouseReport {
            pixel: Point { x: -3.0, y: 1e9 },
            ..report(MouseAction::WheelUp)
        });
        assert_eq!((event.px, event.py), (1, u16::MAX));
    }

    #[test]
    fn a_turn_of_the_wheel_is_the_press_of_a_button_of_its_own() {
        for (action, button) in [
            (MouseAction::WheelUp, WireButton::WheelUp),
            (MouseAction::WheelDown, WireButton::WheelDown),
        ] {
            let event = mouse_event(report(action));
            assert_eq!(event.button, Some(button));
            assert_eq!(event.action, WireAction::Press);
        }
    }

    #[test]
    fn a_move_is_a_drag_of_the_button_held_and_plain_motion_without_one() {
        let sent = |action| {
            let event = mouse_event(report(action));
            (event.button, event.action)
        };
        let right = PointerButton::Right;
        assert_eq!(
            sent(MouseAction::Press(right)),
            (Some(WireButton::Right), WireAction::Press)
        );
        assert_eq!(
            sent(MouseAction::Move { held: Some(right) }),
            (Some(WireButton::Right), WireAction::Drag)
        );
        assert_eq!(
            sent(MouseAction::Release(right)),
            (Some(WireButton::Right), WireAction::Release)
        );
        assert_eq!(
            sent(MouseAction::Move { held: None }),
            (None, WireAction::Motion)
        );
    }

    #[test]
    fn the_modifiers_a_program_can_hear_of_are_kept() {
        let event = mouse_event(MouseReport {
            modifiers: Modifiers {
                control: true,
                alt: true,
                shift: true,
                platform: true,
                function: false,
            },
            ..report(MouseAction::WheelUp)
        });
        assert_eq!(event.mods, InputMods::all());
    }
}
