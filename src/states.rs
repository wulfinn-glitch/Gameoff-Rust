use bevy::prelude::*;

/// Top-level flow: story intro -> main menu -> the fight.
#[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameState {
    #[default]
    Story,
    Menu,
    Playing,
}

/// Esc during a fight drops back to the menu.
pub fn back_to_menu(keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<GameState>>) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(GameState::Menu);
    }
}
