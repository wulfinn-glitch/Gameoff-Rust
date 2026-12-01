pub mod player;
pub mod enemy;
pub mod helpers;
pub mod config;
pub mod bullet;
pub mod health;
pub mod states;
pub mod uibar;
pub mod posture;
pub mod grid;
pub mod slash;
pub mod juice;
pub mod lockon_ui;
pub mod fx;
pub mod story;
pub mod menu;
pub mod fonts;
pub mod audio;
pub mod jelly;
pub mod gamepad;

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;
use bevy_rapier2d::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{PowerPreference, WgpuSettings};
use bevy::sprite_render::Material2dPlugin;
use bevy::window::{PresentMode, WindowMode, WindowResolution};

use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};
use bevy_pretty_text::prelude::*;
use player::*;
use crate::bullet::*;
use crate::enemy::*;
use crate::player::{player_death, spawn_dash_ghosts, fade_ghosts};
use crate::config::{sync_rapier_debug, DebugMode, toggle_debug_mode};
use crate::grid::{spawn_grid, GridFx, GridMaterial, update_grid};
use crate::health::{monitor_health, Health};
use crate::helpers::{setup_fps_counter, show_fps, DoublePressTracker};
use crate::posture::{recover_posture, Posture};
use crate::slash::{animate_shockwaves, animate_slashes, animate_sparks, setup_slash_assets};
use crate::juice::{apply_camera_shake, apply_hitstop, CombatFeel};
use crate::fx::{
    advance_hue, apply_background, fx_debug_menu, toggle_fx_menu, FxPalette,
};
use crate::lockon_ui::{setup_lock_ui, tint_reticle, update_lock_reticle, LockUi};
use crate::uibar::update_stat_bar;
use crate::juice::animate_squash;
use crate::menu::{animate_menu, enter_menu, menu_input, GAME_TITLE};
use crate::states::{back_to_menu, GameState};
use crate::story::{advance_story, enter_story};

fn main() {
    let mut app = App::new();
    app.add_plugins(DefaultPlugins
        .set(WindowPlugin {
            primary_window: Some(Window {
                title: GAME_TITLE.into(),
                resolution: WindowResolution::new(800, 800),
                mode: WindowMode::Windowed,
                present_mode: PresentMode::AutoVsync,
                resizable: false,
                // Web build: fill the itch.io canvas.
                fit_canvas_to_parent: true,
                ..default()
            }),
            ..default()
        }).set(RenderPlugin {
            render_creation: WgpuSettings{
                power_preference: PowerPreference::HighPerformance,
                ..default()
            }.into(),
            ..default()
        }) );
    fonts::install_fonts(&mut app);
    app
        .add_plugins(FrameTimeDiagnosticsPlugin::default()) // <--- Required for FPS data
        .add_plugins(RapierPhysicsPlugin::<NoUserData>::pixels_per_meter(100.0))
        .add_plugins(RapierDebugRenderPlugin::default().disabled())
        .add_plugins(EguiPlugin::default())
        .add_plugins(PrettyTextPlugin)
        .add_plugins(gamepad::GamepadPlugin)
        .add_plugins(Material2dPlugin::<GridMaterial>::default())

        // Resources
        .insert_resource(ClearColor(Color::srgb(0.08, 0.08, 0.12)))
        .insert_resource(DoublePressTracker::default())
        .insert_resource(DebugMode(false))

        .init_resource::<GridFx>()
        .init_resource::<CombatFeel>()
        .init_resource::<LockUi>()
        .init_resource::<FxPalette>()
        .init_resource::<Waves>()
        .init_resource::<audio::SfxQueue>()
        .init_resource::<player::DeflectStreak>()

        .init_state::<GameState>()

        // Always-on: camera, background, effects, debug toggles
        .add_systems(Startup, (setup_camera, audio::setup_audio, spawn_grid, setup_slash_assets, setup_fps_counter, setup_lock_ui))
        .add_systems(
            Update,
            (sync_rapier_debug.run_if(resource_changed::<DebugMode>),
             toggle_debug_mode)
        )
        .add_systems(Update, (update_grid, show_fps))
        .add_systems(Update, (apply_hitstop, apply_camera_shake))
        .add_systems(Update, (advance_hue, apply_background, toggle_fx_menu))
        .add_systems(EguiPrimaryContextPass, fx_debug_menu)
        .add_systems(Update, (animate_slashes, animate_shockwaves, animate_sparks, animate_squash, animate_hit_flash, fade_ghosts, jelly::animate_jelly, animate_goo, pulse_bullets))
        .add_systems(Update, (move_bullets, despawn_expired_bullets))
        .add_systems(PostUpdate, audio::play_sfx)

        // Story intro
        .add_systems(OnEnter(GameState::Story), enter_story)
        .add_systems(Update, advance_story.run_if(in_state(GameState::Story)))

        // Main menu
        .add_systems(OnEnter(GameState::Menu), enter_menu)
        .add_systems(Update, (menu_input, animate_menu).run_if(in_state(GameState::Menu)))

        // Gameplay
        .add_systems(OnEnter(GameState::Playing), setup_game)
        .add_systems(OnExit(GameState::Playing), reset_time)
        .add_systems(Update, (
            monitor_health,
            update_stat_bar::<Health>,
            update_stat_bar::<Posture>,
            recover_posture,
            back_to_menu,
            simulate_damage,
            simulate_posture_damage,
        ).run_if(in_state(GameState::Playing)))
        .add_systems(Update, (
            normal_movement,
            orbital_movement,
            find_closest_enemy,
            spawn_dash_ghosts,
            debug_action,
            draw_detect_dist,
        ).run_if(in_state(GameState::Playing)))
        .add_systems(Update, (
            start_action,
            tick_action,
            spawn_action_effects,
            color_hitboxes,
            resolve_attack_hits,
            player::resolve_bullets,
            player::player_guard_break,
            flash_attack_swing,
            enemy_death,
            player_death,
        ).chain().run_if(in_state(GameState::Playing)))
        .add_systems(Update, (
            detect_player_in_range,
            target_closest_enemy,
            lock_unlock_closest_enemy,
            update_lock_reticle.after(lock_unlock_closest_enemy),
            tint_reticle,
            move_to_preferred_dist,
            enemy_brain,
            update_telegraphs.after(enemy_brain),
            resolve_enemy_melee.after(enemy_brain),
            player_bullet_hits,
            regen_enemy_posture,
            update_posture_bars,
            player::tint_guard_bar,
            animate_wave_banner,
            update_kill_counter,
            draw_arena,
            confine_player.after(normal_movement).after(orbital_movement),
            shoot_player,
            update_enemy_health_bars,
            respawn_waves,
        ).run_if(in_state(GameState::Playing)))
        .run();
}

fn setup_camera(mut commands: Commands) {
    commands.spawn((Camera2d, Msaa::Sample4));
}

/// Leaving a fight mid-hitstop must not leave the world slowed down.
fn reset_time(mut virtual_time: ResMut<Time<Virtual>>, mut feel: ResMut<CombatFeel>) {
    virtual_time.set_relative_speed(1.0);
    *feel = CombatFeel::default();
}

fn simulate_damage(
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<&mut Health>)
{
    if keys.just_pressed(KeyCode::KeyH) {
        for mut health in &mut query {
            health.current = (health.current - 10).max(health.min);
        }
    }
}
fn simulate_posture_damage(
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<&mut Posture>)
{
    if keys.just_pressed(KeyCode::KeyP) {
        for mut posture in &mut query {
            posture.current = (posture.current - 100).max(posture.min);
        }
    }
}

fn setup_game(mut commands: Commands,
                mut meshes: ResMut<Assets<Mesh>>,
                mut materials: ResMut<Assets<ColorMaterial>>,
                mut waves: ResMut<Waves>,
                fonts: Res<fonts::GameFonts>)
{
    *waves = Waves { wave: 1, ..default() };
    spawn_wave_banner(&mut commands, &fonts, 1);
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        KillCounter,
        Text::new("WAVE 1   KILLS 0"),
        TextFont::from_font_size(16.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.7)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(30.0),
            right: Val::Px(16.0),
            ..default()
        },
    ));

    // Root UI container for the player's bars.
    let ui_root = commands
        .spawn((
            DespawnOnExit(GameState::Playing),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(24.0),
                ..default()
            },
        ))
        .id();

    // Small controls reminder.
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        Text::new(""),
        gamepad::ControlHint::new(
            "WASD move  |  TAB lock  |  Q deflect (hold: guard)  |  E strike  |  double tap / SHIFT: shift",
            "L-STICK move  |  R3 lock  |  LB deflect (hold: guard)  |  RB strike  |  A shift",
        ),
        TextFont::from_font_size(11.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.35)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(10.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::new_with_justify(Justify::Center),
    ));

    // Bar labels.
    for (label, bottom, color) in [("HP", 4.6, Color::srgb(0.35, 0.9, 0.55)), ("GUARD", 2.1, Color::srgb(0.95, 0.8, 0.25))] {
        commands.spawn((
            DespawnOnExit(GameState::Playing),
            Text::new(label),
            TextFont::from_font_size(13.0),
            TextColor(color),
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Percent(bottom),
                left: Val::Percent(2.5),
                ..default()
            },
        ));
    }

    spawn_player(&mut commands, &mut meshes, &mut materials, Transform::from_xyz(0.0, -220.0, 0.0), ui_root);
    spawn_enemy(&mut commands, &mut meshes, &mut materials, Transform::from_xyz(0.0, 200.0, 0.0));
}
