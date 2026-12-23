//! Xbox-style controllers (ADR-0018). A thread reads the first connected one and hands button presses to
//! [`crate::tv`]; only [`read`] knows XInput, so another system needs just its own `read`.
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u32)]
pub enum Button {
    Up = 1,
    Down = 1 << 1,
    Left = 1 << 2,
    Right = 1 << 3,
    A = 1 << 4,
    B = 1 << 5,
    X = 1 << 6,
    Y = 1 << 7,
    /// Shoulder buttons and triggers.
    Lb = 1 << 8,
    Rb = 1 << 9,
    Lt = 1 << 10,
    Rt = 1 << 11,
    Menu = 1 << 12,
    View = 1 << 13,
}

const ALL: [Button; 14] = [
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::A,
    Button::B,
    Button::X,
    Button::Y,
    Button::Lb,
    Button::Rb,
    Button::Lt,
    Button::Rt,
    Button::Menu,
    Button::View,
];
/// Held down, these go on: the four directions.
const REPEATS: u32 = 0b1111;
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(110);

/// Turns "which buttons are down" into presses.
#[derive(Default)]
struct Presses {
    held: u32,
    next: Option<Instant>,
}

impl Presses {
    fn update(&mut self, down: u32, now: Instant) -> Vec<Button> {
        let mut fire = down & !self.held;
        if down & REPEATS != self.held & REPEATS {
            self.next = (down & REPEATS != 0).then(|| now + REPEAT_AFTER);
        } else if self.next.is_some_and(|t| now >= t) {
            fire |= down & REPEATS;
            self.next = Some(now + REPEAT_EVERY);
        }
        self.held = down;
        ALL.into_iter().filter(|b| fire & *b as u32 != 0).collect()
    }
}

/// The left stick as one direction (the stronger axis), with a wide rest zone so a worn stick does not wander.
fn stick(x: i16, y: i16) -> u32 {
    const REST: i32 = 16_000;
    let (x, y) = (i32::from(x), i32::from(y));
    if x.abs().max(y.abs()) < REST {
        0
    } else if x.abs() > y.abs() {
        if x > 0 {
            Button::Right as u32
        } else {
            Button::Left as u32
        }
    } else if y > 0 {
        Button::Up as u32
    } else {
        Button::Down as u32
    }
}

/// The buttons down on controller `slot`, or `None` when none is connected there.
fn read(slot: u32) -> Option<u32> {
    use windows::Win32::UI::Input::XboxController as xi;
    let mut state = xi::XINPUT_STATE::default();
    // SAFETY: writes one XINPUT_STATE into our own variable.
    if unsafe { xi::XInputGetState(slot, &mut state) } != 0 {
        return None;
    }
    let g = state.Gamepad;
    let mut down = stick(g.sThumbLX, g.sThumbLY);
    for (flag, button) in [
        (xi::XINPUT_GAMEPAD_DPAD_UP, Button::Up),
        (xi::XINPUT_GAMEPAD_DPAD_DOWN, Button::Down),
        (xi::XINPUT_GAMEPAD_DPAD_LEFT, Button::Left),
        (xi::XINPUT_GAMEPAD_DPAD_RIGHT, Button::Right),
        (xi::XINPUT_GAMEPAD_A, Button::A),
        (xi::XINPUT_GAMEPAD_B, Button::B),
        (xi::XINPUT_GAMEPAD_X, Button::X),
        (xi::XINPUT_GAMEPAD_Y, Button::Y),
        (xi::XINPUT_GAMEPAD_LEFT_SHOULDER, Button::Lb),
        (xi::XINPUT_GAMEPAD_RIGHT_SHOULDER, Button::Rb),
        (xi::XINPUT_GAMEPAD_START, Button::Menu),
        (xi::XINPUT_GAMEPAD_BACK, Button::View),
    ] {
        if g.wButtons.0 & flag.0 != 0 {
            down |= button as u32;
        }
    }
    for (pulled, button) in [(g.bLeftTrigger, Button::Lt), (g.bRightTrigger, Button::Rt)] {
        if pulled > 100 {
            down |= button as u32;
        }
    }
    Some(down)
}

/// Start reading, for the life of the process.
pub fn start() {
    std::thread::spawn(|| {
        let mut slot = None;
        let mut presses = Presses::default();
        loop {
            // Another program's controller input is not ours.
            let front = crate::window::in_front();
            let state = slot.and_then(|s| Some((s, read(s)?)));
            let Some((_, down)) = state else {
                // Asking for a missing controller is slow, so look only now and then.
                slot = if front {
                    (0..4).find(|s| read(*s).is_some())
                } else {
                    None
                };
                presses = Presses {
                    held: u32::MAX,
                    next: None,
                };
                if slot.is_none() {
                    std::thread::sleep(Duration::from_secs(2));
                }
                continue;
            };
            if front {
                for button in presses.update(down, Instant::now()) {
                    let _ = slint::invoke_from_event_loop(move || crate::tv::pressed(button));
                }
                std::thread::sleep(Duration::from_millis(12));
            } else {
                // A button held while coming back does not count as a new press.
                presses = Presses {
                    held: u32::MAX,
                    next: None,
                };
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_fire_once_and_directions_repeat() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let (a, right) = (Button::A as u32, Button::Right as u32);
        let mut p = Presses::default();
        assert_eq!(p.update(a, ms(0)), [Button::A]);
        assert!(p.update(a, ms(2000)).is_empty(), "A does not repeat");
        assert_eq!(p.update(right, ms(2010)), [Button::Right]);
        assert!(p.update(right, ms(2300)).is_empty());
        assert_eq!(p.update(right, ms(2420)), [Button::Right]);
        assert!(p.update(right, ms(2450)).is_empty());
        assert_eq!(p.update(right, ms(2540)), [Button::Right]);
        assert!(p.update(0, ms(2550)).is_empty());
        assert_eq!(stick(9000, 0), 0, "a stick near its middle rests");
        assert_eq!(stick(20_000, -31_000), Button::Down as u32);
        assert_eq!(stick(-31_000, 20_000), Button::Left as u32);
    }

    #[test]
    fn a_button_held_from_before_is_not_a_press() {
        let mut p = Presses {
            held: u32::MAX,
            next: None,
        };
        let t = Instant::now();
        assert!(p.update(Button::A as u32, t).is_empty());
        assert!(p.update(0, t).is_empty());
        assert_eq!(p.update(Button::A as u32, t), [Button::A]);
    }
}
