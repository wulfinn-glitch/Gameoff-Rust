//! Controller support. Gamepad input is fed into the keyboard input state, so
//! every system (menu, story, combat, double-tap shifts) works unchanged.
//!
//! Sekiro-style layout:
//!   Left stick / D-pad   move (flick twice to shift)
//!   RB / RT              strike           (E)
//!   LB / LT              deflect / guard  (Q)
//!   A or B               shift / confirm  (Space)
//!   R3 or Y              lock on          (Tab)
//!   Start                menu             (Esc)

use bevy::input::InputSystems;
use bevy::prelude::*;

pub struct GamepadPlugin;

impl Plugin for GamepadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, gamepad_to_keys.after(InputSystems));
    }
}

const STICK_DEADZONE: f32 = 0.45;

const MAPPED: [KeyCode; 9] = [
    KeyCode::KeyW,
    KeyCode::KeyA,
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyQ,
    KeyCode::Space,
    KeyCode::Tab,
    KeyCode::Escape,
];

fn gamepad_to_keys(
    gamepads: Query<&Gamepad>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut held: Local<[bool; 9]>,
) {
    let mut want = [false; 9];

    for pad in &gamepads {
        let stick = pad.left_stick();
        let b = |btn: GamepadButton| pad.pressed(btn);

        want[0] |= stick.y > STICK_DEADZONE || b(GamepadButton::DPadUp);
        want[1] |= stick.x < -STICK_DEADZONE || b(GamepadButton::DPadLeft);
        want[2] |= stick.y < -STICK_DEADZONE || b(GamepadButton::DPadDown);
        want[3] |= stick.x > STICK_DEADZONE || b(GamepadButton::DPadRight);
        want[4] |= b(GamepadButton::RightTrigger) || b(GamepadButton::RightTrigger2);
        want[5] |= b(GamepadButton::LeftTrigger) || b(GamepadButton::LeftTrigger2);
        want[6] |= b(GamepadButton::South) || b(GamepadButton::East);
        want[7] |= b(GamepadButton::RightThumb) || b(GamepadButton::North);
        want[8] |= b(GamepadButton::Start);
    }

    for (i, key) in MAPPED.iter().enumerate() {
        if want[i] && !held[i] {
            keys.press(*key);
        } else if !want[i] && held[i] {
            keys.release(*key);
        }
        held[i] = want[i];
    }
}
