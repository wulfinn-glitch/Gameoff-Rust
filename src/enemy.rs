use bevy::asset::{Assets, RenderAssetUsages};
use bevy::color::Color;
use bevy::math::Vec2;
use bevy::mesh::{Indices, Mesh, Mesh2d, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::sprite_render::AlphaMode2d;
use bevy_rapier2d::dynamics::{Ccd, GravityScale, LockedAxes, RigidBody, Velocity};
use bevy_rapier2d::geometry::Collider;
use bevy_rapier2d::prelude::{CollisionGroups, Group, Sensor};
use crate::bullet::*;
use crate::config::DebugMode;
use crate::grid::GridFx;
use crate::health::Health;
use crate::helpers::GROUP_ENEMY;
use crate::jelly::JellyBody;
use crate::juice::{CombatFeel, Squash};
use crate::player::{Player, PlayerAction};
use crate::posture::Posture;
use crate::fx::FxPalette;
use crate::slash::{spawn_shockwave, spawn_slash_attached, spawn_sparks, SlashAssets, SlashShape};
use crate::states::GameState;
use crate::audio::{Sfx, SfxQueue};
use crate::fonts::GameFonts;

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
pub const ENEMY_COLOR: Color = Color::srgb(1.0, 0.45, 0.5);
/// Colour an enemy glows right before it fires.
const SHOT_TELL_COLOR: Color = Color::srgb(1.0, 0.88, 0.35);
/// Colour an enemy glows before a melee swing.
const MELEE_TELL_COLOR: Color = Color::srgb(1.0, 0.15, 0.2);
const STUN_COLOR: Color = Color::srgb(0.6, 0.6, 0.75);
const BULLET_COLOR: Color = Color::srgb(1.0, 0.32, 0.35);

/// Arena half-size; enemies stay inside it.
pub const ARENA_HALF: f32 = 360.0;
/// Player bound (a little bigger: the visible area is ±400).
pub const PLAYER_BOUND: f32 = 378.0;

const SHOT_CHARGE: f32 = 0.65;
/// Fraction of the charge after which the aim stops tracking you.
const AIM_LOCK: f32 = 0.7;
/// First swing of a string gives you time to read it; follow-ups are fast.
const MELEE_WINDUP: f32 = 0.55;
const MELEE_FOLLOWUP: f32 = 0.32;
/// Perilous (unblockable) swings get a longer, louder tell.
const PERILOUS_WINDUP: f32 = 0.75;
const MELEE_TRACK: f32 = 0.5;
const MELEE_STRIKE: f32 = 0.14;
const MELEE_RECOVER: f32 = 0.45;
const MELEE_RANGE: f32 = 125.0;
const MELEE_HALF_ANGLE: f32 = 0.9;
const MELEE_TRIGGER_DIST: f32 = 175.0;
const MELEE_LUNGE: f32 = 620.0;
const MELEE_DAMAGE: i32 = 14;
/// How long a posture-broken enemy stays open for a deathblow.
const STUN_TIME: f32 = 2.2;
const PERILOUS_COLOR: Color = Color::srgb(0.85, 0.1, 1.0);

/// Brief white flash applied when an attack lands.
#[derive(Component)]
pub struct HitFlash {
    pub timer: Timer,
    pub base: Color,
}

/// Velocity added on hit, bleeding off quickly.
#[derive(Component, Default)]
pub struct Knockback(pub Vec2);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    #[default]
    Idle,
    Charging { t: f32 },
    Bursting { left: u8, gap: f32 },
    MeleeWindup { t: f32, len: f32 },
    MeleeStrike { t: f32, hit_done: bool },
    MeleeRecover { t: f32 },
    Stunned { t: f32 },
}

/// What the enemy is doing and when it may do it again.
#[derive(Component)]
pub struct Brain {
    pub mode: Mode,
    pub shot_cd: f32,
    pub melee_cd: f32,
    pub volleys: u32,
    /// Direction of the current shot / swing.
    pub aim: Vec2,
    /// Swings left in the current melee string.
    pub combo_left: u8,
    /// The current swing can't be deflected or blocked: shift!
    pub perilous: bool,
    rng: u32,
}

impl Default for Brain {
    fn default() -> Self {
        Self { mode: Mode::Idle, shot_cd: 1.4, melee_cd: 1.0, volleys: 0, aim: -Vec2::Y, combo_left: 0, perilous: false, rng: 0x1234_5678 }
    }
}

impl Brain {
    /// Hit hard enough to cancel whatever it was winding up.
    pub fn interrupt(&mut self) {
        if matches!(self.mode, Mode::Charging { .. } | Mode::MeleeWindup { .. } | Mode::Bursting { .. }) {
            self.mode = Mode::MeleeRecover { t: MELEE_RECOVER };
        }
    }

    pub fn stun(&mut self) {
        self.mode = Mode::Stunned { t: STUN_TIME };
    }

    pub fn stunned(&self) -> bool {
        matches!(self.mode, Mode::Stunned { .. })
    }

    fn roll(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng % 1000) as f32 / 1000.0
    }
}

/// Sekiro-style posture: deflects fill it fast, strikes a little. Full = broken.
#[derive(Component)]
pub struct EnemyPosture {
    pub value: f32,
    pub max: f32,
    /// Seconds since posture damage was last taken (regen waits for this).
    idle: f32,
}

impl Default for EnemyPosture {
    fn default() -> Self {
        Self { value: 0.0, max: 100.0, idle: 0.0 }
    }
}

impl EnemyPosture {
    pub fn add(&mut self, amount: f32) {
        self.value = (self.value + amount).min(self.max);
        self.idle = 0.0;
    }
}

#[derive(Component)]
pub struct PostureBar {
    target: Entity,
}

/// Regenerate posture when not pressured, and break it when full.
pub fn regen_enemy_posture(
    time: Res<Time>,
    mut commands: Commands,
    mut q: Query<(&Transform, &mut EnemyPosture, &mut Brain, &mut Knockback)>,
    mut sfx: ResMut<SfxQueue>,
    mut feel: ResMut<CombatFeel>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    assets: Res<SlashAssets>,
) {
    let dt = time.delta_secs();
    for (tf, mut p, mut brain, mut knock) in &mut q {
        if brain.stunned() {
            p.value = p.max;
            continue;
        }
        if p.value >= p.max {
            // POSTURE BREAK
            brain.stun();
            brain.combo_left = 0;
            knock.0 = Vec2::ZERO;
            let pos = tf.translation.truncate();
            sfx.play(Sfx::PostureBreak);
            feel.punch(0.7, 0.18);
            feel.zoom_punch(0.06);
            fx.flash(pos, Vec2::Y, 2.0, 600.0, 3.2);
            let mut wave = SlashShape::shockwave();
            wave.color = Color::srgb(1.0, 0.75, 0.2);
            spawn_shockwave(&mut commands, &mut meshes, &assets, pos, wave, 0.55, 0.3);
            continue;
        }
        p.idle += dt;
        if p.idle > 1.6 {
            p.value = (p.value - 9.0 * dt).max(0.0);
        }
    }
}

pub fn update_posture_bars(
    mut commands: Commands,
    enemy_q: Query<(&Transform, &EnemyPosture, &Brain), With<Enemy>>,
    mut bar_q: Query<(Entity, &PostureBar, &mut Transform, &mut Visibility, &Children), Without<Enemy>>,
    mut fill_q: Query<(&mut Transform, &MeshMaterial2d<ColorMaterial>), (Without<Enemy>, Without<PostureBar>)>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    time: Res<Time>,
) {
    for (e, bar, mut tf, mut vis, children) in &mut bar_q {
        let Ok((etf, p, brain)) = enemy_q.get(bar.target) else {
            commands.entity(e).despawn();
            continue;
        };
        let k = (p.value / p.max).clamp(0.0, 1.0);
        *vis = if k > 0.01 { Visibility::Inherited } else { Visibility::Hidden };
        tf.translation = etf.translation + Vec3::new(0.0, 50.0, 4.0);
        for child in children.iter() {
            if let Ok((mut ftf, mat)) = fill_q.get_mut(child) {
                // Fills from the centre outwards, like Sekiro.
                let cur = ftf.scale.x;
                ftf.scale.x = cur + (k - cur) * 0.3;
                if let Some(m) = materials.get_mut(&mat.0) {
                    let hot = Color::srgb(1.0, 0.85, 0.3).mix(&Color::srgb(1.0, 0.25, 0.15), k);
                    m.color = if brain.stunned() && (time.elapsed_secs() * 12.0).sin() > 0.0 { Color::WHITE } else { hot };
                }
            }
        }
    }
}

/// The telegraph shapes that belong to one enemy.
#[derive(Component)]
pub struct Telegraphs {
    aim: Entity,
    ring: Entity,
    zone: Entity,
    zone_fill: Entity,
    bang: Entity,
    eye: Entity,
}

#[derive(Component)]
pub struct EnemyHealthBar {
    pub target: Entity,
}

/// Tracks kills and respawns the next wave.
#[derive(Resource, Default)]
pub struct Waves {
    pub kills: u32,
    pub wave: u32,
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
            hitbox_radius: 32.0,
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
    mut enemy_query: Query<(&Transform, &mut Enemy, &mut Velocity, &mut Knockback, &Brain)>
){
    let Ok(player_transform) = player_query.single() else { return; };
    let dt = time.delta_secs();

    for (enemy_transform, mut enemy, mut vel, mut knock, brain) in enemy_query.iter_mut() {
        let pos = enemy_transform.translation.truncate();
        let away = pos - player_transform.translation.truncate();
        let dist = away.length();
        let direction = away.normalize_or_zero();

        knock.0 *= (-9.0 * dt).exp();

        // Melee lunge overrides steering entirely.
        if let Mode::MeleeStrike { t, .. } = brain.mode {
            let k = (t / MELEE_STRIKE).clamp(0.0, 1.0);
            vel.linvel = brain.aim * MELEE_LUNGE * (0.4 + 0.6 * k) + knock.0;
            continue;
        }

        let speed_mult = match brain.mode {
            Mode::Idle => 1.0,
            Mode::Charging { .. } | Mode::Bursting { .. } => 0.25,
            _ => 0.0,
        };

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
        } else {
            // In the comfort band: drift sideways so it never stands still.
            steer = tangent * 0.45;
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

        let desired = steer.clamp_length_max(1.0) * enemy.move_speed * speed_mult;

        // Ease into the desired velocity instead of snapping.
        let base = vel.linvel - knock.0;
        let eased = base.lerp(desired, 1.0 - (-8.0 * dt).exp());
        vel.linvel = eased + knock.0;
    }
}

/// Decide, telegraph and execute: aimed shots (with a laser tell) and a melee
/// swing (with a red danger zone) when the player gets close.
pub fn enemy_brain(
    time: Res<Time>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut enemy_q: Query<(Entity, &mut Transform, &Enemy, &mut Brain, &Visual)>,
    mut visual_q: Query<(&MeshMaterial2d<ColorMaterial>, &mut Squash), Without<HitFlash>>,
    player_q: Query<&Transform, (With<Player>, Without<Enemy>)>,
    assets: Res<SlashAssets>,
    mut sfx: ResMut<SfxQueue>,
    mut feel: ResMut<CombatFeel>,
) {
    let dt = time.delta_secs();
    let player_pos = player_q.single().map(|t| t.translation.truncate()).ok();

    for (entity, mut tf, enemy, mut brain, visual) in &mut enemy_q {
        let pos = tf.translation.truncate();
        let to_player = player_pos.map(|p| p - pos).unwrap_or(Vec2::ZERO);
        let dist = to_player.length();
        let dir_to_player = to_player.normalize_or(brain.aim);

        brain.shot_cd -= dt;
        brain.melee_cd -= dt;

        // Body tint driven by mode (skipped while a hit flash is playing).
        let mut tint = ENEMY_COLOR;
        let mut swell = 0.0;

        brain.mode = match brain.mode {
            Mode::Idle => {
                if player_pos.is_none() {
                    Mode::Idle
                } else if dist < MELEE_TRIGGER_DIST && brain.melee_cd <= 0.0 {
                    brain.aim = dir_to_player;
                    // A string of 2-3 swings; the last may be perilous.
                    brain.combo_left = 1 + (brain.roll() * 2.0) as u8;
                    brain.perilous = false;
                    sfx.play_pitched(Sfx::Charge, 0.6);
                    Mode::MeleeWindup { t: 0.0, len: MELEE_WINDUP }
                } else if dist <= enemy.player_detect_dist && brain.shot_cd <= 0.0 {
                    brain.aim = dir_to_player;
                    sfx.play(Sfx::Charge);
                    Mode::Charging { t: 0.0 }
                } else {
                    Mode::Idle
                }
            }
            Mode::Charging { t } => {
                let t = t + dt;
                let k = t / SHOT_CHARGE;
                if k < AIM_LOCK {
                    brain.aim = dir_to_player;
                }
                let flicker = 0.5 + 0.5 * (k * k * 60.0).sin();
                tint = ENEMY_COLOR.mix(&SHOT_TELL_COLOR, k * (0.6 + 0.4 * flicker));
                swell = 0.16 * k;
                if t >= SHOT_CHARGE {
                    fire(&mut commands, &mut meshes, &mut materials, pos, brain.aim, false);
                    sfx.play(Sfx::Shoot);
                    feel.punch(0.06, 0.0);
                    if let Ok((_, mut sq)) = visual_q.get_mut(visual.0) {
                        sq.stretch(-0.35);
                        sq.poke_world(brain.aim, 0.8);
                    }
                    brain.volleys += 1;
                    brain.shot_cd = 1.3 + 0.4 * ((time.elapsed_secs() * 7.3).sin() + 1.0) * 0.5;
                    if brain.volleys % 3 == 0 {
                        Mode::Bursting { left: 2, gap: 0.12 }
                    } else {
                        Mode::Idle
                    }
                } else {
                    Mode::Charging { t }
                }
            }
            Mode::Bursting { left, gap } => {
                let gap = gap - dt;
                if gap <= 0.0 {
                    // Fan the follow-ups slightly so you have to really move.
                    let spread = if left == 2 { 0.14 } else { -0.14 };
                    let dir = Vec2::from_angle(spread).rotate(brain.aim);
                    fire(&mut commands, &mut meshes, &mut materials, pos, dir, false);
                    sfx.play_pitched(Sfx::Shoot, 1.15);
                    if let Ok((_, mut sq)) = visual_q.get_mut(visual.0) {
                        sq.stretch(-0.25);
                    }
                    if left <= 1 { Mode::Idle } else { Mode::Bursting { left: left - 1, gap: 0.12 } }
                } else {
                    Mode::Bursting { left, gap }
                }
            }
            Mode::MeleeWindup { t, len } => {
                let t = t + dt;
                let k = t / len;
                if k < MELEE_TRACK {
                    brain.aim = dir_to_player;
                }
                let tell = if brain.perilous { PERILOUS_COLOR } else { MELEE_TELL_COLOR };
                tint = ENEMY_COLOR.mix(&tell, k);
                swell = 0.22 * k;
                if t >= len {
                    let mut shape = SlashShape::crescent((brain.combo_left % 2) as u8);
                    shape.color = tell;
                    shape.thickness = if brain.perilous { 24.0 } else { 17.0 };
                    shape.radius = 70.0;
                    spawn_slash_attached(&mut commands, &mut meshes, &assets, entity, shape, 0.24);
                    sfx.play_pitched(Sfx::SwingHeavy, 0.8);
                    if let Ok((_, mut sq)) = visual_q.get_mut(visual.0) {
                        sq.stretch(0.6);
                    }
                    Mode::MeleeStrike { t: MELEE_STRIKE, hit_done: false }
                } else {
                    Mode::MeleeWindup { t, len }
                }
            }
            Mode::MeleeStrike { t, hit_done } => {
                let t = t - dt;
                if t > 0.0 {
                    Mode::MeleeStrike { t, hit_done }
                } else if brain.combo_left > 0 {
                    // Next swing in the string.
                    brain.combo_left -= 1;
                    brain.perilous = brain.combo_left == 0 && brain.roll() < 0.35;
                    if brain.perilous {
                        sfx.play(Sfx::Perilous);
                        Mode::MeleeWindup { t: 0.0, len: PERILOUS_WINDUP }
                    } else {
                        Mode::MeleeWindup { t: 0.0, len: MELEE_FOLLOWUP }
                    }
                } else {
                    Mode::MeleeRecover { t: MELEE_RECOVER }
                }
            }
            Mode::MeleeRecover { t } => {
                let t = t - dt;
                if t <= 0.0 {
                    brain.melee_cd = 2.6 + ((time.elapsed_secs() * 3.1).sin() + 1.0) * 0.8;
                    brain.shot_cd = brain.shot_cd.max(0.5);
                    Mode::Idle
                } else {
                    Mode::MeleeRecover { t }
                }
            }
            Mode::Stunned { t } => {
                let t = t - dt;
                tint = ENEMY_COLOR.mix(&STUN_COLOR, 0.6);
                if t <= 0.0 {
                    brain.shot_cd = brain.shot_cd.max(0.8);
                    brain.melee_cd = brain.melee_cd.max(1.2);
                    brain.perilous = false;
                    Mode::Idle
                } else {
                    Mode::Stunned { t }
                }
            }
        };

        // Facing: locked to the swing while meleeing, dizzy wobble when stunned.
        match brain.mode {
            Mode::MeleeWindup { .. } | Mode::MeleeStrike { .. } | Mode::Charging { .. } | Mode::Bursting { .. } => {
                let target = Quat::from_rotation_arc_2d(Vec2::Y, brain.aim);
                tf.rotation = tf.rotation.rotate_towards(target, 25.0 * dt);
            }
            Mode::Stunned { t } => {
                tf.rotation = Quat::from_rotation_z((t * 14.0).sin() * 0.35) * tf.rotation;
            }
            _ => {}
        }

        if let Ok((mat, mut sq)) = visual_q.get_mut(visual.0) {
            if let Some(m) = materials.get_mut(&mat.0) {
                m.color = tint;
            }
            if swell > 0.0 {
                sq.offset = sq.offset.lerp(Vec2::splat(swell), 0.5);
            }
        }
    }
}

/// Apply a melee strike to the player. Deflect (tap Q in time) builds the
/// enemy's posture; guard (hold Q) costs yours; perilous swings must be
/// shifted through.
pub fn resolve_enemy_melee(
    mut commands: Commands,
    real: Res<Time<Real>>,
    mut enemy_q: Query<(&Transform, &mut Brain, &mut Knockback, &mut EnemyPosture), (With<Enemy>, Without<Player>)>,
    mut player_q: Query<(&Transform, &mut Player, &PlayerAction, &mut Health, &mut Posture, &Visual)>,
    mut squash_q: Query<&mut Squash>,
    mut sfx: ResMut<SfxQueue>,
    mut feel: ResMut<CombatFeel>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    assets: Res<SlashAssets>,
    palette: Res<FxPalette>,
    mut streak: ResMut<crate::player::DeflectStreak>,
) {
    let Ok((ptf, mut player, action, mut health, mut posture, pvis)) = player_q.single_mut() else { return };
    let ppos = ptf.translation.truncate();

    for (etf, mut brain, mut knock, mut eposture) in &mut enemy_q {
        let Mode::MeleeStrike { t, hit_done: false } = brain.mode else { continue };
        let epos = etf.translation.truncate();
        let to_p = ppos - epos;
        let in_reach = to_p.length() <= MELEE_RANGE + player.hitbox_radius
            && to_p.normalize_or_zero().dot(brain.aim) >= MELEE_HALF_ANGLE.cos();
        if !in_reach {
            continue;
        }
        brain.mode = Mode::MeleeStrike { t, hit_done: true };
        let dir = brain.aim;
        let contact = ppos - dir * (player.hitbox_radius + 6.0);

        if player.invuln > 0.0 {
            continue; // shifted through it
        }

        let perilous = brain.perilous;
        match action {
            PlayerAction::ParryActive if !perilous => {
                // DEFLECT
                let last = brain.combo_left == 0;
                let pitch = streak.hit(real.elapsed_secs());
                eposture.add(if last { 34.0 } else { 24.0 });
                let gain = posture.parry_gain;
                posture.gain(gain);
                knock.0 += -dir * 260.0;
                player.lunge += dir * 140.0;
                crate::player::deflect_fx(
                    &mut commands, &mut meshes, &mut materials, &assets, &palette,
                    &mut feel, &mut fx, &mut sfx, pitch, contact, -dir, last,
                );
                if let Ok(mut sq) = squash_q.get_mut(pvis.0) {
                    sq.poke_world(-dir, 1.0);
                }
            }
            PlayerAction::Block if !perilous => {
                eposture.add(6.0);
                // Guarding a heavy swing costs a lot of guard.
                let cost = posture.block_cost * 3;
                posture.spend(cost);
                player.lunge += dir * 420.0;
                sfx.play_pitched(Sfx::Block, 0.8);
                feel.punch(0.4, 0.05);
                feel.kick(dir, 260.0);
                spawn_sparks(&mut commands, &mut meshes, &mut materials, contact, -dir, 0.9, 8, 600.0, palette.parry_color(), 78);
            }
            _ => {
                health.current -= if perilous { MELEE_DAMAGE * 3 / 2 } else { MELEE_DAMAGE };
                posture.spend(crate::posture::HIT_COST * 2);
                player.lunge += dir * 700.0;
                sfx.play(Sfx::Hurt);
                sfx.play_pitched(Sfx::HitHeavy, 0.7);
                feel.punch(0.7, 0.09);
                feel.kick(dir, 480.0);
                fx.flash(ppos, dir, 1.2, 500.0, 0.8);
                if let Ok(mut sq) = squash_q.get_mut(pvis.0) {
                    sq.pop(-0.5);
                    sq.poke_world(-dir, 1.4);
                }
                commands.entity(pvis.0).insert(HitFlash {
                    timer: Timer::from_seconds(0.2, TimerMode::Once),
                    base: crate::player::PLAYER_COLOR,
                });
                spawn_sparks(&mut commands, &mut meshes, &mut materials, ppos, dir, 0.8, 10, 700.0, MELEE_TELL_COLOR, 79);
            }
        }
    }
}

/// Telegraph shapes follow their enemy and animate with its mode.
pub fn update_telegraphs(
    time: Res<Time>,
    enemy_q: Query<(&Transform, &Brain, &Telegraphs, &Enemy)>,
    mut shapes: Query<(&mut Transform, &mut Visibility, Option<&MeshMaterial2d<ColorMaterial>>), (Without<Enemy>, Without<Player>)>,
    mut texts: Query<(&mut TextColor, &mut Text2d)>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    player_q: Query<&Transform, (With<Player>, Without<Enemy>)>,
    pad: Res<crate::gamepad::PadActive>,
) {
    let now = time.elapsed_secs();
    let player_pos = player_q.single().map(|t| t.translation.truncate()).ok();

    for (etf, brain, tel, enemy) in &enemy_q {
        let pos = etf.translation.truncate();
        let r = enemy.hitbox_radius;

        let mut set = |e: Entity, visible: bool, tf: Transform, alpha: f32, color: Option<Color>| {
            if let Ok((mut t, mut v, mat)) = shapes.get_mut(e) {
                *v = if visible { Visibility::Inherited } else { Visibility::Hidden };
                if visible {
                    *t = tf;
                    if let Some(m) = mat.and_then(|m| materials.get_mut(&m.0)) {
                        if let Some(c) = color {
                            m.color = c;
                        }
                        m.color.set_alpha(alpha);
                    }
                }
            }
        };

        // Aim laser + closing ring while charging a shot.
        if let Mode::Charging { t } = brain.mode {
            let k = (t / SHOT_CHARGE).clamp(0.0, 1.0);
            let locked = k >= AIM_LOCK;
            let blink = if locked && (now * 40.0).sin() > 0.0 { 1.0 } else { 0.0 };
            let width = 1.5 + 3.0 * k;
            let len = 900.0;
            let rot = Quat::from_rotation_arc_2d(Vec2::Y, brain.aim);
            let start = pos + brain.aim * (r + 6.0);
            let center = start + brain.aim * len * 0.5;
            let color = if locked { Color::WHITE.mix(&SHOT_TELL_COLOR, 1.0 - blink) } else { SHOT_TELL_COLOR };
            set(
                tel.aim,
                true,
                Transform::from_translation(center.extend(0.5)).with_rotation(rot).with_scale(Vec3::new(width, len, 1.0)),
                0.12 + 0.55 * k,
                Some(color),
            );
            let ring_r = r * (3.2 - 2.0 * k);
            set(
                tel.ring,
                true,
                Transform::from_translation(pos.extend(3.0)).with_scale(Vec3::splat(ring_r)),
                0.25 + 0.6 * k,
                Some(SHOT_TELL_COLOR),
            );
        } else {
            set(tel.aim, false, Transform::default(), 0.0, None);
            if !brain.stunned() {
                set(tel.ring, false, Transform::default(), 0.0, None);
            }
        }

        // Danger zone that fills up before a melee swing.
        let zone = match brain.mode {
            Mode::MeleeWindup { t, len } => Some((t / len).clamp(0.0, 1.0)),
            Mode::MeleeStrike { .. } => Some(1.0),
            _ => None,
        };
        let tell = if brain.perilous { PERILOUS_COLOR } else { MELEE_TELL_COLOR };
        let mut bang: Option<(&str, f32, Color)> = None;
        if let Some(k) = zone {
            let rot = Quat::from_rotation_arc_2d(Vec2::Y, brain.aim);
            let base = Transform::from_translation(pos.extend(-1.0)).with_rotation(rot);
            let pulse = 0.5 + 0.5 * (now * if brain.perilous { 40.0 } else { 22.0 }).sin();
            set(tel.zone, true, base, 0.10 + 0.12 * pulse, Some(tell));
            set(
                tel.zone_fill,
                true,
                base.with_translation(pos.extend(-0.9)).with_scale(Vec3::splat(k.max(0.02))),
                0.25 + 0.35 * k,
                Some(tell),
            );
            // Perilous swings shout "!!" (can't deflect: SHIFT away).
            if brain.perilous && k < 1.0 {
                bang = Some(("!!", 1.3 + 0.5 * (1.0 - (k * 4.0).min(1.0)), tell));
            }
        } else {
            set(tel.zone, false, Transform::default(), 0.0, None);
            set(tel.zone_fill, false, Transform::default(), 0.0, None);
        }

        // Posture broken: pulsing red ring + "E" prompt for the deathblow.
        if brain.stunned() {
            let beat = 0.5 + 0.5 * (now * 9.0).sin();
            set(
                tel.ring,
                true,
                Transform::from_translation(pos.extend(3.0)).with_scale(Vec3::splat(r * (1.35 + 0.15 * beat))),
                0.5 + 0.4 * beat,
                Some(Color::srgb(1.0, 0.15, 0.2)),
            );
            bang = Some((crate::gamepad::key_name(pad.0, "E", "RB"), 1.0 + 0.15 * beat, Color::srgb(1.0, 0.25, 0.25)));
        }

        if let Some((label, scale, color)) = bang {
            set(
                tel.bang,
                true,
                Transform::from_translation((pos + Vec2::Y * (r + 34.0)).extend(8.0)).with_scale(Vec3::splat(scale)),
                1.0,
                None,
            );
            if let Ok((mut c, mut text)) = texts.get_mut(tel.bang) {
                c.0 = color;
                if text.0 != label {
                    text.0 = label.to_string();
                }
            }
        } else {
            set(tel.bang, false, Transform::default(), 0.0, None);
        }

        // The pupil looks at the player (local space of the rotating body).
        if let (Some(pp), Ok((mut eye_tf, _, _))) = (player_pos, shapes.get_mut(tel.eye)) {
            let world_dir = (pp - pos).normalize_or_zero();
            let local = (etf.rotation.inverse() * world_dir.extend(0.0)).truncate();
            let dizzy = if brain.stunned() { Vec2::from_angle(now * 12.0) * 3.0 } else { Vec2::ZERO };
            let target = local * 3.5 + dizzy;
            let cur = eye_tf.translation.truncate();
            eye_tf.translation = cur.lerp(target, 0.35).extend(0.2);
        }
    }
}

/// Bullet look: hot core, coloured body, soft halo and a fading streak.
pub fn fire(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    from: Vec2,
    direction: Vec2,
    player_owned: bool,
) {
    let direction = direction.normalize_or(Vec2::Y);
    let start = from + direction * 40.0;
    let color = if player_owned { Color::srgb(0.45, 1.0, 0.9) } else { BULLET_COLOR };
    let bullet = Bullet {
        direction,
        speed: if player_owned { 950.0 } else { 430.0 },
        lifetime: if player_owned { 1.5 } else { 3.0 },
        ..default()
    };
    let blend = |c: Color| ColorMaterial { color: c, alpha_mode: AlphaMode2d::Blend, ..default() };

    let mut e = commands.spawn((
        DespawnOnExit(GameState::Playing),
        Mesh2d(meshes.add(Capsule2d::new(6.0, 12.0))),
        MeshMaterial2d(materials.add(color)),
        LifeTime(Timer::from_seconds(bullet.lifetime, TimerMode::Once)),
        Transform::from_xyz(start.x, start.y, 1.0)
            .with_rotation(Quat::from_rotation_arc_2d(Vec2::Y, direction)),
        BulletPulse,
        bullet,
        children![
            (
                Mesh2d(meshes.add(Capsule2d::new(3.0, 8.0))),
                MeshMaterial2d(materials.add(Color::srgb(1.0, 0.97, 0.9))),
                Transform::from_xyz(0.0, 2.0, 0.1),
            ),
            (
                Mesh2d(meshes.add(Circle::new(17.0))),
                MeshMaterial2d(materials.add(blend(color.with_alpha(0.18)))),
                Transform::from_xyz(0.0, 0.0, -0.2),
            ),
            (
                Mesh2d(meshes.add(streak_mesh(color, if player_owned { 70.0 } else { 46.0 }))),
                MeshMaterial2d(materials.add(blend(Color::WHITE))),
                Transform::from_xyz(0.0, 0.0, -0.1),
            ),
        ],
    ));
    if player_owned {
        e.insert(PlayerBullet);
    } else {
        e.insert((
            EnemyBullet,
            Collider::ball(8.0),
            Sensor,
            Health::default(),
            CollisionGroups::new(GROUP_ENEMY, Group::ALL),
        ));
    }
}

/// A tapered trail behind the bullet, fading to nothing (vertex alpha).
fn streak_mesh(color: Color, length: f32) -> Mesh {
    let c = color.to_linear();
    let head = [c.red, c.green, c.blue, 0.75];
    let tail = [c.red, c.green, c.blue, 0.0];
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[-6.0, 0.0, 0.0], [6.0, 0.0, 0.0], [0.0, -length, 0.0]],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![head, head, tail]);
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    mesh
}

/// Bullets throb slightly so they read as dangerous.
#[derive(Component)]
pub struct BulletPulse;

pub fn pulse_bullets(time: Res<Time>, mut q: Query<&mut Transform, With<BulletPulse>>) {
    let t = time.elapsed_secs();
    for mut tf in &mut q {
        let s = 1.0 + 0.12 * (t * 30.0).sin();
        tf.scale = Vec3::new(s, 1.0 + 0.08 * (t * 30.0).cos(), 1.0);
    }
}

/// Parried bullets fly back and hurt enemies.
#[derive(Component)]
pub struct PlayerBullet;

pub fn player_bullet_hits(
    mut commands: Commands,
    bullets: Query<(Entity, &Transform, &Bullet), With<PlayerBullet>>,
    mut enemies: Query<(&Transform, &Enemy, &mut Health, &mut Knockback, &mut Brain, &Visual, &mut EnemyPosture), Without<PlayerBullet>>,
    mut squash_q: Query<&mut Squash>,
    mut sfx: ResMut<SfxQueue>,
    mut feel: ResMut<CombatFeel>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    palette: Res<FxPalette>,
) {
    for (be, btf, bullet) in &bullets {
        let bpos = btf.translation.truncate();
        for (etf, enemy, mut health, mut knock, mut brain, vis, mut posture) in &mut enemies {
            let epos = etf.translation.truncate();
            if bpos.distance(epos) > enemy.hitbox_radius + 10.0 {
                continue;
            }
            // Your own deflected shot: mostly posture damage.
            health.current -= 8;
            posture.add(30.0);
            knock.0 += bullet.direction * 520.0;
            brain.interrupt();
            sfx.play(Sfx::HitHeavy);
            feel.punch(0.5, 0.09);
            feel.kick(bullet.direction, 360.0);
            fx.flash(epos, bullet.direction, 1.4, 520.0, 0.8);
            spawn_sparks(&mut commands, &mut meshes, &mut materials, epos, bullet.direction, 1.0, 14, 850.0, palette.parry_color(), be.to_bits());
            if let Ok(mut sq) = squash_q.get_mut(vis.0) {
                sq.stretch(-0.5);
                sq.poke_world(-bullet.direction, 1.6);
            }
            commands.entity(vis.0).insert(HitFlash {
                timer: Timer::from_seconds(0.14, TimerMode::Once),
                base: ENEMY_COLOR,
            });
            commands.entity(be).despawn();
            break;
        }
    }
}

/// Debug: F makes every enemy fire immediately.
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
        let from = transform.translation.truncate();
        let dir = player_transform.translation.truncate() - from;
        fire(&mut commands, &mut meshes, &mut materials, from, dir, false);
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
    mut enemy_q: Query<(&mut Transform, &mut Enemy, &Brain), Without<Player>>,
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

    for (mut transform, mut enemy, brain) in enemy_q.iter_mut() {
        let to_player = player_pos - transform.translation.truncate();
        let len_sq = to_player.length_squared();

        if len_sq < 1e-6 || len_sq > enemy.player_detect_dist.powi(2) {
            enemy.player_in_range = false;
            continue;
        }

        // Player is in range
        enemy.player_in_range = true;

        // Face player (the brain owns facing while attacking or stunned).
        if !matches!(brain.mode, Mode::Idle | Mode::MeleeRecover { .. }) {
            continue;
        }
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
    let blend = |c: Color| ColorMaterial { color: c, alpha_mode: AlphaMode2d::Blend, ..default() };

    let (jelly, jelly_mesh) = JellyBody::new(r, meshes, transform.translation.x * 0.37);
    let pupil = commands
        .spawn((
            Mesh2d(meshes.add(Circle::new(5.0))),
            MeshMaterial2d(materials.add(Color::srgb(0.12, 0.05, 0.1))),
            Transform::from_xyz(0.0, 0.0, 0.2),
        ))
        .id();
    let eye = commands
        .spawn((
            Mesh2d(meshes.add(Circle::new(10.5))),
            MeshMaterial2d(materials.add(Color::srgb(1.0, 0.97, 0.95))),
            Transform::from_xyz(0.0, r * 0.38, 0.1),
        ))
        .add_child(pupil)
        .id();
    let visual = commands
        .spawn((
            jelly_mesh,
            jelly,
            MeshMaterial2d(materials.add(ENEMY_COLOR)),
            Transform::default(),
            Squash::default(),
        ))
        .add_child(eye)
        .id();

    // Telegraph shapes live in world space and are positioned each frame.
    let scoped = DespawnOnExit(GameState::Playing);
    let aim = commands.spawn((
        scoped.clone(),
        Mesh2d(meshes.add(Rectangle::new(1.0, 1.0))),
        MeshMaterial2d(materials.add(blend(SHOT_TELL_COLOR.with_alpha(0.0)))),
        Transform::default(),
        Visibility::Hidden,
    )).id();
    let ring = commands.spawn((
        scoped.clone(),
        Mesh2d(meshes.add(Annulus::new(0.9, 1.0))),
        MeshMaterial2d(materials.add(blend(SHOT_TELL_COLOR.with_alpha(0.0)))),
        Transform::default(),
        Visibility::Hidden,
    )).id();
    let zone = commands.spawn((
        scoped.clone(),
        Mesh2d(meshes.add(CircularSector::new(MELEE_RANGE + 20.0, MELEE_HALF_ANGLE))),
        MeshMaterial2d(materials.add(blend(MELEE_TELL_COLOR.with_alpha(0.0)))),
        Transform::default(),
        Visibility::Hidden,
    )).id();
    let zone_fill = commands.spawn((
        scoped.clone(),
        Mesh2d(meshes.add(CircularSector::new(MELEE_RANGE + 20.0, MELEE_HALF_ANGLE))),
        MeshMaterial2d(materials.add(blend(MELEE_TELL_COLOR.with_alpha(0.0)))),
        Transform::default(),
        Visibility::Hidden,
    )).id();
    let bang = commands.spawn((
        scoped.clone(),
        Text2d::new("!"),
        TextFont::from_font_size(40.0),
        TextColor(MELEE_TELL_COLOR),
        Transform::default(),
        Visibility::Hidden,
    )).id();

    let enemy = commands.spawn((
        scoped.clone(),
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
    )).insert((
        EnemyPosture::default(),
        Brain { rng: (transform.translation.x.abs() as u32).wrapping_mul(2654435761) | 1, ..default() },
        Visual(visual),
        Telegraphs { aim, ring, zone, zone_fill, bang, eye: pupil },
        base_enemy,
    )).id();
    commands.entity(visual).insert(ChildOf(enemy));

    // Posture bar above (fills from the centre, Sekiro-style).
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        PostureBar { target: enemy },
        Mesh2d(meshes.add(Rectangle::new(64.0, 5.0))),
        MeshMaterial2d(materials.add(blend(Color::srgba(0.0, 0.0, 0.0, 0.45)))),
        Transform::from_translation(transform.translation),
        Visibility::Hidden,
        children![(
            Mesh2d(meshes.add(Rectangle::new(64.0, 5.0))),
            MeshMaterial2d(materials.add(Color::srgb(1.0, 0.85, 0.3))),
            Transform::from_xyz(0.0, 0.0, 0.1).with_scale(Vec3::new(0.0, 1.0, 1.0)),
        )],
    ));

    // Small floating health bar (only shown once damaged).
    commands.spawn((
        scoped,
        EnemyHealthBar { target: enemy },
        Mesh2d(meshes.add(Rectangle::new(56.0, 4.0))),
        MeshMaterial2d(materials.add(blend(Color::srgba(1.0, 1.0, 1.0, 0.15)))),
        Transform::from_translation(transform.translation),
        Visibility::Hidden,
        children![(
            Mesh2d(meshes.add(Rectangle::new(56.0, 4.0))),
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
    mut bar_q: Query<(Entity, &EnemyHealthBar, &mut Transform, &mut Visibility, &Children), Without<Enemy>>,
    mut fill_q: Query<&mut Transform, (With<HealthFill>, Without<Enemy>, Without<EnemyHealthBar>)>,
) {
    for (bar_entity, bar, mut tf, mut vis, children) in &mut bar_q {
        let Ok((enemy_tf, health)) = enemy_q.get(bar.target) else {
            commands.entity(bar_entity).despawn();
            continue;
        };
        *vis = if health.current < health.max { Visibility::Inherited } else { Visibility::Hidden };
        tf.translation = enemy_tf.translation + Vec3::new(0.0, -52.0, 3.0);
        let pct = (health.current as f32 / health.max as f32).clamp(0.0, 1.0);
        for child in children.iter() {
            if let Ok(mut fill) = fill_q.get_mut(child) {
                let current = fill.scale.x;
                fill.scale.x = current + (pct - current) * 0.25;
                fill.translation.x = -28.0 * (1.0 - fill.scale.x);
            }
        }
    }
}

/// Enemies at 0 HP pop in a burst; the next wave arrives shortly after.
pub fn enemy_death(
    mut commands: Commands,
    enemy_q: Query<(Entity, &Transform, &Health, &Telegraphs), With<Enemy>>,
    mut waves: ResMut<Waves>,
    mut feel: ResMut<CombatFeel>,
    mut fx: ResMut<GridFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    assets: Res<SlashAssets>,
    palette: Res<FxPalette>,
    mut sfx: ResMut<SfxQueue>,
) {
    for (entity, tf, health, tel) in &enemy_q {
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
        spawn_sparks(&mut commands, &mut meshes, &mut materials, pos, Vec2::Y, std::f32::consts::PI, 28, 1000.0, ENEMY_COLOR, waves.kills as u64 * 31);
        spawn_sparks(&mut commands, &mut meshes, &mut materials, pos, Vec2::X, std::f32::consts::PI, 16, 700.0, palette.spark_color(), waves.kills as u64 * 57);
        // Goo blobs that splat outward.
        for i in 0..7 {
            let a = i as f32 / 7.0 * std::f32::consts::TAU + waves.kills as f32;
            let dir = Vec2::from_angle(a);
            commands.spawn((
                DespawnOnExit(GameState::Playing),
                Mesh2d(meshes.add(Circle::new(6.0 + (i % 3) as f32 * 3.0))),
                MeshMaterial2d(materials.add(ColorMaterial { color: ENEMY_COLOR, alpha_mode: AlphaMode2d::Blend, ..default() })),
                Transform::from_translation(pos.extend(2.0)),
                Goo { vel: dir * (260.0 + (i * 53 % 200) as f32), timer: Timer::from_seconds(0.6, TimerMode::Once) },
            ));
        }

        for e in [tel.aim, tel.ring, tel.zone, tel.zone_fill, tel.bang] {
            commands.entity(e).despawn();
        }
        commands.entity(entity).despawn();
        if waves.respawn.is_none() {
            waves.respawn = Some(Timer::from_seconds(1.6, TimerMode::Once));
        }
    }
}

#[derive(Component)]
pub struct Goo {
    vel: Vec2,
    timer: Timer,
}

pub fn animate_goo(
    time: Res<Time>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut Goo, &mut Transform, &MeshMaterial2d<ColorMaterial>)>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let dt = time.delta_secs();
    for (e, mut g, mut tf, mat) in &mut q {
        g.timer.tick(time.delta());
        let v = g.vel;
        tf.translation += (v * dt).extend(0.0);
        g.vel *= (-6.0 * dt).exp();
        let k = 1.0 - g.timer.fraction();
        // Squish flat as it slows, like it splatted.
        let speed = v.length() / 400.0;
        tf.rotation = Quat::from_rotation_z(v.to_angle());
        tf.scale = Vec3::new(1.0 + speed * 0.8, (1.0 - speed * 0.3).max(0.5), 1.0) * (0.4 + 0.6 * k);
        if let Some(m) = materials.get_mut(&mat.0) {
            m.color.set_alpha(k);
        }
        if g.timer.is_finished() {
            commands.entity(e).despawn();
        }
    }
}

#[derive(Component)]
pub struct WaveBanner(Timer);

pub fn respawn_waves(
    time: Res<Time>,
    mut commands: Commands,
    mut waves: ResMut<Waves>,
    enemy_q: Query<(), With<Enemy>>,
    player_q: Query<&Transform, With<Player>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut sfx: ResMut<SfxQueue>,
    fonts: Res<GameFonts>,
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
    waves.wave += 1;
    let count = (1 + waves.kills / 2).min(3);
    sfx.play(Sfx::Wave);
    for i in 0..count {
        let x = (i as f32 - (count - 1) as f32 * 0.5) * 220.0;
        spawn_enemy(&mut commands, &mut meshes, &mut materials, Transform::from_xyz(x, y, 0.0));
    }
    spawn_wave_banner(&mut commands, &fonts, waves.wave);
}

pub fn spawn_wave_banner(commands: &mut Commands, fonts: &GameFonts, wave: u32) {
    commands.spawn((
        DespawnOnExit(GameState::Playing),
        WaveBanner(Timer::from_seconds(1.4, TimerMode::Once)),
        Text::new(format!("WAVE {wave}")),
        TextFont::from_font_size(54.0).with_font(fonts.title.clone()),
        TextColor(Color::srgb(1.0, 0.85, 0.4)),
        TextLayout::new_with_justify(Justify::Center),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(18.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        UiTransform::default(),
    ));
}

pub fn animate_wave_banner(
    time: Res<Time>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut WaveBanner, &mut TextColor, &mut UiTransform)>,
) {
    for (e, mut b, mut color, mut tf) in &mut q {
        b.0.tick(time.delta());
        let t = b.0.fraction();
        // Slam in, hold, fade.
        let s = if t < 0.12 { 1.8 - 0.8 * (t / 0.12) } else { 1.0 };
        tf.scale = Vec2::splat(s);
        color.0.set_alpha(if t > 0.7 { 1.0 - (t - 0.7) / 0.3 } else { 1.0 });
        if b.0.is_finished() {
            commands.entity(e).despawn();
        }
    }
}

#[derive(Component)]
pub struct KillCounter;

pub fn update_kill_counter(waves: Res<Waves>, mut q: Query<&mut Text, With<KillCounter>>) {
    if !waves.is_changed() {
        return;
    }
    for mut text in &mut q {
        **text = format!("WAVE {}   KILLS {}", waves.wave.max(1), waves.kills);
    }
}

/// Subtle arena border so you know where the walls are.
pub fn draw_arena(mut gizmos: Gizmos, palette: Res<FxPalette>) {
    let c = palette.grid_impact_color().with_alpha(0.35);
    gizmos.rect_2d(Isometry2d::IDENTITY, Vec2::splat(PLAYER_BOUND * 2.0 + 24.0), c);
}

/// Keep the player inside the arena without killing their momentum along it.
pub fn confine_player(mut q: Query<(&Transform, &mut Velocity), With<Player>>) {
    for (tf, mut vel) in &mut q {
        let p = tf.translation.truncate();
        if p.x.abs() > PLAYER_BOUND && vel.linvel.x * p.x > 0.0 { vel.linvel.x = 0.0; }
        if p.y.abs() > PLAYER_BOUND && vel.linvel.y * p.y > 0.0 { vel.linvel.y = 0.0; }
    }
}
