use bevy::asset::Assets;
use bevy::color::Color;
use bevy::math::Vec2;
use bevy::mesh::{Mesh, Mesh2d};
use bevy::prelude::*;
use bevy_rapier2d::dynamics::{Ccd, GravityScale, LockedAxes, RigidBody, Velocity};
use bevy_rapier2d::geometry::Collider;
use bevy_rapier2d::prelude::{CollisionGroups, Group, Sensor};
use crate::bullet::*;
use crate::config::DebugMode;
use crate::grid::GridFx;
use crate::health::Health;
use crate::helpers::GROUP_ENEMY;
use crate::juice::{CombatFeel, Squash};
use crate::player::Player;
use crate::fx::FxPalette;
use crate::slash::{spawn_shockwave, spawn_slash_cluster, SlashAssets, SlashShape};
use crate::states::GameState;
use crate::audio::{Sfx, SfxQueue};

#[derive(Component)]
pub struct Enemy{
    pub velocity: Vec2,
    pub hitbox_radius: f32,
    pub player_detect_dist: f32,
    pub move_speed: f32,
    pub turn_speed: f32,
    pub preferred_player_range: Vec2, // How far it prefers the player to be
    pub player_in_range: bool,
    /// +1 / -1: which way this enemy circles when the player crowds it.
    pub strafe: f32,
}

#[derive(Component)]
pub struct Closest;

/// Points from a physics root to its visual-only child (mesh, squash, flash),
/// so scaling the visual never touches the collider.
#[derive(Component)]
pub struct Visual(pub Entity);

/// Base body colour of an enemy.
pub const ENEMY_COLOR: Color = Color::srgb(1.0, 0.42, 0.42);
/// Colour an enemy glows right before it fires.
const TELEGRAPH_COLOR: Color = Color::srgb(1.0, 0.9, 0.35);
const BULLET_COLOR: Color = Color::srgb(1.0, 0.35, 0.3);

/// Arena half-size; enemies stay inside it.
pub const ARENA_HALF: f32 = 360.0;

/// Brief white flash applied when an attack lands.
#[derive(Component)]
pub struct HitFlash {
    pub timer: Timer,
    pub base: Color,
}

/// Velocity added on hit, bleeding off quickly.
#[derive(Component, Default)]
pub struct Knockback(pub Vec2);

/// Fires at the player on its own, with a readable wind-up.
#[derive(Component)]
pub struct Shooter {
    pub cooldown: Timer,
    pub telegraph: f32,
    /// Seconds left in the current telegraph (0 = not charging).
    pub charging: f32,
    /// Shots left in the current burst and time until the next one.
    pub burst_left: u8,
    pub burst_gap: f32,
    pub volleys: u32,
}

impl Default for Shooter {
    fn default() -> Self {
        Self {
            cooldown: Timer::from_seconds(1.6, TimerMode::Once),
            telegraph: 0.45,
            charging: 0.0,
            burst_left: 0,
            burst_gap: 0.0,
            volleys: 0,
        }
    }
}

#[derive(Component)]
pub struct EnemyHealthBar {
    pub target: Entity,
}

/// Tracks kills and respawns the next wave.
#[derive(Resource, Default)]
pub struct Waves {
    pub kills: u32,
    pub respawn: Option<Timer>,
}

pub fn animate_hit_flash(
    time: Res<Time>,
    mut commands: Commands,
    palette: Res<FxPalette>,
    mut flashes: Query<(Entity, &mut HitFlash, &MeshMaterial2d<ColorMaterial>)>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    for (entity, mut flash, material_handle) in &mut flashes {
        flash.timer.tick(time.delta());

        let Some(material) = materials.get_mut(&material_handle.0) else {
            continue;
        };

        if flash.timer.is_finished() {
            material.color = flash.base;
            commands.entity(entity).remove::<HitFlash>();
            continue;
        }

        // Flash toward the configured impact colour, easing back to the base.
        let f = 1.0 - flash.timer.fraction();
        material.color = flash.base.mix(&palette.hit_flash_color(), f);
    }
}

impl Default for Enemy{
    fn default() -> Self{
        Self{
            velocity: Vec2::default(),
            hitbox_radius: 34.0,
            player_detect_dist: 700.0,
            move_speed: 110.0,
            turn_speed: 8.0,
            preferred_player_range: Vec2::new(130.0, 280.0),
            player_in_range: false,
            strafe: 1.0,
        }
    }
}

pub fn move_to_preferred_dist(
    time: Res<Time>,
    player_query: Query<&Transform, With<Player>>,
    mut enemy_query: Query<(&Transform, &mut Enemy, &mut Velocity, &mut Knockback)>
){
    let Ok(player_transform) = player_query.single() else { return; };
    let dt = time.delta_secs();

    for (enemy_transform, mut enemy, mut vel, mut knock) in enemy_query.iter_mut() {
        let pos = enemy_transform.translation.truncate();
        let away = pos - player_transform.translation.truncate();
        let dist = away.length();
        let direction = away.normalize_or_zero();

        // Each enemy strafes in its own direction around the player.
        let tangent = Vec2::new(-direction.y, direction.x) * enemy.strafe;

        let mut steer = Vec2::ZERO;
        if dist < enemy.preferred_player_range.x {
            // Too close: slide sideways while easing back, instead of
            // running straight away (which dragged a locked-on player along).
            let t = 1.0 - (dist / enemy.preferred_player_range.x).clamp(0.0, 1.0);
            steer = tangent * 0.8 + direction * (0.25 + 0.5 * t);
        } else if dist > enemy.preferred_player_range.y && dist <= enemy.player_detect_dist {
            steer = -direction;
        }

        // Soft walls: the closer to the edge, the harder it steers back to the
        // middle, so enemies never get pinned in corners.
        let edge = ARENA_HALF * 0.7;
        let over = Vec2::new(
            ((pos.x.abs() - edge) / (ARENA_HALF - edge)).clamp(0.0, 1.5) * -pos.x.signum(),
            ((pos.y.abs() - edge) / (ARENA_HALF - edge)).clamp(0.0, 1.5) * -pos.y.signum(),
        );
        steer += over * 1.6;
        // Strafing into a wall: switch circling direction.
        if over.length_squared() > 0.04 && tangent.dot(over) < 0.0 {
            enemy.strafe = -enemy.strafe;
        }
        // If being pushed into a wall, strafe out along it rather than stopping.
        if over.length_squared() > 0.0 && steer.dot(direction) > 0.0 {
            steer -= direction * steer.dot(direction) * 0.8;
        }

        let desired = steer.clamp_length_max(1.0) * enemy.move_speed;

        // Ease into the desired velocity instead of snapping.
        let base = vel.linvel - knock.0;
        let eased = base.lerp(desired, 1.0 - (-6.0 * dt).exp());
        knock.0 *= (-9.0 * dt).exp();
        vel.linvel = eased + knock.0;
    }
}

/// Wind up (glow + swell), then fire. Every third volley is a 3-shot burst.
pub fn enemy_shooting(
    time: Res<Time>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut enemy_q: Query<(&Transform, &Enemy, &mut Shooter, &Visual)>,
    mut visual_q: Query<(&MeshMaterial2d<ColorMaterial>, &mut Squash), Without<HitFlash>>,
    player_q: Query<&Transform, With<Player>>,
    mut sfx: ResMut<SfxQueue>,
) {
    let Ok(player) = player_q.single() else { return; };
    let dt = time.delta_secs();
    let player_pos = player.translation.truncate();

    for (transform, enemy, mut shooter, visual) in &mut enemy_q {
        let pos = transform.translation.truncate();
        let in_range = pos.distance(player_pos) <= enemy.player_detect_dist;

        // Burst follow-up shots.
        if shooter.burst_left > 0 {
            shooter.burst_gap -= dt;
            if shooter.burst_gap <= 0.0 {
                shooter.burst_left -= 1;
                shooter.burst_gap = 0.13;
                fire(&mut commands, &mut meshes, &mut materials, pos, player_pos);
                sfx.play_pitched(Sfx::Shoot, 1.15);
                if let Ok((_, mut squash)) = visual_q.get_mut(visual.0) {
                    squash.stretch(-0.25);
                }
            }
            continue;
        }

        if shooter.charging > 0.0 {
            shooter.charging -= dt;
            let k = 1.0 - (shooter.charging / shooter.telegraph).clamp(0.0, 1.0);
            if let Ok((mat, _)) = visual_q.get(visual.0) {
                if let Some(m) = materials.get_mut(&mat.0) {
                    // Flicker faster as the shot gets closer.
                    let flicker = 0.5 + 0.5 * (k * k * 40.0).sin();
                    m.color = ENEMY_COLOR.mix(&TELEGRAPH_COLOR, k * (0.6 + 0.4 * flicker));
                }
            }
            if let Ok((_, mut squash)) = visual_q.get_mut(visual.0) {
                squash.offset = Vec2::splat(0.18 * k);
            }

            if shooter.charging <= 0.0 {
                if let Ok((mat, mut squash)) = visual_q.get_mut(visual.0) {
                    if let Some(m) = materials.get_mut(&mat.0) {
                        m.color = ENEMY_COLOR;
                    }
                    squash.stretch(-0.35);
                }
                fire(&mut commands, &mut meshes, &mut materials, pos, player_pos);
                sfx.play(Sfx::Shoot);
                shooter.volleys += 1;
                if shooter.volleys % 3 == 0 {
                    shooter.burst_left = 2;
                    shooter.burst_gap = 0.13;
                }
            }
            continue;
        }

        if !in_range {
            continue;
        }

        shooter.cooldown.tick(time.delta());
        if shooter.cooldown.is_finished() {
            shooter.charging = shooter.telegraph;
            sfx.play(Sfx::Charge);
            let next = 1.2 + 0.25 * ((time.elapsed_secs() * 7.3).sin() + 1.0);
            shooter.cooldown = Timer::from_seconds(next, TimerMode::Once);
        }
    }
}

fn fire(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    from: Vec2,
    at: Vec2,
) {
    let direction = (at - from).normalize_or_zero();
    let start = from + direction * 40.0;
    let bullet = Bullet { direction, ..default() };
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        EnemyBullet,
        Mesh2d(meshes.add(Circle::new(9.0))),
        MeshMaterial2d(materials.add(BULLET_COLOR)),
        LifeTime(Timer::from_seconds(bullet.lifetime, TimerMode::Once)),
        Transform::from_xyz(start.x, start.y, 1.0),
        Collider::ball(9.0),
        Sensor,
        Health::default(),
        CollisionGroups::new(GROUP_ENEMY, Group::ALL),
        bullet,
        children![(
            // Soft halo so bullets read on the dark grid.
            Mesh2d(meshes.add(Circle::new(16.0))),
            MeshMaterial2d(materials.add(BULLET_COLOR.with_alpha(0.25))),
            Transform::from_xyz(0.0, 0.0, -0.1),
        )],
    ));
}

/// Debug: Space makes every enemy fire immediately.
pub fn shoot_player(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    enemy_query: Query<&Transform, With<Enemy>>,
    player_query: Query<&Transform, With<Player>>,
    keys: Res<ButtonInput<KeyCode>>,
    debug: Res<DebugMode>,
){
    if !debug.0 || !keys.just_pressed(KeyCode::KeyF) { return; }
    let Ok(player_transform) = player_query.single() else { return; };

    for transform in enemy_query.iter() {
        fire(
            &mut commands,
            &mut meshes,
            &mut materials,
            transform.translation.truncate(),
            player_transform.translation.truncate(),
        );
    }
}

pub fn draw_detect_dist(
    enemy_q: Query<(&Transform, &Enemy)>,
    player_q: Query<&Transform, (With<Player>, Without<Enemy>)>,
    mut gizmos: Gizmos,
    debug_mode: Res<DebugMode>,
) {
    if !debug_mode.0 { return;}

    let Ok(player_transform) = player_q.single() else {
        // No or Multiple players
        return;
    };

    for (enemy_transform, enemy) in enemy_q.iter() {
        // Get min dist of enemy.player_detect, and actual dist
        let pos = enemy_transform.translation.truncate();
        let dist = (pos - player_transform.translation.truncate()).length();
        let radius = f32::min(dist, enemy.player_detect_dist);

        gizmos.circle_2d(pos, radius, Color::srgb(0.7, 0.92, 0.95));

        gizmos.circle_2d(pos, enemy.preferred_player_range.x, Color::srgb(0.1, 0.1, 0.1));
        gizmos.circle_2d(pos, enemy.preferred_player_range.y, Color::srgb(0.1, 0.1, 0.1));
    }
}

pub fn detect_player_in_range(
    player_q: Query<&Transform, With<Player>>,
    mut enemy_q: Query<(&mut Transform, &mut Enemy), Without<Player>>,
    time: Res<Time>
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }

    let Some(player_transform) = player_q.iter().next() else {
        return;
    };

    let player_pos = player_transform.translation.truncate();
    let facing_axis = Vec2::Y;

    for (mut transform, mut enemy) in enemy_q.iter_mut() {
        let to_player = player_pos - transform.translation.truncate();
        let len_sq = to_player.length_squared();

        if len_sq < 1e-6 || len_sq > enemy.player_detect_dist.powi(2) {
            enemy.player_in_range = false;
            continue;
        }

        // Player is in range
        enemy.player_in_range = true;

        // Face player
        let target_rot = Quat::from_rotation_arc_2d(facing_axis, to_player.normalize());
        transform.rotation = transform.rotation.rotate_towards(target_rot, enemy.turn_speed * dt);
    }
}

pub fn spawn_enemy(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    transform: Transform
) {
    let base_enemy = Enemy {
        strafe: if transform.translation.x >= 0.0 { -1.0 } else { 1.0 },
        ..default()
    };
    let r = base_enemy.hitbox_radius;

    let visual = commands
        .spawn((
            Mesh2d(meshes.add(Circle::new(r))),
            MeshMaterial2d(materials.add(ENEMY_COLOR)),
            Transform::default(),
            Squash::default(),
            children![(
                // "Eye" so you can read which way it is aiming.
                Mesh2d(meshes.add(Triangle2d::new(
                    Vec2::new(0.0, r + 14.0),
                    Vec2::new(-10.0, r - 4.0),
                    Vec2::new(10.0, r - 4.0),
                ))),
                MeshMaterial2d(materials.add(Color::srgb(1.0, 0.75, 0.6))),
                Transform::from_xyz(0.0, 0.0, 0.1),
            )],
        ))
        .id();

    let enemy = commands.spawn((
        DespawnOnExit(GameState::Playing),
        transform,
        Visibility::default(),
        RigidBody::KinematicVelocityBased,
        GravityScale(0.0),
        Collider::ball(r),
        LockedAxes::ROTATION_LOCKED,
        Velocity::default(),
        Ccd::enabled(),
        Health::default(),
        CollisionGroups::new(GROUP_ENEMY, Group::ALL),
        Knockback::default(),
        Shooter::default(),
        Visual(visual),
        base_enemy
    )).id();
    commands.entity(visual).insert(ChildOf(enemy));

    // Small floating health bar.
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        EnemyHealthBar { target: enemy },
        Mesh2d(meshes.add(Rectangle::new(60.0, 5.0))),
        MeshMaterial2d(materials.add(Color::srgba(1.0, 1.0, 1.0, 0.15))),
        Transform::from_translation(transform.translation),
        children![(
            Mesh2d(meshes.add(Rectangle::new(60.0, 5.0))),
            MeshMaterial2d(materials.add(ENEMY_COLOR)),
            Transform::from_xyz(0.0, 0.0, 0.1),
            HealthFill,
        )],
    ));
}

#[derive(Component)]
pub struct HealthFill;

pub fn update_enemy_health_bars(
    mut commands: Commands,
    enemy_q: Query<(&Transform, &Health), With<Enemy>>,
    mut bar_q: Query<(Entity, &EnemyHealthBar, &mut Transform, &Children), Without<Enemy>>,
    mut fill_q: Query<&mut Transform, (With<HealthFill>, Without<Enemy>, Without<EnemyHealthBar>)>,
) {
    for (bar_entity, bar, mut tf, children) in &mut bar_q {
        let Ok((enemy_tf, health)) = enemy_q.get(bar.target) else {
            commands.entity(bar_entity).despawn();
            continue;
        };
        tf.translation = enemy_tf.translation + Vec3::new(0.0, -58.0, 3.0);
        let pct = (health.current as f32 / health.max as f32).clamp(0.0, 1.0);
        for child in children.iter() {
            if let Ok(mut fill) = fill_q.get_mut(child) {
                let current = fill.scale.x;
                fill.scale.x = current + (pct - current) * 0.25;
                fill.translation.x = -30.0 * (1.0 - fill.scale.x);
            }
        }
    }
}

/// Enemies at 0 HP pop in a burst; the next wave arrives shortly after.
pub fn enemy_death(
    mut commands: Commands,
    enemy_q: Query<(Entity, &Transform, &Health), With<Enemy>>,
    mut waves: ResMut<Waves>,
    mut feel: ResMut<CombatFeel>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    assets: Res<SlashAssets>,
    palette: Res<FxPalette>,
    mut sfx: ResMut<SfxQueue>,
) {
    for (entity, tf, health) in &enemy_q {
        if health.current > health.min {
            continue;
        }
        let pos = tf.translation.truncate();
        waves.kills += 1;
        sfx.play(Sfx::Explode);

        feel.punch(0.9, 0.16);
        feel.zoom_punch(0.07);
        fx.flash(pos, Vec2::Y, 2.0, 700.0, 3.2);

        let mut wave = SlashShape::shockwave();
        wave.color = palette.attack_color();
        spawn_shockwave(&mut commands, &mut meshes, &assets, pos, wave, 0.6, 0.25);
        for (i, dir) in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y].into_iter().enumerate() {
            let mut s = SlashShape::heavy();
            s.color = palette.attack_color();
            spawn_slash_cluster(&mut commands, &mut meshes, &assets, pos, dir, s, 0.3, 2, waves.kills as u64 * 31 + i as u64);
        }

        commands.entity(entity).despawn();
        if waves.respawn.is_none() {
            waves.respawn = Some(Timer::from_seconds(1.4, TimerMode::Once));
        }
    }
}

pub fn respawn_waves(
    time: Res<Time>,
    mut commands: Commands,
    mut waves: ResMut<Waves>,
    enemy_q: Query<(), With<Enemy>>,
    player_q: Query<&Transform, With<Player>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut sfx: ResMut<SfxQueue>,
) {
    let Some(timer) = waves.respawn.as_mut() else { return };
    if !timer.tick(time.delta()).is_finished() {
        return;
    }
    waves.respawn = None;
    if !enemy_q.is_empty() {
        return;
    }

    let player_y = player_q.single().map(|t| t.translation.y).unwrap_or(0.0);
    let y = if player_y < 0.0 { 240.0 } else { -240.0 };
    let count = (1 + waves.kills / 2).min(3);
    sfx.play(Sfx::Wave);
    for i in 0..count {
        let x = (i as f32 - (count - 1) as f32 * 0.5) * 220.0;
        spawn_enemy(&mut commands, &mut meshes, &mut materials, Transform::from_xyz(x, y, 0.0));
    }
}
