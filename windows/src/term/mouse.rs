//! Mouse reports for programs that take the mouse (vim, htop, lazygit), and wheel movement as lines.

use alacritty_terminal::term::TermMode;
use eframe::egui::{self, PointerButton};

const WHEEL_UP: u8 = 64;
const WHEEL_DOWN: u8 = 65;
const MOTION: u8 = 32;
/// With `MOTION`, moving with no button held; in the old encoding, a release.
const NO_BUTTON: u8 = 3;
const BUTTONS: [(PointerButton, u8); 3] = [(PointerButton::Primary, 0), (PointerButton::Middle, 1), (PointerButton::Secondary, 2)];

/// What a view remembers between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    /// The button a program was told is down, so it also hears of its release outside the view.
    held: Option<u8>,
    cell: Option<(usize, usize)>,
    /// Movement of less than a line: touchpads scroll in small steps.
    rest: f32,
}

impl Pointer {
    /// The program that took the mouse is gone.
    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// Whole lines scrolled so far, up being positive.
    pub fn lines(&mut self, delta: f32, line_height: f32) -> i32 {
        if delta != 0.0 && self.rest * delta < 0.0 {
            self.rest = 0.0;
        }
        self.rest += delta / line_height;
        let whole = self.rest.trunc();
        self.rest -= whole;
        whole as i32
    }
}

/// One report in the encoding the program asked for; None when it can't be told that.
fn encode(mode: TermMode, button: u8, held: egui::Modifiers, (line, col): (usize, usize), pressed: bool) -> Option<Vec<u8>> {
    let keys = 4 * u8::from(held.shift) + 8 * u8::from(held.alt) + 16 * u8::from(held.ctrl);
    if mode.contains(TermMode::SGR_MOUSE) {
        return Some(format!("\x1b[<{};{};{}{}", button + keys, col + 1, line + 1, if pressed { 'M' } else { 'm' }).into_bytes());
    }
    let button = if pressed { button } else { NO_BUTTON };
    (line < 223 && col < 223).then(|| vec![0x1b, b'[', b'M', 32 + button + keys, 33 + col as u8, 33 + line as u8])
}

/// This frame's reports. `at` is the cell under the pointer, clamped to the view; `inside`
/// whether the pointer is over it.
pub fn reports(input: &egui::InputState, mode: TermMode, at: (usize, usize), inside: bool, line_height: f32, state: &mut Pointer) -> Vec<u8> {
    let mut out = Vec::new();
    let mut report = |button, pressed| out.extend(encode(mode, button, input.modifiers, at, pressed).unwrap_or_default());
    let moved = state.cell.is_some_and(|last| last != at);
    state.cell = Some(at);
    if moved {
        match state.held {
            Some(button) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => report(button + MOTION, true),
            None if inside && mode.contains(TermMode::MOUSE_MOTION) => report(NO_BUTTON + MOTION, true),
            _ => {}
        }
    }
    for (button, code) in BUTTONS {
        if inside && state.held.is_none() && input.pointer.button_pressed(button) {
            state.held = Some(code);
            report(code, true);
        }
        if state.held == Some(code) && input.pointer.button_released(button) {
            state.held = None;
            report(code, false);
        }
    }
    if inside {
        let lines = state.lines(input.raw_scroll_delta.y, line_height);
        for _ in 0..lines.unsigned_abs() {
            report(if lines > 0 { WHEEL_UP } else { WHEEL_DOWN }, true);
        }
    }
    out
}

/// Whether a program is waiting to hear of a button's release.
pub fn is_held(state: &Pointer) -> bool {
    state.held.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, Pos2, RawInput};

    fn frame(ctx: &egui::Context, events: Vec<Event>, modifiers: Modifiers) {
        let _ = ctx.run(RawInput { events, modifiers, ..Default::default() }, |_| {});
    }

    fn button(button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos: Pos2::ZERO, button, pressed, modifiers: Modifiers::NONE }
    }

    #[test]
    fn a_drag_is_pressed_moved_and_released_even_outside() {
        let (ctx, mut state) = (egui::Context::default(), Pointer::default());
        let mode = TermMode::SGR_MOUSE | TermMode::MOUSE_DRAG;
        let mut step = |events, at, inside| {
            frame(&ctx, events, Modifiers::NONE);
            String::from_utf8(ctx.input(|i| reports(i, mode, at, inside, 16.0, &mut state))).unwrap()
        };
        assert_eq!(step(vec![Event::PointerMoved(Pos2::ZERO)], (0, 0), true), "");
        assert_eq!(step(vec![], (0, 4), true), "", "no button, and it didn't ask for all movement");
        assert_eq!(step(vec![button(PointerButton::Primary, true)], (2, 4), true), "\x1b[<0;5;3M");
        assert_eq!(step(vec![], (2, 6), true), "\x1b[<32;7;3M");
        assert_eq!(step(vec![button(PointerButton::Primary, false)], (2, 6), false), "\x1b[<0;7;3m");
        assert_eq!(step(vec![button(PointerButton::Secondary, true)], (2, 6), true), "\x1b[<2;7;3M");
    }

    #[test]
    fn keys_and_the_old_encoding() {
        let ctrl = Modifiers { ctrl: true, ..Modifiers::NONE };
        assert_eq!(encode(TermMode::SGR_MOUSE, 0, ctrl, (0, 0), true).unwrap(), b"\x1b[<16;1;1M");
        assert_eq!(encode(TermMode::empty(), 2, Modifiers::NONE, (1, 2), false).unwrap(), [0x1b, b'[', b'M', 35, 35, 34]);
        assert_eq!(encode(TermMode::empty(), 0, Modifiers::NONE, (0, 300), true), None);
    }

    #[test]
    fn small_touchpad_steps_add_up() {
        let mut state = Pointer::default();
        let lines: i32 = (0..8).map(|_| state.lines(4.0, 16.0)).sum();
        assert_eq!(lines, 2);
        state.lines(12.0, 16.0);
        assert_eq!(state.lines(-16.0, 16.0), -1, "turning back starts over");
    }
}
