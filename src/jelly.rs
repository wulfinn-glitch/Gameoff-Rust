//! Soft, squishy blob bodies. Purely visual: the collider underneath stays a
//! perfect circle, so the controls stay exactly as tight as before.
//!
//! The outline is a ring of springs. Movement stretches the blob along its
//! velocity, impacts dent it, and it settles back with a wobble.

use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy_rapier2d::prelude::Velocity;

use crate::juice::Squash;

const POINTS: usize = 32;
const RIM: f32 = 3.5;

#[derive(Component)]
pub struct JellyBody {
    pub radius: f32,
    offsets: [f32; POINTS],
    vels: [f32; POINTS],
    mesh: Handle<Mesh>,
    seed: f32,
    /// How much speed stretches the body (0..1).
    pub stretchiness: f32,
}

impl JellyBody {
    /// Create the body and its mesh. Insert the returned bundle on the
    /// visual entity together with a `MeshMaterial2d`.
    pub fn new(radius: f32, meshes: &mut Assets<Mesh>, seed: f32) -> (Self, Mesh2d) {
        let body = Self {
            radius,
            offsets: [0.0; POINTS],
            vels: [0.0; POINTS],
            mesh: Handle::default(),
            seed,
            stretchiness: 1.0,
        };
        let mesh = meshes.add(build(&body, 0.0));
        let body = Self { mesh: mesh.clone(), ..body };
        (body, Mesh2d(mesh))
    }

    /// Dent the side facing `local_dir`; the sides bulge to keep volume.
    pub fn poke(&mut self, local_dir: Vec2, amount: f32) {
        let Some(dir) = local_dir.try_normalize() else {
            // No direction: uniform wobble.
            for (i, v) in self.vels.iter_mut().enumerate() {
                *v += amount * if i % 2 == 0 { 1.0 } else { -1.0 } * 40.0;
            }
            return;
        };
        for i in 0..POINTS {
            let d = vertex_dir(i).dot(dir);
            let push = if d > 0.0 { -d * d } else { 0.0 } + (1.0 - d.abs()) * 0.45;
            self.vels[i] += push * amount * 220.0;
        }
    }
}

fn vertex_dir(i: usize) -> Vec2 {
    Vec2::from_angle(i as f32 / POINTS as f32 * TAU)
}

pub fn animate_jelly(
    time: Res<Time>,
    mut bodies: Query<(&mut JellyBody, &ChildOf, Option<&mut Squash>)>,
    parents: Query<(&GlobalTransform, Option<&Velocity>)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let dt = time.delta_secs().min(1.0 / 30.0);
    if dt <= 0.0 {
        return;
    }
    let t = time.elapsed_secs();

    for (mut body, child_of, squash) in &mut bodies {
        let (rot, vel) = parents
            .get(child_of.parent())
            .map(|(gt, v)| {
                (gt.to_scale_rotation_translation().1, v.map(|v| v.linvel).unwrap_or(Vec2::ZERO))
            })
            .unwrap_or((Quat::IDENTITY, Vec2::ZERO));
        let inv = rot.inverse();

        // Consume impacts queued on the Squash component (world space).
        if let Some(mut squash) = squash {
            let poke = std::mem::take(&mut squash.poke);
            if poke.length_squared() > 1e-6 {
                let local = (inv * poke.extend(0.0)).truncate();
                body.poke(local, poke.length());
            }
        }

        let local_vel = (inv * vel.extend(0.0)).truncate();
        let speed = local_vel.length();
        let vdir = local_vel.normalize_or_zero();
        let stretch = (speed / 900.0).min(0.35) * body.radius * body.stretchiness;

        let r = body.radius;
        let seed = body.seed;
        for i in 0..POINTS {
            let dir = vertex_dir(i);
            let along = dir.dot(vdir);
            // Long along the motion, a bit thinner across it.
            let target = stretch * (along * along - 0.4)
                // Gentle idle breathing so it always feels alive.
                + r * 0.03 * (t * 2.6 + seed + i as f32 * 0.9).sin() * (t * 1.3 + seed).cos();
            let k = 260.0;
            let c = 9.0;
            let acc = -(body.offsets[i] - target) * k - body.vels[i] * c;
            body.vels[i] += acc * dt;
            body.offsets[i] += body.vels[i] * dt;
            body.offsets[i] = body.offsets[i].clamp(-r * 0.45, r * 0.55);
        }

        // Neighbour smoothing keeps the outline round-ish instead of spiky.
        let snapshot = body.offsets;
        for i in 0..POINTS {
            let a = snapshot[(i + POINTS - 1) % POINTS];
            let b = snapshot[(i + 1) % POINTS];
            body.offsets[i] = snapshot[i] * 0.6 + (a + b) * 0.2;
        }

        if let Some(mesh) = meshes.get_mut(&body.mesh) {
            *mesh = build(&body, t);
        }
    }
}

/// Triangle fan with a soft centre-to-rim shade and a darker outline band.
/// Vertex colours multiply the material colour, so hit flashes still work.
fn build(body: &JellyBody, _t: f32) -> Mesh {
    let mut positions = Vec::with_capacity(1 + POINTS * 2);
    let mut colors = Vec::with_capacity(1 + POINTS * 2);
    let mut indices = Vec::with_capacity(POINTS * 9);

    // Highlight sits slightly up-left of centre for a soft 3D look.
    positions.push([-body.radius * 0.18, body.radius * 0.2, 0.0]);
    colors.push([1.0, 1.0, 1.0, 1.0]);

    for i in 0..POINTS {
        let dir = vertex_dir(i);
        let r = body.radius + body.offsets[i];
        let inner = dir * (r - RIM);
        let outer = dir * r;
        positions.push([inner.x, inner.y, 0.0]);
        colors.push([0.8, 0.8, 0.82, 1.0]);
        positions.push([outer.x, outer.y, 0.0]);
        colors.push([0.42, 0.42, 0.48, 1.0]);
    }

    for i in 0..POINTS {
        let j = (i + 1) % POINTS;
        let (ii, io) = (1 + i as u32 * 2, 2 + i as u32 * 2);
        let (ji, jo) = (1 + j as u32 * 2, 2 + j as u32 * 2);
        indices.extend_from_slice(&[0, ii, ji]);
        indices.extend_from_slice(&[ii, io, ji, ji, io, jo]);
    }

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, VertexAttributeValues::Float32x3(positions));
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, VertexAttributeValues::Float32x4(colors));
    mesh.insert_indices(Indices::U32(indices));
    mesh
}
