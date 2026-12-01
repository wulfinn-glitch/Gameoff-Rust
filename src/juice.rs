use bevy::prelude::*;

/// Global game-feel state: camera trauma, directional kick, zoom punch and a
/// hitstop timer.
#[derive(Resource, Default)]
pub struct CombatFeel {
    trauma: f32,
    hitstop: f32,
    /// Directional camera offset that springs back to zero.
    kick: Vec2,
    kick_vel: Vec2,
    /// Extra zoom-in (0 = none) that springs back.
    zoom: f32,
    zoom_vel: f32,
}

impl CombatFeel {
    /// Register an impact. `trauma` is roughly 0..1; `hitstop` is seconds of
    /// near-freeze (scaled by the real clock, not the slowed game clock).
    pub fn punch(&mut self, trauma: f32, hitstop: f32) {
        self.trauma = (self.trauma + trauma).min(1.0);
        self.hitstop = self.hitstop.max(hitstop);
    }

    /// Shove the camera along `dir` (pixels/sec of initial velocity).
    pub fn kick(&mut self, dir: Vec2, strength: f32) {
        self.kick_vel += dir.normalize_or_zero() * strength;
    }

    /// Quick zoom-in punch; `amount` ~0.02..0.08.
    pub fn zoom_punch(&mut self, amount: f32) {
        self.zoom_vel += amount * 40.0;
    }
}

/// How slow the world runs during hitstop.
const HITSTOP_SPEED: f32 = 0.03;
/// Maximum camera offset in pixels at full trauma.
const MAX_SHAKE: f32 = 22.0;
/// Maximum camera roll in radians at full trauma.
const MAX_ROLL: f32 = 0.035;
/// How quickly trauma bleeds off per real second.
const TRAUMA_DECAY: f32 = 2.4;

pub fn apply_hitstop(
    real: Res<Time<Real>>,
    mut virtual_time: ResMut<Time<Virtual>>,
    mut feel: ResMut<CombatFeel>,
) {
    if feel.hitstop > 0.0 {
        feel.hitstop = (feel.hitstop - real.delta_secs()).max(0.0);
    }

    if feel.hitstop > 0.0 {
        virtual_time.set_relative_speed(HITSTOP_SPEED);
    } else if virtual_time.relative_speed() != 1.0 {
        virtual_time.set_relative_speed(1.0);
    }
}

/// Smooth value noise in [-1, 1]; much less jittery than high-frequency sines.
fn noise(seed: f32, t: f32) -> f32 {
    let i = t.floor();
    let f = t - i;
    let h = |n: f32| ((n * 12.9898 + seed * 78.233).sin() * 43758.547).fract() * 2.0 - 1.0;
    let u = f * f * (3.0 - 2.0 * f);
    h(i) * (1.0 - u) + h(i + 1.0) * u
}

pub fn apply_camera_shake(
    real: Res<Time<Real>>,
    mut feel: ResMut<CombatFeel>,
    mut camera_q: Query<(&mut Transform, &mut Projection), With<Camera2d>>,
) {
    let dt = real.delta_secs().min(1.0 / 20.0);
    feel.trauma = (feel.trauma - dt * TRAUMA_DECAY).max(0.0);

    // Critically-damped-ish springs for the kick and zoom.
    let (k, d) = (380.0, 22.0);
    let accel = -feel.kick * k - feel.kick_vel * d;
    feel.kick_vel += accel * dt;
    let kv = feel.kick_vel;
    feel.kick += kv * dt;

    let zaccel = -feel.zoom * k - feel.zoom_vel * d;
    feel.zoom_vel += zaccel * dt;
    let zv = feel.zoom_vel;
    feel.zoom += zv * dt;

    let Ok((mut transform, mut projection)) = camera_q.single_mut() else {
        return;
    };

    let shake = feel.trauma * feel.trauma;
    let t = real.elapsed_secs() * 28.0;
    let offset = Vec2::new(noise(1.0, t), noise(2.0, t)) * MAX_SHAKE * shake + feel.kick;
    let roll = noise(3.0, t) * MAX_ROLL * shake;

    transform.translation = offset.extend(transform.translation.z);
    transform.rotation = Quat::from_rotation_z(roll);

    if let Projection::Orthographic(ortho) = projection.as_mut() {
        ortho.scale = (1.0 - feel.zoom).clamp(0.85, 1.1);
    }
}

/// Squash & stretch spring on a visual-only child. `scale` is the current
/// offset from (1, 1) along local (side, forward).
#[derive(Component, Default)]
pub struct Squash {
    pub offset: Vec2,
    pub vel: Vec2,
    /// World-space impact queued for the jelly outline (direction * strength).
    pub poke: Vec2,
}

impl Squash {
    /// Positive `forward` stretches along facing and thins the sides.
    pub fn stretch(&mut self, forward: f32) {
        self.vel += Vec2::new(-forward * 0.6, forward) * 18.0;
    }

    /// Uniform pop (e.g. a hit landing on you).
    pub fn pop(&mut self, amount: f32) {
        self.vel += Vec2::splat(amount) * 18.0;
    }

    /// Dent the jelly outline from world direction `from_dir` (pointing at
    /// the side that gets hit).
    pub fn poke_world(&mut self, from_dir: Vec2, amount: f32) {
        self.poke += from_dir.normalize_or_zero() * amount;
    }
}

pub fn animate_squash(time: Res<Time>, mut q: Query<(&mut Squash, &mut Transform)>) {
    let dt = time.delta_secs().min(1.0 / 20.0);
    if dt <= 0.0 {
        return;
    }
    for (mut s, mut tf) in &mut q {
        let accel = -s.offset * 520.0 - s.vel * 20.0;
        s.vel += accel * dt;
        let v = s.vel;
        s.offset += v * dt;
        s.offset = s.offset.clamp(Vec2::splat(-0.45), Vec2::splat(0.6));
        tf.scale = (Vec2::ONE + s.offset).extend(1.0);
    }
}
