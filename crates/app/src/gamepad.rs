//! Playing with a controller (an Xbox or PlayStation pad, or a Steam Deck's
//! own controls through Steam Input). Upstream has no controller support;
//! this turns a pad's state into the same keys and mouse the game already
//! takes, so every screen works with it and the keybindings still apply.
//!
//! | control | does |
//! |---|---|
//! | left stick | moves the map (`mapMove*`) |
//! | left stick click (held) | place several, move faster (`placeMultiple`) |
//! | right stick | moves the pointer |
//! | right stick click | centers the map on the hub (`centerMap`) |
//! | right / left trigger | zoom in / out, scroll lists |
//! | A / cross | left click; hold to drag (lay belts, pan) |
//! | B / circle | right click (delete, stop placing) |
//! | X / square | rotate (`rotateWhilePlacing`) |
//! | Y / triangle | pick the building under the pointer (`pipette`) |
//! | right bumper | next building (`cycleBuildings`) |
//! | left bumper | next variant (`cycleBuildingVariants`) |
//! | d-pad up | switch layers (`switchLayers`) |
//! | d-pad left / right | upgrades / statistics (`menuOpenShop`, `menuOpenStats`) |
//! | d-pad down | delete the selection (`confirmMassDelete`) |
//! | view / select (held) | area selection (`massSelectStart`) |
//! | menu / start | Escape: pause, back, close |
//!
//! The window reads the pad (with `gilrs`) and passes its state here each
//! frame; [`PadMapper::update`] answers with the inputs to send on.

use crate::input::{Key, MouseButton, bindings};

/// A pad's buttons, by position (south is A on an Xbox pad, cross on a
/// PlayStation one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    Select,
    Start,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

impl Button {
    pub const ALL: [Button; 14] = [
        Button::South,
        Button::East,
        Button::West,
        Button::North,
        Button::LeftBumper,
        Button::RightBumper,
        Button::Select,
        Button::Start,
        Button::LeftStick,
        Button::RightStick,
        Button::DPadUp,
        Button::DPadDown,
        Button::DPadLeft,
        Button::DPadRight,
    ];

    fn index(self) -> usize {
        Button::ALL.iter().position(|&b| b == self).unwrap()
    }
}

/// What a pad reads right now.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PadState {
    /// Each button in [`Button::ALL`] order; see [`PadState::pressed`].
    pub buttons: [bool; 14],
    /// The left stick, x right and y down, each -1 to 1.
    pub left_stick: [f32; 2],
    /// The right stick, x right and y down.
    pub right_stick: [f32; 2],
    /// 0 (released) to 1.
    pub left_trigger: f32,
    pub right_trigger: f32,
}

impl PadState {
    pub fn pressed(&self, button: Button) -> bool {
        self.buttons[button.index()]
    }

    pub fn set(&mut self, button: Button, down: bool) {
        self.buttons[button.index()] = down;
    }

    pub fn with(mut self, button: Button) -> Self {
        self.set(button, true);
        self
    }
}

/// One input for the game, as the keyboard and mouse would send it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    KeyDown(Key),
    KeyUp(Key),
    MouseMove([f32; 2]),
    MouseDown([f32; 2], MouseButton),
    MouseUp([f32; 2], MouseButton),
    /// Wheel movement, browser sign (positive scrolls down, zooms out).
    Wheel(f64),
}

/// Below this a stick counts as centered.
const STICK_DEAD_ZONE: f32 = 0.2;
/// How far the left stick goes before the map moves.
const MOVE_THRESHOLD: f32 = 0.4;
/// The pointer's speed with the right stick all the way over, in pixels a
/// second.
const POINTER_SPEED: f32 = 1100.0;
/// Below this a trigger counts as released.
const TRIGGER_DEAD_ZONE: f32 = 0.1;
/// Wheel steps a second with a trigger all the way down.
const ZOOM_STEPS_A_SECOND: f64 = 9.0;
/// The size of one wheel step (a mouse wheel's line).
const WHEEL_STEP: f64 = 100.0;

fn button_key(button: Button) -> Option<Key> {
    Some(match button {
        Button::West => bindings::rotate_while_placing(),
        Button::North => bindings::pipette(),
        Button::RightBumper => bindings::cycle_buildings(),
        Button::LeftBumper => bindings::cycle_building_variants(),
        Button::DPadUp => bindings::switch_layers(),
        Button::DPadLeft => bindings::menu_open_shop(),
        Button::DPadRight => bindings::menu_open_stats(),
        Button::DPadDown => bindings::confirm_mass_delete(),
        Button::Select => bindings::mass_select_start(),
        Button::Start => Key::Escape,
        Button::LeftStick => bindings::place_multiple(),
        Button::RightStick => bindings::center_map(),
        Button::South | Button::East => return None,
    })
}

fn button_mouse(button: Button) -> Option<MouseButton> {
    match button {
        Button::South => Some(MouseButton::Left),
        Button::East => Some(MouseButton::Right),
        _ => None,
    }
}

/// A stick's push past the dead zone, rescaled to 0..1 and curved so small
/// pushes give fine control.
fn stick(v: [f32; 2]) -> [f32; 2] {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if len <= STICK_DEAD_ZONE {
        return [0.0; 2];
    }
    let push = ((len - STICK_DEAD_ZONE) / (1.0 - STICK_DEAD_ZONE)).min(1.0);
    let scale = push * push / len;
    [v[0] * scale, v[1] * scale]
}

/// Turns pad states into game inputs, frame by frame.
#[derive(Debug, Default)]
pub struct PadMapper {
    last: PadState,
    /// Where the pointer is (`None` until the first update).
    pointer: Option<[f32; 2]>,
    /// The map-moving keys the left stick holds.
    moving: Vec<Key>,
    /// Wheel steps owed to the triggers.
    zoom: f64,
}

impl PadMapper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Where the pad's pointer is.
    pub fn pointer(&self) -> Option<[f32; 2]> {
        self.pointer
    }

    /// The inputs for the pad's new `state`, `dt_ms` after the last one.
    /// `mouse` is where the game's pointer is now (the real mouse may have
    /// moved it), `viewport` the window's size.
    pub fn update(
        &mut self,
        state: &PadState,
        dt_ms: f64,
        viewport: [f32; 2],
        mouse: Option<[f32; 2]>,
    ) -> Vec<Input> {
        let mut out = Vec::new();
        let dt = (dt_ms.clamp(0.0, 100.0) / 1000.0) as f32;

        // The pointer starts where the mouse is, and follows it when it moves.
        let center = [viewport[0] / 2.0, viewport[1] / 2.0];
        let mut pointer = mouse.or(self.pointer).unwrap_or(center);
        let push = stick(state.right_stick);
        if push != [0.0; 2] {
            pointer = [
                (pointer[0] + push[0] * POINTER_SPEED * dt).clamp(0.0, viewport[0] - 1.0),
                (pointer[1] + push[1] * POINTER_SPEED * dt).clamp(0.0, viewport[1] - 1.0),
            ];
            out.push(Input::MouseMove(pointer));
        }
        self.pointer = Some(pointer);

        // Buttons, on their edges.
        for button in Button::ALL {
            let (was, is) = (self.last.pressed(button), state.pressed(button));
            if was == is {
                continue;
            }
            if let Some(mouse_button) = button_mouse(button) {
                out.push(if is {
                    Input::MouseDown(pointer, mouse_button)
                } else {
                    Input::MouseUp(pointer, mouse_button)
                });
            } else if let Some(key) = button_key(button) {
                out.push(if is {
                    Input::KeyDown(key)
                } else {
                    Input::KeyUp(key)
                });
            }
        }

        // The left stick holds the map-moving keys.
        let [x, y] = state.left_stick;
        let want: Vec<Key> = [
            (y < -MOVE_THRESHOLD, bindings::map_move_up()),
            (y > MOVE_THRESHOLD, bindings::map_move_down()),
            (x < -MOVE_THRESHOLD, bindings::map_move_left()),
            (x > MOVE_THRESHOLD, bindings::map_move_right()),
        ]
        .into_iter()
        .filter_map(|(on, key)| on.then_some(key))
        .collect();
        for &key in &self.moving {
            if !want.contains(&key) {
                out.push(Input::KeyUp(key));
            }
        }
        for &key in &want {
            if !self.moving.contains(&key) {
                out.push(Input::KeyDown(key));
            }
        }
        self.moving = want;

        // The triggers turn the wheel: right zooms in, left out.
        let pull = |t: f32| {
            if t > TRIGGER_DEAD_ZONE {
                f64::from((t - TRIGGER_DEAD_ZONE) / (1.0 - TRIGGER_DEAD_ZONE))
            } else {
                0.0
            }
        };
        let net = pull(state.right_trigger) - pull(state.left_trigger);
        if net == 0.0 {
            self.zoom = 0.0;
        } else {
            // The first step comes as soon as a trigger is pulled.
            if self.zoom == 0.0 {
                self.zoom = net.signum();
            } else {
                self.zoom += net * ZOOM_STEPS_A_SECOND * f64::from(dt);
            }
            while self.zoom.abs() >= 1.0 {
                let step = self.zoom.signum();
                out.push(Input::Wheel(-step * WHEEL_STEP));
                self.zoom -= step;
                if self.zoom == 0.0 {
                    // Keep "pulled" distinct from "released".
                    self.zoom = step * f64::EPSILON;
                }
            }
        }

        self.last = *state;
        out
    }

    /// The pad went away: let go of everything it held.
    pub fn release_all(&mut self) -> Vec<Input> {
        let pointer = self.pointer;
        let mut out = self.update(&PadState::default(), 0.0, [f32::MAX; 2], pointer);
        out.retain(|i| !matches!(i, Input::MouseMove(_)));
        out
    }
}

/// Something that takes keys and mouse: the whole app ([`Shell`]) or one
/// game ([`Game`]).
///
/// [`Shell`]: crate::shell::Shell
/// [`Game`]: crate::game::Game
pub trait TakesInput {
    fn key_down(&mut self, key: Key);
    fn key_up(&mut self, key: Key);
    fn mouse_move(&mut self, pos: [f32; 2]);
    fn mouse_down(&mut self, pos: [f32; 2], button: MouseButton);
    fn mouse_up(&mut self, pos: [f32; 2], button: MouseButton);
    fn wheel(&mut self, delta_y: f64);
}

macro_rules! takes_input {
    ($t:ty) => {
        impl TakesInput for $t {
            fn key_down(&mut self, key: Key) {
                <$t>::key_down(self, key)
            }
            fn key_up(&mut self, key: Key) {
                <$t>::key_up(self, key)
            }
            fn mouse_move(&mut self, pos: [f32; 2]) {
                <$t>::mouse_move(self, pos)
            }
            fn mouse_down(&mut self, pos: [f32; 2], button: MouseButton) {
                <$t>::mouse_down(self, pos, button)
            }
            fn mouse_up(&mut self, pos: [f32; 2], button: MouseButton) {
                <$t>::mouse_up(self, pos, button)
            }
            fn wheel(&mut self, delta_y: f64) {
                <$t>::wheel(self, delta_y)
            }
        }
    };
}

takes_input!(crate::shell::Shell);
takes_input!(crate::game::Game);

impl Input {
    /// Sends this input on, as the keyboard or mouse would. A press or
    /// click moves the pointer there first, as a real mouse is always
    /// where it clicks.
    pub fn send(self, to: &mut impl TakesInput) {
        match self {
            Input::KeyDown(key) => to.key_down(key),
            Input::KeyUp(key) => to.key_up(key),
            Input::MouseMove(pos) => to.mouse_move(pos),
            Input::MouseDown(pos, button) => {
                to.mouse_move(pos);
                to.mouse_down(pos, button);
            }
            Input::MouseUp(pos, button) => to.mouse_up(pos, button),
            Input::Wheel(delta) => to.wheel(delta),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: [f32; 2] = [1280.0, 720.0];

    #[test]
    fn a_press_and_release_of_a_is_a_click_where_the_pointer_is() {
        let mut pad = PadMapper::new();
        let down = PadState::default().with(Button::South);
        let out = pad.update(&down, 16.0, VIEW, Some([100.0, 200.0]));
        assert_eq!(
            out,
            vec![Input::MouseDown([100.0, 200.0], MouseButton::Left)]
        );
        assert!(pad.update(&down, 16.0, VIEW, None).is_empty());
        let out = pad.update(&PadState::default(), 16.0, VIEW, None);
        assert_eq!(out, vec![Input::MouseUp([100.0, 200.0], MouseButton::Left)]);
    }

    #[test]
    fn the_right_stick_moves_the_pointer_and_stays_on_screen() {
        let mut pad = PadMapper::new();
        let mut s = PadState {
            right_stick: [1.0, 0.0],
            ..PadState::default()
        };
        let out = pad.update(&s, 100.0, VIEW, None);
        let Input::MouseMove(p) = out[0] else {
            panic!("{out:?}")
        };
        assert!((p[0] - (640.0 + POINTER_SPEED * 0.1)).abs() < 0.01, "{p:?}");
        assert_eq!(p[1], 360.0);
        for _ in 0..50 {
            pad.update(&s, 100.0, VIEW, None);
        }
        assert_eq!(pad.pointer(), Some([1279.0, 360.0]));
        // A small push moves it slowly, a resting stick not at all.
        s.right_stick = [0.0, 0.1];
        assert!(pad.update(&s, 100.0, VIEW, None).is_empty());
        s.right_stick = [0.0, -0.4];
        let out = pad.update(&s, 100.0, VIEW, None);
        let Input::MouseMove(q) = out[0] else {
            panic!("{out:?}")
        };
        assert!(q[1] < 360.0 && q[1] > 350.0, "{q:?}");
    }

    #[test]
    fn the_left_stick_holds_the_map_keys_until_it_comes_back() {
        let mut pad = PadMapper::new();
        let s = PadState {
            left_stick: [0.9, -0.9],
            ..PadState::default()
        };
        let out = pad.update(&s, 16.0, VIEW, None);
        assert_eq!(
            out,
            vec![
                Input::KeyDown(bindings::map_move_up()),
                Input::KeyDown(bindings::map_move_right())
            ]
        );
        assert!(pad.update(&s, 16.0, VIEW, None).is_empty());
        let s = PadState {
            left_stick: [0.9, 0.0],
            ..PadState::default()
        };
        assert_eq!(
            pad.update(&s, 16.0, VIEW, None),
            vec![Input::KeyUp(bindings::map_move_up())]
        );
        assert_eq!(
            pad.release_all(),
            vec![Input::KeyUp(bindings::map_move_right())]
        );
    }

    #[test]
    fn the_triggers_zoom_a_step_at_once_then_steadily() {
        let mut pad = PadMapper::new();
        let s = PadState {
            right_trigger: 1.0,
            ..PadState::default()
        };
        assert_eq!(
            pad.update(&s, 16.0, VIEW, None),
            vec![Input::Wheel(-WHEEL_STEP)]
        );
        let steps: usize = (0..60)
            .map(|_| pad.update(&s, 1000.0 / 60.0, VIEW, None).len())
            .sum();
        assert!((8..=9).contains(&steps), "{steps} steps in a second");
        pad.update(&PadState::default(), 16.0, VIEW, None);
        let s = PadState {
            left_trigger: 0.5,
            ..PadState::default()
        };
        assert_eq!(
            pad.update(&s, 16.0, VIEW, None),
            vec![Input::Wheel(WHEEL_STEP)]
        );
    }

    #[test]
    fn the_other_buttons_press_their_bindings() {
        let mut pad = PadMapper::new();
        let s = PadState::default()
            .with(Button::West)
            .with(Button::Start)
            .with(Button::East);
        let out = pad.update(&s, 16.0, VIEW, Some([5.0, 5.0]));
        assert_eq!(
            out,
            vec![
                Input::MouseDown([5.0, 5.0], MouseButton::Right),
                Input::KeyDown(bindings::rotate_while_placing()),
                Input::KeyDown(Key::Escape),
            ]
        );
        let out = pad.release_all();
        assert_eq!(out.len(), 3, "{out:?}");
    }
}
