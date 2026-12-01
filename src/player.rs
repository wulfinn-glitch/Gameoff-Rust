use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use bevy::asset::Assets;
use bevy::camera::primitives::HalfSpace;
use bevy::color::Color;
use bevy::input::ButtonInput;
use bevy::math::Vec2;
use bevy::mesh::{Mesh, Mesh2d};
use bevy::prelude::*;
use bevy_rapier2d::dynamics::{GravityScale, LockedAxes, RigidBody};
use bevy_rapier2d::geometry::Collider;
use bevy_rapier2d::plugin::ReadRapierContext;
use bevy_rapier2d::prelude::{Ccd, ColliderMassProperties, CollisionGroups, Friction, Group, Sensor, Velocity};
use bevy_rapier2d::render::ColliderDebugColor;
use crate::bullet::{Bullet, EnemyBullet, LifeTime};
use crate::config::DebugMode;
use crate::enemy::{Closest, Enemy, HitFlash, ENEMY_COLOR};
use crate::grid::GridFx;
use crate::health::Health;
use crate::uibar::*;
use crate::helpers::{DoublePressTracker, GROUP_ENEMY, GROUP_HITBOX, GROUP_PLAYER};
use crate::posture::Posture;
use crate::slash::{spawn_shockwave, spawn_slash, spawn_slash_attached, spawn_slash_cluster, spawn_sparks, SlashAssets, SlashShape};
use crate::juice::CombatFeel;
use crate::fx::FxPalette;
use crate::enemy::{Knockback, Visual};
use crate::juice::Squash;
use crate::states::GameState;
use crate::audio::{Sfx, SfxQueue};

#[derive(Component)]
pub struct Player {
    pub velocity: Vec2,
    pub acceleration: Vec2,
    pub speed: f32,
    pub hitbox_radius: f32,
    pub locked_on: bool,
    pub turn_speed: f32,
    /// Decaying burst velocity from dodges, sidesteps and lunges.
    pub dash_vel: Vec2,
    /// Seconds left in the current shift (full speed until it ends).
    pub dash_time: f32,
    /// Sidesteps stay on the orbit circle; lunges/back-steps change it.
    pub dash_keeps_radius: bool,
    /// Small forward push while attacking.
    pub lunge: Vec2,
    /// Seconds of invulnerability left (dodge i-frames).
    pub invuln: f32,
    pub dodge_cooldown: f32,
}

#[derive(Component, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayerAction {
    #[default]
    Neutral,
    NeutralPostureRecover,
    ParryActive,
    Block,
    ParryRecover,
    BlockRecover,
    AttackWindup,
    AttackActive,
    AttackRecover,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum HitboxKind {
    Attack,
    Parry
}

#[derive(Component)]
pub struct ActionTimer(pub Timer);

/// How far through the attack chain the player is.
#[derive(Component)]
pub struct Combo {
    pub step: u8,
    pub max: u8,
    /// An attack press made during `AttackActive`, to be consumed when it ends.
    pub queued: bool,
}

impl Default for Combo {
    fn default() -> Self {
        Self { step: 0, max: 3, queued: false }
    }
}

/// Post-action lockouts so attack/parry can't be spammed.
#[derive(Component, Default)]
pub struct Cooldowns {
    attack: f32,
    parry: f32,
}

const ATTACK_COOLDOWN: f32 = 0.06;
const PARRY_COOLDOWN: f32 = 0.25;

impl Cooldowns {
    fn tick(&mut self, dt: f32) {
        self.attack = (self.attack - dt).max(0.0);
        self.parry = (self.parry - dt).max(0.0);
    }

    fn attack_ready(&self) -> bool {
        self.attack <= 0.0
    }

    fn parry_ready(&self) -> bool {
        self.parry <= 0.0
    }
}

#[derive(Component)]
pub struct OrbitalMover {
    pub target: Vec2,
    pub distance: f32,
    pub speed_orbit: f32,
    pub step_amount: f32,
}

impl Default for Player {
    fn default() -> Self {
        Self{
            velocity: Vec2::default(),
            acceleration: Vec2::default(),
            speed: 230.0,
            hitbox_radius: 20.0,
            locked_on: false,
            turn_speed: 30.0,
            dash_vel: Vec2::ZERO,
            dash_time: 0.0,
            dash_keeps_radius: false,
            lunge: Vec2::ZERO,
            invuln: 0.0,
            dodge_cooldown: 0.0,
        }
    }
}

impl Default for OrbitalMover {
    fn default() -> Self {
        Self {
            target: Vec2::default(),
            distance: 0.0,
            speed_orbit: 240.0,
            step_amount: 170.0,
        }
    }
}

// Systems ----------------------------------------------------------------------------------------------------

pub fn debug_action(query: Query<&PlayerAction, Changed<PlayerAction>>, debug: Res<DebugMode>){
    if !debug.0 { return; }
    for action in &query{
        println!("PlayerAction: {action:?}");
    }
}

pub fn duration(action: PlayerAction) -> f32 {
    match action {
        PlayerAction::Neutral => 0.5,
        PlayerAction::NeutralPostureRecover => 0.5,
        PlayerAction::ParryActive => 0.15,
        PlayerAction::Block => 0.0,
        PlayerAction::ParryRecover => 0.12,
        PlayerAction::BlockRecover => 0.15,
        PlayerAction::AttackWindup => 0.06,
        PlayerAction::AttackActive => 0.08,
        PlayerAction::AttackRecover => 0.16,
    }
}

pub fn tick_action(
    time: Res<Time>,
    mut query: Query<(&mut PlayerAction, &mut ActionTimer, &mut Combo, &mut Cooldowns)>,
    keys: Res<ButtonInput<KeyCode>>
) {
    for (mut action, mut timer, mut combo, mut cooldowns) in &mut query{

        cooldowns.tick(time.delta_secs());

        // Block has no timer
        if *action == PlayerAction::Block{
            continue;
        }

        timer.0.tick(time.delta());

        if !timer.0.just_finished() {
            continue;
        }

        // Mappings to and from. This would need to be more flexible
        *action = match *action {
            PlayerAction::ParryActive => {
                if keys.pressed(KeyCode::KeyQ){
                    PlayerAction::Block
                } else {
                    PlayerAction::ParryRecover
                }
            }
            PlayerAction::ParryRecover => {
                cooldowns.parry = PARRY_COOLDOWN;
                PlayerAction::Neutral
            }
            PlayerAction::BlockRecover => {
                cooldowns.parry = PARRY_COOLDOWN;
                PlayerAction::Neutral
            }

            PlayerAction::AttackWindup => PlayerAction::AttackActive,
            PlayerAction::AttackActive => {
                // Consume a buffered press: chain straight into the next windup.
                if combo.queued && combo.step + 1 < combo.max {
                    combo.queued = false;
                    combo.step += 1;
                    PlayerAction::AttackWindup
                } else {
                    combo.queued = false;
                    PlayerAction::AttackRecover
                }
            }
            PlayerAction::AttackRecover => {
                combo.step = 0;
                combo.queued = false;
                cooldowns.attack = ATTACK_COOLDOWN;
                PlayerAction::Neutral
            }

            PlayerAction::Neutral => PlayerAction::NeutralPostureRecover,
            PlayerAction::NeutralPostureRecover => PlayerAction::Neutral,

            PlayerAction::Block => PlayerAction::Block,
        };

        if *action != PlayerAction::Block {
            timer.0 = Timer::from_seconds(duration(*action), TimerMode::Once);
        }
    }
}

pub fn sector_collider(
    range: f32,
    half_angle: f32,
    segments: usize
) -> Collider {
    let mut points = Vec::with_capacity(segments + 2);
    points.push(Vec2::ZERO);

    for i in 0..=segments {
        let t = i as f32 / segments as f32;
        let angle = FRAC_PI_2 - half_angle + 2.0 * half_angle * t;
        points.push(Vec2::from_angle(angle) * range);
    }

    Collider::convex_hull(&points).expect("sector hull")
}

pub fn start_action(
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<(&mut PlayerAction, &mut ActionTimer, &mut Combo, &Cooldowns)>)
{
    for(mut action, mut timer, mut combo, cooldowns) in &mut query{

        if *action == PlayerAction::Block {
            if !keys.pressed(KeyCode::KeyQ) {
                *action = PlayerAction::BlockRecover;
                timer.0 = Timer::from_seconds(duration(PlayerAction::BlockRecover), TimerMode::Once);
            }
            continue;
        }

        // Buffer an attack press made during the windup/active frames.
        if matches!(*action, PlayerAction::AttackWindup | PlayerAction::AttackActive)
            && keys.just_pressed(KeyCode::KeyE)
        {
            combo.queued = true;
            continue;
        }

        let can_act = matches!(
            *action,
            PlayerAction::Neutral
            | PlayerAction::NeutralPostureRecover
            | PlayerAction::ParryRecover
            | PlayerAction::BlockRecover
            | PlayerAction::AttackRecover
        );

        // cannot act if not part of these states
        if !can_act {continue;}

        if keys.just_pressed(KeyCode::KeyQ) && cooldowns.parry_ready() {
            combo.step = 0;
            combo.queued = false;
            *action = PlayerAction::ParryActive;
            timer.0 = Timer::from_seconds(duration(PlayerAction::ParryActive), TimerMode::Once);
        }
        else if keys.just_pressed(KeyCode::KeyE){
            // Chain into the next hit during recovery, otherwise start fresh.
            if *action == PlayerAction::AttackRecover && combo.step + 1 < combo.max {
                combo.step += 1;
            } else if cooldowns.attack_ready() {
                combo.step = 0;
            } else {
                continue;
            }
            combo.queued = false;
            *action = PlayerAction::AttackWindup;
            timer.0 = Timer::from_seconds(duration(PlayerAction::AttackWindup), TimerMode::Once);
        }
    }
}

pub const PLAYER_COLOR: Color = Color::srgb(0.82, 0.86, 0.95);

pub fn spawn_player(
    commands: &mut Commands,
    meshes: &mut ResMut<Assets<Mesh>>,
    materials: &mut ResMut<Assets<ColorMaterial>>,
    transform: Transform,
    ui_root: Entity
    ){
    // Store in var for getting defaults
    let player = Player::default();

    // Spawn Player (Lot of Components)
    let r = player.hitbox_radius;
    let (jelly, jelly_mesh) = crate::jelly::JellyBody::new(r, meshes, 1.7);
    let eye_white = materials.add(Color::srgb(1.0, 1.0, 1.0));
    let pupil = materials.add(Color::srgb(0.1, 0.1, 0.18));
    // Two eyes looking forward: shows which way you'll swing.
    let eye = |x: f32, meshes: &mut Assets<Mesh>| {
        (
            Mesh2d(meshes.add(Ellipse::new(4.5, 6.0))),
            MeshMaterial2d(eye_white.clone()),
            Transform::from_xyz(x, r * 0.42, 0.1),
            children![(
                Mesh2d(meshes.add(Circle::new(2.6))),
                MeshMaterial2d(pupil.clone()),
                Transform::from_xyz(0.0, 1.8, 0.1),
            )],
        )
    };
    let left = eye(-6.5, meshes);
    let right = eye(6.5, meshes);
    let visual = commands.spawn((
        jelly_mesh,
        jelly,
        MeshMaterial2d(materials.add(PLAYER_COLOR)),
        Transform::from_xyz(0.0, 0.0, 2.0),
        Squash::default(),
        children![left, right],
    )).id();

    let player = commands.spawn((
        DespawnOnExit(GameState::Playing),
        transform,
        Visibility::default(),
        Visual(visual),
        RigidBody::Dynamic,
        GravityScale(0.0),
        Collider::ball(player.hitbox_radius),
        LockedAxes::ROTATION_LOCKED,
        Velocity::default(),
        Ccd::enabled(),
        Friction::coefficient(0.0),
        OrbitalMover::default(),
        player,
    ))
    .insert((
        // State Combat system
        PlayerAction::default(),
        ActionTimer(Timer::from_seconds(duration(PlayerAction::Neutral), TimerMode::Once)),
        Combo::default(),
        Cooldowns::default(),

        CollisionGroups::new(GROUP_PLAYER, Group::ALL),
    )).id();
    commands.entity(visual).insert(ChildOf(player));

    // Spawn hitboxes
    spawn_hitbox(commands, player, HitboxKind::Attack, 95.0, 75.0);
    spawn_hitbox(commands, player, HitboxKind::Parry, 60.0, 60.0);

    let health = Health {current: 100, min: 0, max: 100};
    let posture = Posture {
        current: 1000,
        min: 0,
        max: 1000,
        recovery_timer: Timer::from_seconds(duration(PlayerAction::NeutralPostureRecover), TimerMode::Repeating), ..default()};

    // Add health bar
    commands.entity(ui_root).with_children(|mut parent| {
        spawn_stat_bar(
            &mut parent,
            player,
            &health,
            Color::srgb(0.15, 0.2, 0.18),
            Color::srgb(0.35, 0.9, 0.55),
            UIBarPlacement{
                bottom: Val::Percent(5.5),
                width: Val::Percent(80.0),
                justify_content: JustifyContent::Center,
                ..default()
            }
        );
    });
    // Add Posture bar
    commands.entity(ui_root).with_children(|mut parent| {
        spawn_stat_bar(
            &mut parent,
            player,
            &posture,
            Color::srgb(0.22, 0.19, 0.12),
            Color::srgb(0.95, 0.80, 0.25),
            UIBarPlacement{
                bottom: Val::Percent(3.0),
                width: Val::Percent(80.0),
                justify_content: JustifyContent::Center,
                ..default()
            }
        );
    });

    // Add to player
    commands.entity(player).insert((health, posture));
}

fn spawn_hitbox(
    commands: &mut Commands,
    player: Entity,
    kind: HitboxKind,
    range: f32,
    half_angle_deg: f32,
){
    commands.spawn((
        ChildOf(player),
        kind,
        sector_collider(range, half_angle_deg.to_radians(), 12),
        Sensor,
        ColliderMassProperties::Density(0.0),
        // Is in hitbox, can hit enemy
        CollisionGroups::new(GROUP_HITBOX, GROUP_ENEMY),
        ColliderDebugColor(Hsla::new(0.0, 0.0, 0.2, 0.15)),
        Transform::default(),
        ));
}

pub fn color_hitboxes(
    player_q: Query<&PlayerAction, With<Player>>,
    mut hitbox_q: Query<(&HitboxKind, &mut ColliderDebugColor)>
) {
    let Ok(action) = player_q.single() else { return; };

    for (kind, mut color) in hitbox_q.iter_mut() {
        color.0 = hitbox_color(*kind, *action);
    }
}

fn hitbox_color(kind: HitboxKind, action: PlayerAction ) -> Hsla {
    match (kind, action) {
        (HitboxKind::Attack, PlayerAction::AttackWindup) => Hsla::new(45.0, 1.0, 0.6, 0.9),   // orange
        (HitboxKind::Attack, PlayerAction::AttackActive) => Hsla::new(0.0, 1.0, 0.55, 1.0),   // red
        (HitboxKind::Attack, PlayerAction::AttackRecover) => Hsla::new(220.0, 0.6, 0.4, 0.6), // dim blue

        (HitboxKind::Parry, PlayerAction::ParryActive) => Hsla::new(180.0, 1.0, 0.6, 1.0),    // cyan
        (HitboxKind::Parry, PlayerAction::Block) => Hsla::new(205.0, 0.9, 0.5, 0.95),
        (HitboxKind::Parry, PlayerAction::ParryRecover) => Hsla::new(220.0, 0.5, 0.4, 0.6),   // dim blue
        (HitboxKind::Parry, PlayerAction::BlockRecover) => Hsla::new(220.0, 0.5, 0.4, 0.6),
        _ => Hsla::new(0.0, 0.0, 0.2, 0.15),
    }
}

pub fn resolve_attack_hits(
    mut commands: Commands,
    rapier: ReadRapierContext,
    player_q: Query<(&PlayerAction, &Transform, &Combo), With<Player>>,
    hitbox_q: Query<(Entity, &HitboxKind)>,
    mut enemy_q: Query<(&Transform, &mut Health, &mut Knockback, &Visual, &mut crate::enemy::Brain), With<Enemy>>,
    mut squash_q: Query<&mut Squash>,
    mut already_hit: Local<HashSet<Entity>>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    assets: Res<SlashAssets>,
    palette: Res<FxPalette>,
    mut feel: ResMut<CombatFeel>,
    mut seed: Local<u64>,
    mut sfx: ResMut<SfxQueue>,
) {
    let Ok((action, player_transform, combo)) = player_q.single() else { return; };
    let player_pos = player_transform.translation.truncate();

    if *action != PlayerAction::AttackActive {
        already_hit.clear();
        return;
    }

    let Ok(context) = rapier.single() else { return; };

    // Check for intersection
    for (sensor, kind) in hitbox_q.iter() {
        if *kind != HitboxKind::Attack { continue; }

        for (a, b, intersecting) in context.intersection_pairs_with(sensor){
            if !intersecting { continue; }

            let other = if a == sensor { b } else { a };

            let Ok((enemy_transform, mut health, mut knock, visual, mut brain)) = enemy_q.get_mut(other) else { continue; };

            // One hit per swing per enemy
            if !already_hit.insert(other){
                continue;
            }

            let damage = match combo.step {
                0 => 10,
                1 => 12,
                _ => 16,
            };
            // Stunned (parried) enemies take bonus damage: the payoff for a parry.
            let damage = if brain.stunned() { damage * 3 / 2 } else { damage };
            health.current -= damage;
            let finisher = combo.step + 1 >= combo.max;
            if finisher {
                // The heavy hit cancels whatever it was winding up.
                brain.interrupt();
            }
            if finisher {
                sfx.play(Sfx::HitHeavy);
            } else {
                sfx.play_pitched(Sfx::Hit, 1.0 + combo.step as f32 * 0.12);
            }

            let enemy_pos = enemy_transform.translation.truncate();
            let dir = (enemy_pos - player_pos).normalize_or_zero();
            fx.flash(enemy_pos, dir, 1.0 + combo.step as f32 * 0.2, 430.0, 0.7);

            // Impact spark + hitstop/shake.
            let mut spark = SlashShape::hit_spark();
            spark.color = palette.spark_color();
            spawn_slash(
                &mut commands,
                &mut meshes,
                &assets,
                enemy_pos,
                dir,
                spark,
                0.16,
            );
            *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            spawn_sparks(
                &mut commands,
                &mut meshes,
                &mut materials,
                enemy_pos - dir * 20.0,
                dir,
                if finisher { 1.1 } else { 0.7 },
                if finisher { 16 } else { 9 },
                if finisher { 900.0 } else { 650.0 },
                palette.spark_color(),
                *seed,
            );
            if finisher {
                // Last hit of the chain: heavier everything.
                feel.punch(0.6, 0.11);
                feel.zoom_punch(0.06);
                feel.kick(dir, 520.0);
                knock.0 += dir * 620.0;
                let mut wave = SlashShape::shockwave();
                wave.color = palette.attack_color();
                wave.grow = 120.0;
                spawn_shockwave(&mut commands, &mut meshes, &assets, enemy_pos, wave, 0.3, 0.2);
            } else {
                feel.punch(0.28, 0.045 + combo.step as f32 * 0.015);
                feel.kick(dir, 260.0);
                knock.0 += dir * 260.0;
            }

            // Squash the enemy away from the hit and flash it.
            if let Ok(mut squash) = squash_q.get_mut(visual.0) {
                squash.stretch(if finisher { -0.55 } else { -0.35 });
                squash.poke_world(-dir, if finisher { 2.0 } else { 1.1 });
            }
            commands.entity(visual.0).insert(HitFlash {
                timer: Timer::from_seconds(if finisher { 0.14 } else { 0.09 }, TimerMode::Once),
                base: ENEMY_COLOR,
            });
        }
    }
}

pub fn receive_bullet_hits(
    mut commands: Commands,
    rapier: ReadRapierContext,
    bullet_q: Query<(Entity, &Bullet, &Transform), With<EnemyBullet>>,
    mut player_q: Query<(&mut Health, &Player, &Visual), With<Player>>,
    mut squash_q: Query<&mut Squash>,
    mut fx: ResMut<GridFx>,
    mut feel: ResMut<CombatFeel>,
    mut sfx: ResMut<SfxQueue>,
) {
    let Ok(context) = rapier.single() else { return; };

    for (bullet_entity, bullet, bullet_transform) in bullet_q.iter() {
        for (a, b, intersecting) in context.intersection_pairs_with(bullet_entity){
            if !intersecting { continue; }

            let other = if a == bullet_entity { b } else { a };

            if let Ok((mut health, player, visual)) = player_q.get_mut(other){
                // Dodging through bullets is the point of the dodge.
                if player.invuln > 0.0 { break; }
                health.current -= bullet.damage;
                sfx.play(Sfx::Hurt);
                commands.entity(bullet_entity).despawn();
                let pos = bullet_transform.translation.truncate();
                let dir = bullet.direction.normalize_or_zero();
                fx.flash(pos, dir, 0.8, 380.0, 0.5);
                feel.punch(0.55, 0.07);
                feel.kick(dir, 420.0);
                if let Ok(mut squash) = squash_q.get_mut(visual.0) {
                    squash.pop(-0.5);
                    squash.poke_world(-dir, 1.4);
                }
                commands.entity(visual.0).insert(HitFlash {
                    timer: Timer::from_seconds(0.18, TimerMode::Once),
                    base: PLAYER_COLOR,
                });
                break;
            }
        }
    }
}

pub fn flash_attack_swing(
    player_q: Query<(&Transform, &PlayerAction), (Changed<PlayerAction>, With<Player>)>,
    mut fx: ResMut<GridFx>,
) {
    for (transform, action) in player_q.iter() {
        if *action == PlayerAction::AttackActive{
            let pos = transform.translation.truncate();
            // Sprite/hitbox face local +Y. Locked-on rotation already aims it at the enemy,
            // so forward is correct whether locked on or moving.
            let dir = transform.local_y().xy().normalize_or_zero();
            fx.flash(pos, dir, 0.5, 300.0, 0.8);
        }
    }
}

/// Spawn the procedural slash/parry visuals when the action state changes.
pub fn spawn_action_effects(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    assets: Res<SlashAssets>,
    palette: Res<FxPalette>,
    mut feel: ResMut<CombatFeel>,
    mut seed: Local<u64>,
    mut player_q: Query<(Entity, &Transform, &PlayerAction, &Combo, &mut Player, &Visual), Changed<PlayerAction>>,
    mut squash_q: Query<&mut Squash>,
    mut sfx: ResMut<SfxQueue>,
) {
    for (player_entity, transform, action, combo, mut player, visual) in &mut player_q {
        let mut squash = squash_q.get_mut(visual.0).ok();
        let pos = transform.translation.truncate();
        let facing = transform.local_y().xy().normalize_or_zero();

        match action {
            PlayerAction::AttackWindup => {
                // Anticipation: pull back before the swing.
                if let Some(sq) = squash.as_mut() { sq.stretch(-0.22); }
            }
            PlayerAction::AttackActive => {
                // Step into the swing.
                player.lunge = facing * (300.0 + combo.step as f32 * 90.0);
                if let Some(sq) = squash.as_mut() { sq.stretch(0.45 + combo.step as f32 * 0.12); }
                // One bold crescent riding with the player, plus a thin echo
                // just outside it for depth.
                let finisher = combo.step + 1 >= combo.max;
                if finisher {
                    sfx.play(Sfx::SwingHeavy);
                } else {
                    sfx.play_pitched(Sfx::Swing, 1.0 + combo.step as f32 * 0.15);
                }
                let mut shape = SlashShape::crescent(combo.step);
                shape.color = palette.attack_color();
                let life = if finisher { 0.26 } else { 0.2 };
                spawn_slash_attached(&mut commands, &mut meshes, &assets, player_entity, shape, life);

                let mut echo = shape;
                echo.radius += 16.0;
                echo.thickness *= 0.28;
                echo.grow *= 1.6;
                echo.hot = 0.6;
                spawn_slash_attached(&mut commands, &mut meshes, &assets, player_entity, echo, life * 1.25);
                // Tiny kick on every swing; landing a hit adds more.
                feel.punch(0.08, 0.0);
                feel.kick(facing, 90.0 + combo.step as f32 * 40.0);
            }
            PlayerAction::ParryActive => {
                sfx.play(Sfx::ParryStart);
                // One clean shield arc in front of the player.
                let mut shape = SlashShape::parry_arc();
                shape.color = palette.parry_color();
                shape.thickness = 6.0;
                shape.taper = 0.85;
                spawn_slash_attached(&mut commands, &mut meshes, &assets, player_entity, shape, 0.18);
                feel.punch(0.05, 0.0);
                if let Some(sq) = squash.as_mut() { sq.pop(-0.2); }
            }
            _ => {}
        }
    }
}

pub fn resolve_parry(
    mut commands: Commands,
    rapier: ReadRapierContext,
    mut player_q: Query<(&PlayerAction, &mut Health, &mut Posture, &Transform), With<Player>>,
    hitbox_q: Query<(Entity, &HitboxKind)>,
    bullet_q: Query<(&Bullet, &Transform), With<EnemyBullet>>,
    enemy_pos_q: Query<&Transform, (With<Enemy>, Without<Player>)>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    assets: Res<SlashAssets>,
    palette: Res<FxPalette>,
    mut feel: ResMut<CombatFeel>,
    mut seed: Local<u64>,
    mut sfx: ResMut<SfxQueue>,
) {
    let Ok((action, mut health, mut posture, player_transform)) = player_q.single_mut() else {
        return;
    };

    let parrying = *action == PlayerAction::ParryActive;
    let blocking = *action == PlayerAction::Block;

    if !parrying && !blocking {return;}

    let Ok(context) = rapier.single() else {
        return;
    };

    for (sensor, kind) in &hitbox_q {
        if *kind != HitboxKind::Parry {
            continue;
        }

        for (a, b, intersecting) in context.intersection_pairs_with(sensor) {
            if !intersecting {
                continue;
            }

            let other = if a == sensor { b } else { a };
            let Ok((bullet, bullet_transform)) = bullet_q.get(other) else {
                continue;
            };

            if parrying {
                // Perfect parry
                posture.current = (posture.current + posture.parry_gain).min(posture.max);
            }
            else{
                // Block Spend guard
                let after = posture.current - posture.block_cost;
                if after <= posture.min {
                    posture.current = posture.min;
                    health.current -= bullet.damage;
                }
                else{
                    posture.current = after;
                }
            }

            let player_pos = player_transform.translation.truncate();
            let facing = player_transform.local_y().xy().normalize_or_zero();
            let pos = bullet_transform.translation.truncate();
            let dir = (pos - player_pos).normalize_or_zero(); // toward the incoming bullet
            let (amp, speed) = if parrying { (1.2, 500.0) } else { (0.6, 350.0) };
            fx.flash(pos, dir, amp, speed, 0.5);

            let mut parry_pop = SlashShape::parry_pop();
            parry_pop.color = palette.parry_color();
            let mut spark = SlashShape::hit_spark();
            spark.color = palette.spark_color();
            let mut arc = SlashShape::parry_arc();
            arc.color = palette.parry_color();

            if parrying {
                sfx.play(Sfx::Parry);
                sfx.play_with(Sfx::Deflect, 1.0, 0.7);
                *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);

                // Confident burst at the point of contact.
                spawn_slash_cluster(
                    &mut commands,
                    &mut meshes,
                    &assets,
                    pos,
                    dir,
                    parry_pop,
                    0.24,
                    3,
                    *seed,
                );
                // spawn_slash_cluster(
                //     &mut commands,
                //     &mut meshes,
                //     &assets,
                //     pos,
                //     dir,
                //     spark,
                //     0.18,
                //     2,
                //     *seed ^ 0x00A5_5A5A,
                // );
                // // Shield arcs flaring out from the player.
                // spawn_slash_cluster(
                //     &mut commands,
                //     &mut meshes,
                //     &assets,
                //     player_pos,
                //     facing,
                //     arc,
                //     0.20,
                //     2,
                //     *seed ^ 0x1234_5678,
                // );

                spawn_sparks(
                    &mut commands,
                    &mut meshes,
                    &mut materials,
                    pos,
                    dir,
                    0.9,
                    12,
                    800.0,
                    palette.parry_color(),
                    *seed ^ 0x5A5A,
                );
                // Freeze the world for a beat so the parry reads.
                feel.punch(0.6, 0.14);
                feel.zoom_punch(0.06);
                feel.kick(-dir, 300.0);

                // Clean circular pressure wave rolling off the player, under
                // the contact burst and the camera shake.
                let mut wave = SlashShape::shockwave();
                wave.color = palette.parry_color();
                spawn_shockwave(
                    &mut commands,
                    &mut meshes,
                    &assets,
                    player_pos,
                    wave,
                    0.45,
                    0.3,
                );

                // Send it home: straight at the nearest enemy (the reward
                // for a perfect parry), otherwise back the way it came.
                let incoming = bullet.direction.normalize_or_zero();
                let nearest = enemy_pos_q
                    .iter()
                    .map(|t| t.translation.truncate())
                    .min_by(|a, b| a.distance_squared(pos).total_cmp(&b.distance_squared(pos)));
                let deflected = nearest
                    .map(|e| (e - pos).normalize_or(-incoming))
                    .unwrap_or(-incoming)
                    .normalize_or((facing - incoming).normalize_or(Vec2::Y));

                crate::enemy::fire(&mut commands, &mut meshes, &mut materials, pos - deflected * 40.0, deflected, true);
            } else {
                // Block: stop the bullet, smaller reaction.
                sfx.play(Sfx::Block);
                spawn_slash(
                    &mut commands,
                    &mut meshes,
                    &assets,
                    pos,
                    dir,
                    parry_pop,
                    0.16,
                );
                feel.punch(0.3, 0.04);
                feel.kick(-dir, 200.0);
            }

            commands.entity(other).despawn();
        }
    }
}

const DODGE_SPEED: f32 = 760.0;
const SIDESTEP_SPEED: f32 = 640.0;
const LUNGE_SPEED: f32 = 720.0;
/// A shift runs at full speed for this long, then stops hard.
const DASH_TIME: f32 = 0.13;
/// Invulnerability lasts a touch longer than the shift itself.
const DODGE_IFRAMES: f32 = DASH_TIME + 0.07;
const DODGE_COOLDOWN: f32 = 0.28;
/// How quickly walking velocity reaches its target (high = tight).
const MOVE_ACCEL: f32 = 32.0;

fn input_dir(keys: &ButtonInput<KeyCode>) -> Vec2 {
    let mut d = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) { d.y += 1.0; }
    if keys.pressed(KeyCode::KeyS) { d.y -= 1.0; }
    if keys.pressed(KeyCode::KeyA) { d.x -= 1.0; }
    if keys.pressed(KeyCode::KeyD) { d.x += 1.0; }
    d.normalize_or_zero()
}

impl Player {
    /// Start a dash. Returns false if still on cooldown.
    fn dash(&mut self, dir: Vec2, speed: f32, keep_radius: bool) -> bool {
        if self.dodge_cooldown > 0.0 || dir.length_squared() < 1e-6 {
            return false;
        }
        self.dash_vel = dir.normalize() * speed;
        self.dash_time = DASH_TIME;
        self.dash_keeps_radius = keep_radius;
        self.invuln = DODGE_IFRAMES;
        self.dodge_cooldown = DODGE_COOLDOWN;
        true
    }

    fn tick_dash(&mut self, dt: f32) {
        self.dash_time = (self.dash_time - dt).max(0.0);
        if self.dash_time <= 0.0 {
            // Hard stop: no floaty tail after a shift.
            self.dash_vel *= (-40.0 * dt).exp();
        }
        self.lunge *= (-12.0 * dt).exp();
        self.invuln = (self.invuln - dt).max(0.0);
        self.dodge_cooldown = (self.dodge_cooldown - dt).max(0.0);
    }

    pub fn dashing(&self) -> bool {
        self.dash_time > 0.0
    }
}

pub fn normal_movement(
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<(&mut Transform, &mut Velocity, &mut Player, &mut OrbitalMover, &mut PlayerAction)>,
    time: Res<Time>,
    mut tracker: ResMut<DoublePressTracker>,
    mut sfx: ResMut<SfxQueue>,
){
    let dt = time.delta_secs();
    let Ok((mut transform, mut velocity, mut player, mut mover, mut action)) = query.single_mut() else { return; };

    // Return if locked on
    if player.locked_on {return;}
    mover.distance = 0.0;
    player.tick_dash(dt);

    let desired = input_dir(&keys);

    // Double tap a direction, or Space, to dodge.
    let now = time.elapsed_secs();
    let mut shifted = false;
    for (key, dir) in [(KeyCode::KeyW, Vec2::Y), (KeyCode::KeyS, -Vec2::Y), (KeyCode::KeyA, -Vec2::X), (KeyCode::KeyD, Vec2::X)] {
        if tracker.check(key, &keys, now) {
            shifted |= player.dash(dir, DODGE_SPEED, false);
        }
    }
    // SHIFT (or Space) shifts in the held direction: same move as a double tap.
    if keys.any_just_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight, KeyCode::Space]) {
        let fallback = -transform.local_y().xy();
        let dir = if desired.length_squared() > 0.0 { desired } else { fallback };
        shifted |= player.dash(dir, DODGE_SPEED, false);
    }
    if shifted {
        on_shift(&mut action, &mut sfx);
    }

    // Slower while swinging so attacks feel planted.
    let attacking = matches!(*action, PlayerAction::AttackWindup | PlayerAction::AttackActive);
    let speed_mult = if attacking { 0.5 } else { 1.0 };
    let target_vel = desired * player.speed * speed_mult;
    let k = 1.0 - (-MOVE_ACCEL * dt).exp();
    player.velocity = player.velocity.lerp(target_vel, k);
    velocity.linvel = player.velocity + player.dash_vel + player.lunge;

    if desired.length_squared() < 1e-6 {
        return;
    }

    // Face the input direction instantly (tight aim); mid-swing it turns
    // quickly but doesn't snap, so a swing can't be flicked sideways.
    let target = Quat::from_rotation_arc_2d(Vec2::Y, desired);
    if attacking {
        transform.rotation = transform.rotation.rotate_towards(target, player.turn_speed * dt);
    } else {
        transform.rotation = target;
    }
}

/// A shift cancels recovery frames so it always feels responsive.
fn on_shift(action: &mut PlayerAction, sfx: &mut SfxQueue) {
    sfx.play(Sfx::Shift);
    if matches!(
        *action,
        PlayerAction::AttackRecover | PlayerAction::ParryRecover | PlayerAction::BlockRecover | PlayerAction::AttackWindup
    ) {
        *action = PlayerAction::Neutral;
    }
}

pub fn orbital_movement(
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<(&mut Transform, &mut Velocity, &mut Player, &mut OrbitalMover, &mut PlayerAction), Without<Closest>>,
    closest_enemy_query: Query<&Transform, With<Closest>>,
    time: Res<Time>,
    mut tracker: ResMut<DoublePressTracker>,
    mut sfx: ResMut<SfxQueue>,
){
    let dt = time.delta_secs();
    let Some(target_enemy) = closest_enemy_query.iter().next() else { return; };

    let Ok((mut transform, mut velocity, mut player, mut mover, mut action)) = query.single_mut() else { return; };

    // Return if not locked on
    if !player.locked_on {return;}
    player.tick_dash(dt);

    // Set target to closest enemy
    mover.target = target_enemy.translation.truncate();

    // If Locked on, combat controls
    let current_pos = transform.translation.truncate();
    let to_enemy = mover.target - current_pos;
    let current_distance = to_enemy.length();

    if current_distance < 0.001 {
        return;
    }

    // Remember the distance we locked on at, and orbit at that radius.
    if mover.distance <= 0.0 {
        mover.distance = current_distance.clamp(MIN_ORBIT, MAX_ORBIT);
    }

    // Normalized vec outward from player
    let dir_outward = -(to_enemy / current_distance);
    let tangent = Vec2::new(-dir_outward.y, dir_outward.x);

    let mut side = 0.0;
    if keys.pressed(KeyCode::KeyA) { side -= 1.0; }
    if keys.pressed(KeyCode::KeyD) { side += 1.0; }

    // Held W/S slowly close in or back off.
    if keys.pressed(KeyCode::KeyW) { mover.distance -= mover.step_amount * dt; }
    if keys.pressed(KeyCode::KeyS) { mover.distance += mover.step_amount * dt; }
    mover.distance = mover.distance.clamp(MIN_ORBIT, MAX_ORBIT);

    // Double taps: A/D sidestep around the enemy, W lunges in, S slips back.
    let now = time.elapsed_secs();
    let mut shifted = false;
    if tracker.check(KeyCode::KeyA, &keys, now) {
        shifted |= player.dash(-tangent, SIDESTEP_SPEED, true);
    } else if tracker.check(KeyCode::KeyD, &keys, now) {
        shifted |= player.dash(tangent, SIDESTEP_SPEED, true);
    } else if tracker.check(KeyCode::KeyW, &keys, now) {
        shifted |= player.dash(-dir_outward, LUNGE_SPEED, false);
    } else if tracker.check(KeyCode::KeyS, &keys, now) {
        shifted |= player.dash(dir_outward, LUNGE_SPEED, false);
    }
    // SHIFT (or Space) shifts in the held direction: same move as a double tap.
    if keys.any_just_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight, KeyCode::Space]) {
        let dir = if side != 0.0 { tangent * side } else { dir_outward };
        shifted |= player.dash(dir, DODGE_SPEED, side != 0.0);
    }
    if shifted {
        on_shift(&mut action, &mut sfx);
    }

    // The orbit radius is only held while you're actively circling (or
    // closing in / backing off). Standing still means standing still, so a
    // retreating enemy no longer drags you after it.
    let adjusting = keys.any_pressed([KeyCode::KeyW, KeyCode::KeyS]);
    let circling = side != 0.0 || (player.dashing() && player.dash_keeps_radius);
    if !adjusting && !circling {
        mover.distance = current_distance.clamp(MIN_ORBIT, MAX_ORBIT);
    }
    // A forward/back dash changes the orbit radius to wherever it ends.
    if player.dashing() && !player.dash_keeps_radius {
        mover.distance = current_distance.clamp(MIN_ORBIT, MAX_ORBIT);
    }

    let speed_mult = if matches!(*action, PlayerAction::AttackWindup | PlayerAction::AttackActive) { 0.5 } else { 1.0 };
    let orbit_vel = tangent * side * mover.speed_orbit * speed_mult;
    // Spring back onto the orbit circle so circling doesn't drift outward.
    let radial_vel = (-dir_outward * (current_distance - mover.distance) * 6.0)
        .clamp_length_max(mover.step_amount);

    let target_vel = orbit_vel + radial_vel;
    let k = 1.0 - (-MOVE_ACCEL * dt).exp();
    player.velocity = player.velocity.lerp(target_vel, k);

    // Sidesteps follow the curve instead of flying off along a straight line.
    let mut dash = player.dash_vel;
    if player.dash_keeps_radius {
        let along = dash.dot(tangent);
        dash = tangent * along;
        player.dash_vel = dash;
    }
    velocity.linvel = player.velocity + dash + player.lunge;

    // Always face the locked-on enemy (local +Y is forward).
    let target = Quat::from_rotation_arc_2d(Vec2::Y, to_enemy.normalize());
    transform.rotation = transform.rotation.rotate_towards(target, player.turn_speed * dt);
}

const MIN_ORBIT: f32 = 85.0;
const MAX_ORBIT: f32 = 420.0;

/// Fading copies of the player left behind while dashing.
#[derive(Component)]
pub struct Ghost {
    timer: Timer,
}

pub fn spawn_dash_ghosts(
    mut commands: Commands,
    time: Res<Time>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    palette: Res<FxPalette>,
    player_q: Query<(&Transform, &Player)>,
    mut since: Local<f32>,
) {
    let Ok((tf, player)) = player_q.single() else { return };
    *since += time.delta_secs();
    if !player.dashing() || *since < 0.025 {
        return;
    }
    *since = 0.0;
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        Ghost { timer: Timer::from_seconds(0.22, TimerMode::Once) },
        Mesh2d(meshes.add(Circle::new(player.hitbox_radius))),
        MeshMaterial2d(materials.add(palette.parry_color().with_alpha(0.45))),
        Transform::from_xyz(tf.translation.x, tf.translation.y, -0.5),
    ));
}

pub fn fade_ghosts(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Ghost, &mut Transform, &MeshMaterial2d<ColorMaterial>)>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    for (e, mut g, mut tf, mat) in &mut q {
        g.timer.tick(time.delta());
        let k = 1.0 - g.timer.fraction();
        tf.scale = Vec3::splat(0.6 + 0.4 * k);
        if let Some(m) = materials.get_mut(&mat.0) {
            m.color.set_alpha(0.45 * k * k);
        }
        if g.timer.is_finished() {
            commands.entity(e).despawn();
        }
    }
}

pub fn find_closest_enemy(
    mut commands: Commands,
    mut player_query: Query<(&Transform, &mut Player)>,
    enemies_query: Query<(Entity, &Transform), With<Enemy>>,
    current_closest_query: Query<Entity, With<Closest>>,
){
    let Ok((player_transform, mut player)) = player_query.single_mut() else {
        return;
    };

    // Keep the current lock target while it still exists. If it died, release
    // the lock so we fall back to the nearest enemy (or free movement).
    if player.locked_on {
        if current_closest_query.iter().next().is_some() {
            return;
        }
        player.locked_on = false;
    }

    let player_pos = player_transform.translation.truncate();

    let nearest = enemies_query
        .iter()
        .min_by(|(_, transform_a), (_, transform_b)| {
            let dist_a = player_pos.distance_squared(transform_a.translation.truncate());
            let dist_b = player_pos.distance_squared(transform_b.translation.truncate());

            dist_a.total_cmp(&dist_b)
        })
        .map(|(entity, _)| entity);

    // Guarantee at most one `Closest`, and that it is the nearest enemy.
    for entity in current_closest_query.iter() {
        if Some(entity) != nearest {
            commands.entity(entity).remove::<Closest>();
        }
    }

    if let Some(nearest) = nearest {
        if !current_closest_query.contains(nearest) {
            commands.entity(nearest).insert(Closest);
        }
    }
}

pub fn target_closest_enemy(
    closest_enemy_query: Query<&Transform, With<Closest>>,
    player_query: Query<(&Transform, &Player)>,
    mut gizmos: Gizmos,
    debug_enabled: Res<DebugMode>
) {
    if !debug_enabled.0 { return; }

    let Ok((player_transform, player)) = player_query.single() else { return; };

    if let Some(enemy_transform) = closest_enemy_query.iter().next() {
        let color = if player.locked_on { Color::srgb(1.0, 0.0, 0.0)} else {Color::srgb(1.0, 1.0, 1.0)};
        gizmos.line(
            player_transform.translation,
            enemy_transform.translation,
            color
        );

        if player.locked_on {
            gizmos.circle_2d(
                enemy_transform.translation.truncate(),
                (enemy_transform.translation.truncate() - player_transform.translation.truncate()).length(),
                Color::srgb(0.0, 1.0, 0.0));
        }
    }
}

pub fn lock_unlock_closest_enemy(
    closest_enemy_query: Query<&Transform, With<Closest>>,
    mut player_query: Query<(&Transform, &mut Player)>,
    keys: Res<ButtonInput<KeyCode>>,
    mut sfx: ResMut<SfxQueue>,
){
    let Ok((_, mut player)) = player_query.single_mut() else { return; };

    if !keys.just_pressed(KeyCode::Tab) {
        return;
    }

    if player.locked_on {
        // Always allow releasing, even if the target disappeared.
        player.locked_on = false;
        sfx.play(Sfx::Unlock);
    } else if closest_enemy_query.iter().next().is_some() {
        player.locked_on = true;
        sfx.play(Sfx::Lock);
    }
}
#[derive(Component)]
pub struct DeathBanner;

/// At 0 HP: slow-mo, a banner, then back to the menu.
pub fn player_death(
    mut commands: Commands,
    real: Res<Time<Real>>,
    player_q: Query<(Entity, &Health, &Transform), With<Player>>,
    banner_q: Query<(), With<DeathBanner>>,
    mut feel: ResMut<CombatFeel>,
    mut fx: ResMut<GridFx>,
    mut timer: Local<Option<f32>>,
    mut next: ResMut<NextState<GameState>>,
    mut virtual_time: ResMut<Time<Virtual>>,
    fonts: Res<crate::fonts::GameFonts>,
    mut sfx: ResMut<SfxQueue>,
) {
    // A stale timer from a session that was quit early.
    if timer.is_some() && banner_q.is_empty() {
        *timer = None;
    }
    if let Some(t) = timer.as_mut() {
        *t -= real.delta_secs();
        if *t <= 0.0 {
            *timer = None;
            virtual_time.set_relative_speed(1.0);
            next.set(GameState::Menu);
        }
        return;
    }

    let Ok((entity, health, tf)) = player_q.single() else { return };
    if health.current > health.min || !banner_q.is_empty() {
        return;
    }

    sfx.play(Sfx::Death);
    feel.punch(1.0, 0.25);
    feel.zoom_punch(0.08);
    fx.flash(tf.translation.truncate(), Vec2::Y, 2.0, 600.0, 3.2);
    commands.entity(entity).despawn();
    *timer = Some(2.2);

    if let Ok(text) = bevy_pretty_text::prelude::PrettyParser::bundle("[YOU FELL](shake(0.8), red)") {
        commands.spawn((
            DespawnOnExit(GameState::Playing),
            DeathBanner,
            text,
            TextFont::from_font_size(56.0).with_font(fonts.title.clone()),
            Node {
                position_type: PositionType::Absolute,
                top: Val::Percent(42.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            TextLayout::new_with_justify(Justify::Center),
        ));
    }
}
