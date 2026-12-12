//! Four effects systems that were missing from the SOP library: a material
//! point method (MPM) snow/sand solver, a tetrahedral FEM soft body, a crowd
//! steering solver and an automatic rig with linear blend skinning.
//!
//! Every solver is deterministic. The state at time `t` is rebuilt from t = 0
//! with fixed substeps, so scrubbing and playback give the same result every
//! time. They write ordinary `Geometry` points or triangles, so the rest of the
//! SOP library can consume their output without a second mesh type.

use glam::{Mat3, Vec2, Vec3};

use crate::geometry::{self, Geometry};

fn hash01(mut value: u32, seed: u32) -> f32 {
    value = value.wrapping_add(seed).wrapping_mul(0x9e37_79b9);
    value ^= value >> 16;
    value = value.wrapping_mul(0x85eb_ca6b);
    value ^= value >> 13;
    (value & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

fn finite(value: Vec3) -> Vec3 {
    Vec3::new(
        if value.x.is_finite() { value.x } else { 0.0 },
        if value.y.is_finite() { value.y } else { 0.0 },
        if value.z.is_finite() { value.z } else { 0.0 },
    )
    .clamp(Vec3::splat(-1_000.0), Vec3::splat(1_000.0))
}

// ---- MPM ------------------------------------------------------------------

struct MpmParticle {
    x: Vec3,
    v: Vec3,
    /// Deformation gradient, identity at rest.
    f: Mat3,
    /// Plastic volume change, kept for the snow hardening term.
    jp: f32,
}

/// Quadratic B-spline weights and the cell they start at. Three cells per axis.
fn quadratic(value: f32, cell: f32) -> (i32, [f32; 3], [f32; 3]) {
    let grid = value / cell;
    let base = grid.floor() as i32 - 1;
    let mut weights = [0.0f32; 3];
    let mut derivative = [0.0f32; 3];
    for (index, slot) in weights.iter_mut().enumerate() {
        let d = grid - (base + index as i32) as f32;
        // The kernel is symmetric: |d| < 0.5 is the quadratic centre and
        // |d| >= 0.5 is the falling tail. Using `d < 0.5` on the negative
        // side put the tail on the wrong branch, so the three weights did
        // not sum to one and particles gained energy every step.
        let distance = d.abs();
        if distance < 0.5 {
            *slot = 0.75 - d * d;
            derivative[index] = -2.0 * d;
        } else {
            let edge = 1.5 - distance;
            *slot = 0.5 * edge * edge;
            derivative[index] = -d.signum() * edge;
        }
    }
    (base, weights, derivative)
}

/// A material point method solver. Particles carry mass and a deformation
/// gradient; momentum and elastic force transfer to a staggered grid, the grid
/// integrates gravity and floor friction, and the particles advect back from
/// the grid. `material` 0 is snow (fixed corotated elasticity with plastic
/// volume) and 1 is sand (volume-clamped, high-friction granular flow).
pub fn mpm(
    time: f32,
    resolution: u32,
    particles: u32,
    gravity: f32,
    material: usize,
    strength: f32,
    size: f32,
    seed: u32,
) -> Geometry {
    let resolution = resolution.clamp(8, 48) as usize;
    let count = particles.clamp(16, 20_000) as usize;
    let size = size.clamp(0.2, 20.0);
    let cell = size / resolution as f32;
    let cells = resolution + 2;
    let origin = Vec3::new(-size * 0.5 - cell, -cell, -size * 0.5 - cell);
    let mut particles = Vec::with_capacity(count);
    let block = size * 0.32;
    let center = Vec3::new(0.0, size * 0.55, 0.0);
    for index in 0..count {
        let u = hash01(index as u32, seed) - 0.5;
        let v = hash01(index as u32, seed ^ 0x51ed_270b) - 0.5;
        let w = hash01(index as u32, seed ^ 0x9e37_79b9) - 0.5;
        particles.push(MpmParticle {
            x: center + Vec3::new(u, v, w) * block,
            v: Vec3::ZERO,
            f: Mat3::IDENTITY,
            jp: 1.0,
        });
    }
    if time > 0.0 {
        let frames = (time * 60.0).round().clamp(0.0, 240.0) as usize;
        // The particle mass is the cell volume, so the elastic wave speed is
        // resolution independent. Sixteen substeps keep the explicit grid
        // update below the CFL limit at the stiffest allowed strength.
        let substeps = 16usize;
        let dt = 1.0 / 60.0 / substeps as f32;
        // The explicit grid update is stable in a narrow stiffness band with
        // the default 16 substeps. The strength slider stays honest by mapping
        // its 0..2 range into that stable band instead of pretending to reach
        // Houdini's implicit snow stiffness.
        let mu = strength.clamp(0.0, 2.0) * 5.0;
        let lambda = mu * 2.0;
        let mut mass = vec![0.0f32; cells * cells * cells];
        let mut momentum = vec![Vec3::ZERO; cells * cells * cells];
        let mut force = vec![Vec3::ZERO; cells * cells * cells];
        let mut velocity = vec![Vec3::ZERO; cells * cells * cells];
        for _ in 0..frames {
            for _ in 0..substeps {
                mass.fill(0.0);
                momentum.fill(Vec3::ZERO);
                force.fill(Vec3::ZERO);
                velocity.fill(Vec3::ZERO);

                // Particle to grid: mass, momentum and elastic force. The
                // particle mass is the cell volume, so strength and gravity
                // do not change when only the resolution changes.
                let particle_mass = cell * cell * cell;
                for particle in &mut particles {
                    if !particle.f.is_finite() {
                        particle.f = Mat3::IDENTITY;
                        particle.jp = 1.0;
                    }
                    // A collapsed or exploded deformation gradient makes the
                    // inverse and the stress unbounded. Clamp the volume
                    // before the inverse, then let the plastic return map
                    // relax the rest shape.
                    let determinant = particle.f.determinant();
                    if determinant < 0.2 || determinant > 4.0 {
                        let target = determinant.clamp(0.2, 4.0);
                        particle.f *= (target / determinant.max(1e-6)).cbrt();
                    }
                    // The grid array starts at `origin`, so the B-spline is
                    // evaluated in grid-local space. Using world coordinates
                    // put every negative axis outside the array.
                    let local = particle.x - origin;
                    let (bx, wx, dx) = quadratic(local.x, cell);
                    let (by, wy, dy) = quadratic(local.y, cell);
                    let (bz, wz, dz) = quadratic(local.z, cell);
                    let j = particle.f.determinant().max(0.1);
                    let rotation = Mat3::from_quat(glam::Quat::from_mat3(&particle.f));
                    let inverse_t = particle.f.inverse().transpose();
                    let stress =
                        (particle.f - rotation) * (2.0 * mu) + inverse_t * (lambda * (j - 1.0) * j);
                    let volume = particle_mass;
                    for i in 0..3 {
                        let x = bx + i as i32;
                        if x < 0 || x >= cells as i32 {
                            continue;
                        }
                        for jj in 0..3 {
                            let y = by + jj as i32;
                            if y < 0 || y >= cells as i32 {
                                continue;
                            }
                            for k in 0..3 {
                                let z = bz + k as i32;
                                if z < 0 || z >= cells as i32 {
                                    continue;
                                }
                                let weight = wx[i] * wy[jj] * wz[k];
                                if weight <= 0.0 {
                                    continue;
                                }
                                let index = (z as usize * cells + y as usize) * cells + x as usize;
                                mass[index] += weight * particle_mass;
                                momentum[index] += particle.v * weight * particle_mass;
                                let gradient = Vec3::new(
                                    dx[i] * wy[jj] * wz[k],
                                    wx[i] * dy[jj] * wz[k],
                                    wx[i] * wy[jj] * dz[k],
                                ) / cell;
                                force[index] += (stress * gradient) * -volume;
                            }
                        }
                    }
                }

                // Grid update: gravity, momentum, wall and floor friction.
                for z in 0..cells {
                    for y in 0..cells {
                        for x in 0..cells {
                            let index = (z * cells + y) * cells + x;
                            if mass[index] <= 0.0 {
                                continue;
                            }
                            let mut v = (momentum[index] + force[index] * dt) / mass[index];
                            v.y += gravity * dt;
                            v = finite(v).clamp(Vec3::splat(-25.0), Vec3::splat(25.0));
                            let center = origin
                                + Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * cell;
                            if center.y < cell * 0.75 {
                                if v.y < 0.0 {
                                    v.y = 0.0;
                                }
                                let friction = if material == 1 { 0.72 } else { 0.94 };
                                v.x *= friction;
                                v.z *= friction;
                            }
                            if center.x < -size * 0.5 + cell || center.x > size * 0.5 - cell {
                                v.x *= -0.4;
                            }
                            if center.z < -size * 0.5 + cell || center.z > size * 0.5 - cell {
                                v.z *= -0.4;
                            }
                            velocity[index] = v;
                        }
                    }
                }

                // Grid back to particles, with the velocity gradient that
                // evolves the deformation gradient.
                for particle in &mut particles {
                    let local = particle.x - origin;
                    let (bx, wx, dx) = quadratic(local.x, cell);
                    let (by, wy, dy) = quadratic(local.y, cell);
                    let (bz, wz, dz) = quadratic(local.z, cell);
                    let mut sum = 0.0f32;
                    let mut v = Vec3::ZERO;
                    let mut gradient = Mat3::ZERO;
                    for i in 0..3 {
                        let x = bx + i as i32;
                        if x < 0 || x >= cells as i32 {
                            continue;
                        }
                        for jj in 0..3 {
                            let y = by + jj as i32;
                            if y < 0 || y >= cells as i32 {
                                continue;
                            }
                            for k in 0..3 {
                                let z = bz + k as i32;
                                if z < 0 || z >= cells as i32 {
                                    continue;
                                }
                                let weight = wx[i] * wy[jj] * wz[k];
                                if weight <= 0.0 {
                                    continue;
                                }
                                let index = (z as usize * cells + y as usize) * cells + x as usize;
                                let grid_velocity = velocity[index];
                                sum += weight;
                                v += grid_velocity * weight;
                                let gradient_weight = Vec3::new(
                                    dx[i] * wy[jj] * wz[k],
                                    wx[i] * dy[jj] * wz[k],
                                    wx[i] * wy[jj] * dz[k],
                                ) / cell;
                                gradient += Mat3::from_cols(
                                    grid_velocity * gradient_weight.x,
                                    grid_velocity * gradient_weight.y,
                                    grid_velocity * gradient_weight.z,
                                );
                            }
                        }
                    }
                    if sum > 1e-6 {
                        particle.v = v / sum;
                    }
                    particle.x += particle.v * dt;
                    particle.f = (Mat3::IDENTITY + gradient * dt) * particle.f;
                    // Plastic volume clamp. Snow keeps a hardened rest volume;
                    // sand barely changes volume at all.
                    let j = particle.f.determinant().max(0.05);
                    let (low, high) = if material == 1 {
                        (0.98, 1.02)
                    } else {
                        (0.8, 1.2)
                    };
                    if j > high || j < low {
                        let scale = (if j > high { high } else { low } / j).cbrt();
                        particle.f *= scale;
                        particle.jp *= j / (if j > high { high } else { low }).max(0.05);
                    }
                    if material == 1 && particle.x.y < cell * 1.5 {
                        particle.v.x *= 0.86;
                        particle.v.z *= 0.86;
                    }
                    particle.v = finite(particle.v).clamp(Vec3::splat(-60.0), Vec3::splat(60.0));
                    particle.x = finite(particle.x);
                    particle.x.y = particle.x.y.max(cell * 0.45);
                }
            }
        }
    }

    let color = if material == 1 {
        Vec3::new(0.76, 0.62, 0.42)
    } else {
        Vec3::new(0.82, 0.9, 1.0)
    };
    let mut out = Geometry::with_capacity(particles.len(), 0);
    let mut velocities = Vec::with_capacity(particles.len());
    let mut densities = Vec::with_capacity(particles.len());
    for particle in &particles {
        let j = particle.f.determinant().max(0.05);
        out.add_point(particle.x, Vec3::Y, color, (cell * 0.85).clamp(0.004, 2.0));
        velocities.push(particle.v);
        densities.push((particle.jp / j).clamp(0.0, 100.0));
    }
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.attributes
        .floats
        .insert("density".to_string(), densities);
    out.attributes.floats.insert(
        "material".to_string(),
        vec![material as f32; out.point_count()],
    );
    out.detail_attributes
        .floats
        .insert("mpm_particles".to_string(), vec![out.point_count() as f32]);
    out
}

// ---- FEM ------------------------------------------------------------------

struct Tet {
    nodes: [usize; 4],
    inverse: Mat3,
    volume: f32,
}

fn lattice_tets(n: usize) -> Vec<[usize; 4]> {
    let stride = n + 1;
    let at = |x: usize, y: usize, z: usize| (z * stride + y) * stride + x;
    let mut tets = Vec::with_capacity(n * n * n * 6);
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let c = [
                    at(x, y, z),
                    at(x + 1, y, z),
                    at(x, y + 1, z),
                    at(x + 1, y + 1, z),
                    at(x, y, z + 1),
                    at(x + 1, y, z + 1),
                    at(x, y + 1, z + 1),
                    at(x + 1, y + 1, z + 1),
                ];
                // Six tets around the 0-7 diagonal, the Freudenthal split.
                for tet in [
                    [0, 1, 3, 7],
                    [0, 3, 2, 7],
                    [0, 2, 6, 7],
                    [0, 6, 4, 7],
                    [0, 4, 5, 7],
                    [0, 5, 1, 7],
                ] {
                    tets.push([c[tet[0]], c[tet[1]], c[tet[2]], c[tet[3]]]);
                }
            }
        }
    }
    tets
}

/// A tetrahedral finite element soft body. The input surface is embedded in a
/// lattice that fills its bounds; the lattice uses linear (St. Venant-Kirchhoff)
/// tetrahedra with lumped mass and explicit central differences. With no input
/// the node generates a soft box, so it is useful on its own.
pub fn fem(
    input: Option<&Geometry>,
    time: f32,
    resolution: u32,
    gravity: f32,
    stiffness: f32,
    damping: f32,
    floor: f32,
    size: f32,
) -> Geometry {
    let n = resolution.clamp(2, 12) as usize;
    let source = match input.filter(|geo| !geo.positions.is_empty()) {
        Some(geo) => geo.clone(),
        None => geometry::box_mesh(Vec3::splat(size.clamp(0.2, 20.0)), n as u32),
    };
    let mut bounds = source.bounds();
    if !bounds.is_valid() {
        return source;
    }
    let padding = (bounds.size().max(Vec3::splat(0.001)) * 0.05).max(Vec3::splat(0.02));
    bounds.min -= padding;
    bounds.max += padding;
    let extent = bounds.size().max(Vec3::splat(0.001));
    let stride = n + 1;
    let mut rest = Vec::with_capacity(stride * stride * stride);
    for z in 0..=n {
        for y in 0..=n {
            for x in 0..=n {
                rest.push(bounds.min + extent * Vec3::new(x as f32, y as f32, z as f32) / n as f32);
            }
        }
    }
    let mut tets = Vec::with_capacity(n * n * n * 6);
    for nodes in lattice_tets(n) {
        let p0 = rest[nodes[0]];
        let dm = Mat3::from_cols(
            rest[nodes[1]] - p0,
            rest[nodes[2]] - p0,
            rest[nodes[3]] - p0,
        );
        let determinant = dm.determinant();
        if determinant.abs() < 1e-9 {
            continue;
        }
        tets.push(Tet {
            nodes,
            inverse: dm.inverse(),
            volume: determinant.abs() / 6.0,
        });
    }
    let total_volume: f32 = tets.iter().map(|tet| tet.volume).sum();
    let node_mass = (total_volume / rest.len() as f32).max(1e-6);
    let mut positions = rest.clone();
    let mut velocity = vec![Vec3::ZERO; rest.len()];
    let mut force = vec![Vec3::ZERO; rest.len()];
    let mu = stiffness.clamp(0.0, 100.0);
    let lambda = mu * 2.0;
    let damping = damping.clamp(0.0, 1.0);

    if time > 0.0 {
        let frames = (time * 60.0).round().clamp(0.0, 240.0) as usize;
        let substeps = 10usize;
        let dt = 1.0 / 60.0 / substeps as f32;
        for _ in 0..frames {
            for _ in 0..substeps {
                force.fill(Vec3::ZERO);
                for tet in &tets {
                    let p0 = positions[tet.nodes[0]];
                    let deformation = Mat3::from_cols(
                        positions[tet.nodes[1]] - p0,
                        positions[tet.nodes[2]] - p0,
                        positions[tet.nodes[3]] - p0,
                    ) * tet.inverse;
                    let strain = (deformation.transpose() * deformation - Mat3::IDENTITY) * 0.5;
                    let trace = strain.col(0).x + strain.col(1).y + strain.col(2).z;
                    let stress = strain * (2.0 * mu) + Mat3::IDENTITY * (lambda * trace);
                    let p = deformation * stress;
                    let gradients = tet.inverse.transpose();
                    let g1 = gradients.col(0);
                    let g2 = gradients.col(1);
                    let g3 = gradients.col(2);
                    let g0 = -(g1 + g2 + g3);
                    let scale = -tet.volume;
                    force[tet.nodes[0]] += (p * g0) * scale;
                    force[tet.nodes[1]] += (p * g1) * scale;
                    force[tet.nodes[2]] += (p * g2) * scale;
                    force[tet.nodes[3]] += (p * g3) * scale;
                }
                for (index, node) in positions.iter_mut().enumerate() {
                    let acceleration = force[index] / node_mass + Vec3::Y * gravity;
                    velocity[index] += acceleration * dt;
                    velocity[index] *= (1.0 - damping * 0.6).clamp(0.0, 1.0);
                    *node += velocity[index] * dt;
                    if node.y < floor {
                        node.y = floor;
                        velocity[index].y = velocity[index].y.max(0.0);
                    }
                    *node = finite(*node);
                }
            }
        }
    }

    // Per-node von Mises stress for the display attribute.
    let mut stress = vec![0.0f32; rest.len()];
    for tet in &tets {
        let p0 = positions[tet.nodes[0]];
        let deformation = Mat3::from_cols(
            positions[tet.nodes[1]] - p0,
            positions[tet.nodes[2]] - p0,
            positions[tet.nodes[3]] - p0,
        ) * tet.inverse;
        let strain = (deformation.transpose() * deformation - Mat3::IDENTITY) * 0.5;
        let trace = strain.col(0).x + strain.col(1).y + strain.col(2).z;
        let stress_tensor = strain * (2.0 * mu) + Mat3::IDENTITY * (lambda * trace);
        let deviator = stress_tensor - Mat3::IDENTITY * (trace * lambda / 3.0);
        let magnitude = deviator
            .to_cols_array()
            .iter()
            .map(|v| v * v)
            .sum::<f32>()
            .sqrt();
        for node in tet.nodes {
            stress[node] += magnitude * tet.volume;
        }
    }

    let mut out = source.clone();
    let mut displacement = Vec::with_capacity(out.point_count());
    let mut point_velocity = Vec::with_capacity(out.point_count());
    let mut point_stress = Vec::with_capacity(out.point_count());
    let cell = extent / n as f32;
    for point in &out.positions {
        let local = (*point - bounds.min) / cell;
        let base = Vec3::new(
            local.x.floor().clamp(0.0, n as f32 - 1.0),
            local.y.floor().clamp(0.0, n as f32 - 1.0),
            local.z.floor().clamp(0.0, n as f32 - 1.0),
        );
        let fraction = (local - base).clamp(Vec3::ZERO, Vec3::ONE);
        let mut moved = Vec3::ZERO;
        let mut motion = Vec3::ZERO;
        let mut stress_sum = 0.0f32;
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let weight = (if dx == 0 {
                        1.0 - fraction.x
                    } else {
                        fraction.x
                    }) * (if dy == 0 {
                        1.0 - fraction.y
                    } else {
                        fraction.y
                    }) * (if dz == 0 {
                        1.0 - fraction.z
                    } else {
                        fraction.z
                    });
                    if weight <= 0.0 {
                        continue;
                    }
                    let x = base.x as usize + dx;
                    let y = base.y as usize + dy;
                    let z = base.z as usize + dz;
                    let index = (z * stride + y) * stride + x;
                    moved += (positions[index] - rest[index]) * weight;
                    motion += velocity[index] * weight;
                    stress_sum += stress[index] * weight;
                }
            }
        }
        displacement.push(moved);
        point_velocity.push(motion);
        point_stress.push(stress_sum);
    }
    for (point, moved) in out.positions.iter_mut().zip(displacement) {
        *point += moved;
    }
    out.attributes
        .floats
        .insert("fem_stress".to_string(), point_stress);
    out.attributes
        .vectors
        .insert("v".to_string(), point_velocity);
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("fem_tets".to_string(), vec![tets.len() as f32]);
    out
}

// ---- crowd ----------------------------------------------------------------

struct HeightField {
    min: Vec2,
    size: Vec2,
    cells: usize,
    heights: Vec<f32>,
}

impl HeightField {
    fn from_geometry(geo: &Geometry) -> Option<Self> {
        if geo.positions.is_empty() {
            return None;
        }
        let bounds = geo.bounds();
        let min = Vec2::new(bounds.min.x, bounds.min.z);
        let size = Vec2::new(bounds.size().x, bounds.size().z).max(Vec2::splat(0.001));
        let cells = 64usize;
        let mut heights = vec![f32::NEG_INFINITY; (cells + 1) * (cells + 1)];
        for point in &geo.positions {
            let u = ((point.x - min.x) / size.x).clamp(0.0, 1.0);
            let v = ((point.z - min.y) / size.y).clamp(0.0, 1.0);
            let x = (u * cells as f32).round() as usize;
            let y = (v * cells as f32).round() as usize;
            let slot = &mut heights[y * (cells + 1) + x];
            *slot = slot.max(point.y);
        }
        // Fill empty cells from their neighbours so a sparse input still makes
        // a continuous walking surface.
        for _ in 0..4 {
            let previous = heights.clone();
            for y in 0..=cells {
                for x in 0..=cells {
                    let index = y * (cells + 1) + x;
                    if previous[index].is_finite() {
                        continue;
                    }
                    let mut sum = 0.0;
                    let mut count = 0;
                    for dy in -1..=1i32 {
                        for dx in -1..=1i32 {
                            let nx = x as i32 + dx;
                            let ny = y as i32 + dy;
                            if nx < 0 || ny < 0 || nx > cells as i32 || ny > cells as i32 {
                                continue;
                            }
                            let value = previous[ny as usize * (cells + 1) + nx as usize];
                            if value.is_finite() {
                                sum += value;
                                count += 1;
                            }
                        }
                    }
                    if count > 0 {
                        heights[index] = sum / count as f32;
                    }
                }
            }
        }
        for value in &mut heights {
            if !value.is_finite() {
                *value = 0.0;
            }
        }
        Some(Self {
            min,
            size,
            cells,
            heights,
        })
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        let u = ((x - self.min.x) / self.size.x).clamp(0.0, 1.0) * self.cells as f32;
        let v = ((z - self.min.y) / self.size.y).clamp(0.0, 1.0) * self.cells as f32;
        let x0 = u.floor() as usize;
        let y0 = v.floor() as usize;
        let x1 = (x0 + 1).min(self.cells);
        let y1 = (y0 + 1).min(self.cells);
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let at = |x: usize, y: usize| self.heights[y * (self.cells + 1) + x];
        let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
        let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
        top * (1.0 - ty) + bottom * ty
    }
}

/// Crowd agents with seek, arrive and separation steering. Terrain is an
/// optional input: agents walk on its height field, or on the ground plane.
pub fn crowd(
    terrain: Option<&Geometry>,
    time: f32,
    agents: u32,
    radius: f32,
    goal: Vec3,
    speed: f32,
    separation: f32,
    seed: u32,
) -> Geometry {
    let count = agents.clamp(1, 2_000) as usize;
    let radius = radius.clamp(0.1, 100.0);
    let speed = speed.clamp(0.0, 20.0);
    let separation = separation.clamp(0.0, 10.0);
    let field = terrain.and_then(HeightField::from_geometry);
    let height = |x: f32, z: f32| field.as_ref().map_or(0.0, |field| field.height(x, z));
    let mut positions = Vec::with_capacity(count);
    let mut velocities = vec![Vec3::ZERO; count];
    for index in 0..count {
        let angle = index as f32 / count as f32 * std::f32::consts::TAU
            + (hash01(index as u32, seed) - 0.5) * 0.3;
        let ring = radius * (0.85 + hash01(index as u32, seed ^ 0x1234_5678) * 0.3);
        let x = angle.cos() * ring;
        let z = angle.sin() * ring;
        positions.push(Vec3::new(x, height(x, z), z));
    }
    if time > 0.0 {
        let steps = (time * 60.0).round().clamp(0.0, 600.0) as usize;
        let dt = 1.0 / 60.0;
        for _ in 0..steps {
            let mut steer = vec![Vec3::ZERO; count];
            for i in 0..count {
                let to_goal = Vec2::new(goal.x - positions[i].x, goal.z - positions[i].z);
                let distance = to_goal.length();
                if distance > 0.35 {
                    let desired = Vec3::new(to_goal.x, 0.0, to_goal.y).normalize_or_zero()
                        * speed
                        * (distance / 2.0).min(1.0);
                    steer[i] = desired - velocities[i] * 0.8;
                } else {
                    steer[i] = -velocities[i] * 1.4;
                }
            }
            if separation > 0.0 {
                for i in 0..count {
                    for j in i + 1..count {
                        let offset = positions[i] - positions[j];
                        let distance = offset.length();
                        if distance > 0.001 && distance < separation {
                            let push = offset / (distance * distance) * 0.25;
                            steer[i] += push;
                            steer[j] -= push;
                        }
                    }
                }
            }
            for i in 0..count {
                velocities[i] += steer[i] * dt;
                let max_speed = speed.max(0.1) * 1.4;
                if velocities[i].length() > max_speed {
                    velocities[i] = velocities[i].normalize_or_zero() * max_speed;
                }
                positions[i] += velocities[i] * dt;
                let ground = height(positions[i].x, positions[i].z);
                positions[i].y = ground;
            }
        }
    }
    let mut out = Geometry::with_capacity(count, 0);
    let mut velocity_attr = Vec::with_capacity(count);
    let mut heading_attr = Vec::with_capacity(count);
    let mut ids = Vec::with_capacity(count);
    let mut state = Vec::with_capacity(count);
    for (index, position) in positions.iter().enumerate() {
        let arrived = Vec2::new(position.x - goal.x, position.z - goal.z).length() < 0.6;
        let color = if arrived {
            Vec3::new(0.55, 0.85, 0.55)
        } else {
            Vec3::new(0.9, 0.62, 0.3)
        };
        // One marker per agent. Copy to Points can instance a body from
        // `pscale` and turn it along `heading`.
        out.add_point(*position, Vec3::Y, color, 0.35);
        let heading = if velocities[index].length_squared() > 1e-6 {
            Vec3::new(velocities[index].x, 0.0, velocities[index].z).normalize_or(Vec3::Z)
        } else {
            Vec3::Z
        };
        velocity_attr.push(velocities[index]);
        heading_attr.push(heading);
        ids.push(index as f32);
        state.push(if arrived { 1.0 } else { 0.0 });
    }
    out.attributes
        .vectors
        .insert("v".to_string(), velocity_attr);
    out.attributes
        .vectors
        .insert("heading".to_string(), heading_attr);
    out.attributes.floats.insert("agent_id".to_string(), ids);
    out.attributes.floats.insert("state".to_string(), state);
    out.detail_attributes
        .floats
        .insert("crowd_agents".to_string(), vec![count as f32]);
    out
}

// ---- rig ------------------------------------------------------------------

fn segment_distance(point: Vec3, a: Vec3, b: Vec3) -> f32 {
    let span = b - a;
    let length_squared = span.length_squared();
    if length_squared < 1e-8 {
        return point.distance(a);
    }
    let t = ((point - a).dot(span) / length_squared).clamp(0.0, 1.0);
    point.distance(a + span * t)
}

/// Automatic rigging: build a bone chain through the bounds, bind every point
/// to the nearest bones with an inverse-distance weight, and deform with linear
/// blend skinning. `bend` and `twist` are in degrees and spread along the chain.
pub fn rig(
    input: Option<&Geometry>,
    bones: u32,
    bend: f32,
    twist: f32,
    offset: Vec3,
    falloff: f32,
) -> Geometry {
    let Some(source) = input.filter(|geo| !geo.positions.is_empty()) else {
        return Geometry::new();
    };
    let mut out = source.clone();
    let count = bones.clamp(1, 32) as usize;
    let bounds = source.bounds();
    let bottom = Vec3::new(bounds.center().x, bounds.min.y, bounds.center().z);
    let top = Vec3::new(bounds.center().x, bounds.max.y, bounds.center().z);
    let span = top - bottom;
    let heads: Vec<Vec3> = (0..count)
        .map(|index| bottom + span * (index as f32 / count as f32))
        .collect();
    let tails: Vec<Vec3> = heads
        .iter()
        .enumerate()
        .map(|(index, _head)| {
            if index + 1 < count {
                heads[index + 1]
            } else {
                top
            }
        })
        .collect();
    let falloff = falloff.clamp(1.0, 12.0);
    let bend = bend.to_radians();
    let twist = twist.to_radians();
    // Every bone gets a cumulative fraction of the pose, so the chain bends as
    // a whole instead of each bone rotating independently.
    let transforms: Vec<glam::Mat4> = heads
        .iter()
        .enumerate()
        .map(|(index, head)| {
            let t = (index + 1) as f32 / count as f32;
            let rotation =
                glam::Mat4::from_rotation_y(twist * t) * glam::Mat4::from_rotation_x(bend * t);
            glam::Mat4::from_translation(*head) * rotation * glam::Mat4::from_translation(-*head)
        })
        .collect();
    let mut weights_out = Vec::with_capacity(out.point_count());
    let mut bones_out = Vec::with_capacity(out.point_count());
    for index in 0..out.point_count() {
        let point = source.positions[index];
        let mut weights = Vec::with_capacity(count);
        for bone in 0..count {
            let distance = segment_distance(point, heads[bone], tails[bone]);
            weights.push(1.0 / (distance + 0.05).powf(falloff));
        }
        let total: f32 = weights.iter().sum();
        let total = total.max(1e-8);
        let mut skinned = Vec3::ZERO;
        let mut dominant = 0usize;
        let mut dominant_weight = 0.0f32;
        for (bone, weight) in weights.iter().enumerate() {
            let normalized = weight / total;
            skinned += transforms[bone].transform_point3(point) * normalized;
            if normalized > dominant_weight {
                dominant = bone;
                dominant_weight = normalized;
            }
        }
        out.positions[index] = skinned + offset;
        weights_out.push(dominant_weight);
        bones_out.push(dominant as f32);
    }
    out.attributes
        .floats
        .insert("rig_weight".to_string(), weights_out);
    out.attributes
        .floats
        .insert("rig_bone".to_string(), bones_out);
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("rig_bones".to_string(), vec![count as f32]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_finite(geo: &Geometry) {
        for point in &geo.positions {
            assert!(point.is_finite(), "non-finite point {point:?}");
        }
    }

    #[test]
    fn quadratic_weights_partition_unity_and_match_their_derivative() {
        for step in 0..=20 {
            let value = step as f32 * 0.037 + 0.011;
            let (_, weights, derivative) = quadratic(value, 1.0);
            let sum: f32 = weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "weights sum to {sum}");
            let slope: f32 = derivative.iter().sum();
            assert!(slope.abs() < 1e-5, "derivatives sum to {slope}");
            // Central difference of the kernel matches the analytic slope.
            let h = 1e-4;
            let (_, ahead, _) = quadratic(value + h, 1.0);
            let (_, behind, _) = quadratic(value - h, 1.0);
            for index in 0..3 {
                let numeric = (ahead[index] - behind[index]) / (2.0 * h);
                assert!(
                    (numeric - derivative[index]).abs() < 1e-3,
                    "weight {index} slope {numeric} vs {} at {value}",
                    derivative[index]
                );
            }
        }
    }

    #[test]
    fn mpm_starts_at_rest_and_falls_to_the_floor() {
        let rest = mpm(0.0, 16, 400, -9.8, 0, 0.6, 1.5, 7);
        assert_eq!(rest.point_count(), 400);
        assert_eq!(rest.detail_attributes.floats["mpm_particles"], vec![400.0]);
        let fallen = mpm(1.2, 16, 400, -9.8, 0, 0.6, 1.5, 7);
        assert_eq!(fallen.point_count(), 400);
        assert_finite(&fallen);
        let lowest = fallen
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(lowest >= -0.001, "particles stay above the floor: {lowest}");
        let average =
            fallen.positions.iter().map(|point| point.y).sum::<f32>() / fallen.point_count() as f32;
        assert!(average < 0.9, "the pile settles: average y {average}");
        assert!(
            fallen
                .attributes
                .vectors
                .get("v")
                .is_some_and(|v| v.len() == fallen.point_count())
        );
        // The pile must stay a compact mound: an exploding shell also has a
        // low average height, so check the horizontal spread and the top.
        let spread = fallen
            .positions
            .iter()
            .map(|point| Vec2::new(point.x, point.z).length())
            .fold(0.0f32, f32::max);
        assert!(spread < 1.1, "the pile does not explode: radius {spread}");
        let highest = fallen
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(highest < 1.1, "the pile lies low: top {highest}");
    }

    #[test]
    fn mpm_volume_makes_a_surface() {
        let cloud = mpm(1.5, 32, 2400, -9.8, 0, 0.4, 2.4, 2);
        let bounds = cloud.bounds();
        println!("cloud {:?}..{:?}", bounds.min, bounds.max);
        let mut best = 0;
        for (radius, threshold) in [
            (0.12, 0.2),
            (0.18, 0.15),
            (0.25, 0.1),
            (0.3, 0.05),
            (0.4, 0.02),
        ] {
            let surface = crate::sop_labs::volume(&cloud, 40, radius, threshold);
            println!(
                "radius {radius} threshold {threshold}: points {} tris {}",
                surface.point_count(),
                surface.tri_count()
            );
            best = best.max(surface.tri_count());
        }
        assert!(best > 0, "at least one setting makes a surface");
    }

    #[test]
    fn mpm_settling_does_not_depend_on_resolution() {
        let coarse = mpm(1.0, 12, 500, -9.8, 0, 0.6, 1.5, 5);
        let fine = mpm(1.0, 20, 500, -9.8, 0, 0.6, 1.5, 5);
        let average = |geo: &Geometry| {
            geo.positions.iter().map(|point| point.y).sum::<f32>() / geo.point_count() as f32
        };
        let (coarse, fine) = (average(&coarse), average(&fine));
        assert!(
            (coarse - fine).abs() < 0.25,
            "the same strength settles similarly at two resolutions: {coarse} vs {fine}"
        );
    }

    #[test]
    fn mpm_is_deterministic_and_handles_sand() {
        let first = mpm(0.6, 14, 300, -9.8, 1, 0.8, 1.2, 3);
        let second = mpm(0.6, 14, 300, -9.8, 1, 0.8, 1.2, 3);
        assert_eq!(first.positions, second.positions);
        assert!(first.positions.iter().all(|point| point.y >= 0.0));
        assert_eq!(first.attributes.floats["material"][0], 1.0);
    }

    #[test]
    fn fem_rest_pose_is_unchanged_and_gravity_sags_it() {
        let source = geometry::box_mesh(Vec3::new(1.0, 1.0, 1.0), 3);
        let rest = fem(Some(&source), 0.0, 3, -9.8, 20.0, 0.1, 0.0, 1.0);
        assert_eq!(rest.positions, source.positions);
        let fallen = fem(Some(&source), 1.0, 3, -9.8, 20.0, 0.1, 0.0, 1.0);
        assert_finite(&fallen);
        assert!(
            fallen.detail_attributes.floats["fem_tets"][0] > 0.0,
            "the lattice has tetrahedra"
        );
        let top = fallen
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(top < 1.2, "the body does not float upward: {top}");
        assert!(fallen.positions.iter().all(|point| point.y >= -0.01));
    }

    #[test]
    fn a_stiffer_fem_body_sags_less_than_a_soft_one() {
        let source = geometry::box_mesh(Vec3::new(1.0, 2.0, 1.0), 2);
        let soft = fem(Some(&source), 0.6, 3, -9.8, 2.0, 0.2, 0.0, 1.0);
        let stiff = fem(Some(&source), 0.6, 3, -9.8, 60.0, 0.2, 0.0, 1.0);
        let height = |geo: &Geometry| {
            geo.positions.iter().map(|point| point.y).sum::<f32>() / geo.point_count() as f32
        };
        assert!(
            height(&stiff) > height(&soft),
            "stiff {} should stay above soft {}",
            height(&stiff),
            height(&soft)
        );
    }

    #[test]
    fn crowd_seeks_the_goal_and_keeps_its_distance() {
        let goal = Vec3::new(0.0, 0.0, 0.0);
        let start = crowd(None, 0.0, 24, 5.0, goal, 2.0, 0.8, 4);
        assert_eq!(start.detail_attributes.floats["crowd_agents"], vec![24.0]);
        let heading = &start.attributes.vectors["heading"][0];
        assert!(
            (heading.length() - 1.0).abs() < 1e-5,
            "a moving agent has a unit heading"
        );
        let arrived = crowd(None, 6.0, 24, 5.0, goal, 2.5, 0.0, 4);
        let radius = arrived
            .positions
            .iter()
            .map(|point| Vec2::new(point.x, point.z).length())
            .fold(0.0f32, f32::max);
        assert!(radius < 1.5, "agents converge on the goal: {radius}");

        let spaced = crowd(None, 4.0, 20, 4.0, goal, 2.0, 1.2, 4);
        let mut closest = f32::INFINITY;
        let feet: Vec<Vec3> = spaced.positions.clone();
        for i in 0..feet.len() {
            for j in i + 1..feet.len() {
                closest = closest.min(feet[i].distance(feet[j]));
            }
        }
        assert!(closest > 0.35, "separation keeps agents apart: {closest}");
    }

    #[test]
    fn crowd_walks_on_a_terrain_height_field() {
        let terrain = crate::sop_labs::heightfield(6.0, 24, 1.0, 1.0, 2, 2, false);
        let result = crowd(Some(&terrain), 1.0, 10, 1.5, Vec3::ZERO, 1.0, 0.0, 2);
        let expected = HeightField::from_geometry(&terrain).unwrap();
        for (index, point) in result.positions.iter().enumerate() {
            let ground = expected.height(point.x, point.z);
            assert!(
                (point.y - ground).abs() < 0.4,
                "agent {index} at {point:?} should stand near {ground}"
            );
        }
    }

    #[test]
    fn rig_binds_every_point_and_deforms_the_top() {
        let source = geometry::box_mesh(Vec3::new(0.8, 2.0, 0.8), 3);
        let rest = rig(Some(&source), 4, 0.0, 0.0, Vec3::ZERO, 3.0);
        for (left, right) in rest.positions.iter().zip(&source.positions) {
            assert!((*left - *right).length() < 1e-5);
        }
        let weights = &rest.attributes.floats["rig_weight"];
        assert_eq!(weights.len(), source.point_count());
        assert!(weights.iter().all(|weight| *weight > 0.0 && *weight <= 1.0));

        let bent = rig(Some(&source), 4, 55.0, 0.0, Vec3::ZERO, 3.0);
        let top = source
            .positions
            .iter()
            .position(|point| point.y > 0.9)
            .expect("a top point");
        assert!(
            (bent.positions[top] - source.positions[top]).length() > 0.05,
            "the bend moves the top of the box"
        );
        let moved = rig(Some(&source), 4, 0.0, 0.0, Vec3::new(1.0, 0.0, 0.0), 3.0);
        for (left, right) in moved.positions.iter().zip(&source.positions) {
            assert!((*left - (*right + Vec3::X)).length() < 1e-5);
        }
    }

    #[test]
    fn rig_is_deterministic() {
        let source = geometry::sphere_mesh(0.6, 8);
        let a = rig(Some(&source), 3, 20.0, 10.0, Vec3::ZERO, 2.0);
        let b = rig(Some(&source), 3, 20.0, 10.0, Vec3::ZERO, 2.0);
        assert_eq!(a.positions, b.positions);
    }
}
