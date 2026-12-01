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
        app.init_resource::<PadActive>()
            .add_systems(PreUpdate, gamepad_to_keys.after(InputSystems))
            .add_systems(Update, update_control_hints);
    }
}

/// True while a controller is connected: prompts show pad buttons.
#[derive(Resource, Default)]
pub struct PadActive(pub bool);

/// A plain-text prompt with keyboard and controller wording.
#[derive(Component)]
pub struct ControlHint {
    pub keyboard: String,
    pub pad: String,
}

impl ControlHint {
    pub fn new(keyboard: &str, pad: &str) -> Self {
        Self { keyboard: keyboard.into(), pad: pad.into() }
    }

    pub fn text(&self, pad: bool) -> &str {
        if pad { &self.pad } else { &self.keyboard }
    }
}

fn update_control_hints(pad: Res<PadActive>, mut q: Query<(&ControlHint, &mut Text)>) {
    for (hint, mut text) in &mut q {
        let want = hint.text(pad.0);
        if text.0 != want {
            text.0 = want.to_string();
        }
    }
}

/// Button names for prompts, keyboard vs controller.
pub fn key_name(pad: bool, keyboard: &'static str, controller: &'static str) -> &'static str {
    if pad { controller } else { keyboard }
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
    mut active: ResMut<PadActive>,
) {
    let mut want = [false; 9];
    let any = !gamepads.is_empty();
    if active.0 != any {
        active.0 = any;
    }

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
