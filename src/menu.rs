//! Main menu: just Play and Quit. Mouse or keyboard (W/S or arrows + Enter/Space).

use bevy::prelude::*;
use bevy_pretty_text::prelude::*;

use crate::fonts::GameFonts;
use crate::states::GameState;
use crate::audio::{Sfx, SfxQueue};

pub const GAME_TITLE: &str = "SHIFTLING";

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum MenuButton {
    Play,
    Quit,
}

#[derive(Resource, Default)]
pub struct MenuSelection(usize);

const BUTTONS: [MenuButton; 2] = [MenuButton::Play, MenuButton::Quit];

const IDLE: Color = Color::srgba(1.0, 1.0, 1.0, 0.35);
const HOT: Color = Color::srgb(1.0, 0.83, 0.5);

pub fn enter_menu(mut commands: Commands, fonts: Res<GameFonts>) {
    commands.insert_resource(MenuSelection::default());

    let root = commands
        .spawn((
            DespawnOnExit(GameState::Menu),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(14.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        ))
        .id();

    let title = format!("[{GAME_TITLE}](wave(0.6, 0.6), yellow)");
    if let Ok(text) = PrettyParser::bundle(&title) {
        commands.spawn((
            text,
            TextFont::from_font_size(60.0).with_font(fonts.title.clone()),
            Node {
                margin: UiRect::bottom(Val::Px(4.0)),
                ..default()
            },
            ChildOf(root),
        ));
    }
    commands.spawn((
        Text::new("DEFLECT  |  SHIFT  |  STRIKE"),
        TextFont::from_font_size(16.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.45)),
        Node {
            margin: UiRect::bottom(Val::Px(48.0)),
            ..default()
        },
        ChildOf(root),
    ));

    for (button, label) in [(MenuButton::Play, "PLAY"), (MenuButton::Quit, "QUIT")] {
        commands.spawn((
            button,
            Button,
            Node {
                width: Val::Px(220.0),
                height: Val::Px(52.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BorderColor::all(IDLE),
            BackgroundColor(Color::NONE),
            UiTransform::default(),
            ChildOf(root),
            children![(
                Text::new(label),
                TextFont::from_font_size(24.0).with_font(fonts.bold.clone()),
                TextColor(IDLE),
            )],
        ));
    }

    commands.spawn((
        Text::new(""),
        crate::gamepad::ControlHint::new("W/S to choose   |   ENTER to confirm", "STICK to choose   |   A to confirm"),
        TextFont::from_font_size(12.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.3)),
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(24.0),
            ..default()
        },
        ChildOf(root),
    ));
}

pub fn menu_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut selection: ResMut<MenuSelection>,
    interactions: Query<(&Interaction, &MenuButton), Changed<Interaction>>,
    mut next: ResMut<NextState<GameState>>,
    mut exit: MessageWriter<AppExit>,
    mut sfx: ResMut<SfxQueue>,
) {
    let before = selection.0;
    let mut confirm = false;

    for (interaction, button) in &interactions {
        let idx = BUTTONS.iter().position(|b| b == button).unwrap_or(0);
        match interaction {
            Interaction::Hovered => selection.0 = idx,
            Interaction::Pressed => {
                selection.0 = idx;
                confirm = true;
            }
            Interaction::None => {}
        }
    }

    if keys.any_just_pressed([KeyCode::KeyW, KeyCode::ArrowUp]) {
        selection.0 = (selection.0 + BUTTONS.len() - 1) % BUTTONS.len();
    }
    if keys.any_just_pressed([KeyCode::KeyS, KeyCode::ArrowDown]) {
        selection.0 = (selection.0 + 1) % BUTTONS.len();
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::Space, KeyCode::KeyE]) {
        confirm = true;
    }

    if selection.0 != before {
        sfx.play(Sfx::Blip);
    }
    if confirm {
        sfx.play(Sfx::Select);
        match BUTTONS[selection.0] {
            MenuButton::Play => next.set(GameState::Playing),
            MenuButton::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
}

/// Selected button grows and lights up; the rest ease back.
pub fn animate_menu(
    time: Res<Time<Real>>,
    selection: Res<MenuSelection>,
    mut buttons: Query<(&MenuButton, &mut UiTransform, &mut BorderColor, &mut BackgroundColor, &Children)>,
    mut texts: Query<&mut TextColor>,
) {
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    for (button, mut tf, mut border, mut bg, children) in &mut buttons {
        let selected = BUTTONS[selection.0] == *button;
        let target = if selected { 1.08 + 0.02 * (t * 5.0).sin() } else { 1.0 };
        let s = tf.scale.x + (target - tf.scale.x) * (1.0 - (-14.0 * dt).exp());
        tf.scale = Vec2::splat(s);

        let color = if selected { HOT } else { IDLE };
        *border = BorderColor::all(color);
        bg.0 = if selected { HOT.with_alpha(0.12) } else { Color::NONE };
        for child in children.iter() {
            if let Ok(mut tc) = texts.get_mut(child) {
                tc.0 = color;
            }
        }
    }
}
