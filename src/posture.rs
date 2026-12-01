//! The player's guard meter (Sekiro-style posture used as stamina).
//! Shifting and striking spend it, guarding drains it, deflecting refills it.
//! Empty = guard broken: staggered and wide open for a moment.

use bevy::prelude::*;

#[derive(Component)]
pub struct Posture{
    pub current: i32,
    pub max: i32,
    pub min: i32,
    pub block_cost: i32,
    pub parry_gain: i32,
    /// Seconds since guard was last spent (regen waits a moment).
    pub since_spent: f32,
    /// Seconds the bar flashes red after a failed (unaffordable) action.
    pub denied: f32,
    acc: f32,
}

#[derive(Component)]
pub struct PostureBar;

/// Guard costs.
pub const SHIFT_COST: i32 = 230;
pub const STRIKE_COST: i32 = 70;
pub const HIT_COST: i32 = 120;
/// Regen per second once you stop spending, and how long that takes to start.
const REGEN: f32 = 420.0;
const REGEN_DELAY: f32 = 0.65;

impl Default for Posture {
    fn default() -> Self{
        Self {
            current: 1000,
            max: 1000,
            min: 0,
            block_cost: 160,
            parry_gain: 140,
            since_spent: 10.0,
            denied: 0.0,
            acc: 0.0,
        }
    }
}

impl Posture {
    pub fn can_afford(&self, cost: i32) -> bool {
        self.current >= cost
    }

    pub fn spend(&mut self, cost: i32) {
        self.current = (self.current - cost).max(self.min);
        self.since_spent = 0.0;
    }

    pub fn gain(&mut self, amount: i32) {
        self.current = (self.current + amount).min(self.max);
    }

    pub fn deny(&mut self) {
        self.denied = 0.35;
    }
}

pub fn recover_posture(
    mut query: Query<&mut Posture>,
    time: Res<Time>,
){
    let dt = time.delta_secs();
    for mut posture in &mut query {
        posture.since_spent += dt;
        posture.denied = (posture.denied - dt).max(0.0);
        if posture.current >= posture.max || posture.since_spent < REGEN_DELAY {
            continue;
        }
        posture.acc += REGEN * dt;
        let whole = posture.acc.floor();
        posture.acc -= whole;
        posture.current = (posture.current + whole as i32).min(posture.max);
    }
}
