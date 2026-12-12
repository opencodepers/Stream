//! Simulation solvers.
//!
//! Every solver is deterministic: the state at time `t` is rebuilt from t = 0
//! with fixed steps, so Play and scrubbing repeat exactly. The module holds the
//! particle system plus real Vellum (cloth), RBD (rigid bodies), FLIP (particle
//! fluid) and Pyro (grid smoke) solvers.

use std::collections::{BTreeSet, HashMap};

use glam::{Quat, Vec2, Vec3};

use crate::geometry::Geometry;
use crate::nodes::Values;

const TAU: f32 = std::f32::consts::TAU;
const PI: f32 = std::f32::consts::PI;

// ---- particles ----------------------------------------------------------------

pub fn particles(emitter: Option<&Geometry>, p: &Values) -> Geometry {
    let time = p.f(0).max(0.0);
    let count = p.iv(1).clamp(1, 4096) as usize;
    let gravity = p.f(2);
    let life = p.f(3).max(0.01);
    let bounce = p.f(4).clamp(0.0, 1.0);
    let speed = p.f(5).max(0.0);
    let seed = p.iv(6) as u32;

    let fallback;
    let sources: &[Vec3] = if let Some(emitter) = emitter.filter(|geo| !geo.positions.is_empty()) {
        &emitter.positions
    } else {
        fallback = ring(24, 1.0);
        &fallback
    };

    let mut out = Geometry::with_capacity(count / 2, 0);
    let mut ages = Vec::with_capacity(count / 2);
    let mut lives = Vec::with_capacity(count / 2);
    let mut velocities = Vec::with_capacity(count / 2);

    for index in 0..count {
        let birth = index as f32 / count as f32 * life;
        let age = time - birth;
        if age < 0.0 || age > life {
            continue;
        }
        let source = sources[index % sources.len()];
        let angle = hash(index as u32, seed) * TAU;
        let spread = 0.35;
        let velocity = Vec3::new(angle.cos() * spread, 1.0, angle.sin() * spread) * speed
            + Vec3::Y * (hash(index as u32, seed ^ 0x9e37_79b9) * 0.5);
        let gravity_vector = Vec3::new(0.0, gravity, 0.0);
        let mut position = source + velocity * age + 0.5 * gravity_vector * age * age;
        let mut velocity_now = velocity + gravity_vector * age;

        // Solve the first floor hit inside this particle's age. Reflecting the
        // final position only could place a particle above its real trajectory
        // and kept a downward velocity in `v`.
        if gravity < 0.0 && source.y >= 0.0 {
            let a = 0.5 * gravity;
            let b = velocity.y;
            let c = source.y;
            let discriminant = b * b - 4.0 * a * c;
            if discriminant >= 0.0 {
                let root = discriminant.sqrt();
                let impact = [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)]
                    .into_iter()
                    .filter(|t| *t > 0.001 && *t < age)
                    .fold(f32::INFINITY, f32::min);
                if impact.is_finite() {
                    let impact_velocity = velocity.y + gravity * impact;
                    let rebounded = -impact_velocity * bounce;
                    let after = age - impact;
                    position.y = (rebounded * after + 0.5 * gravity * after * after).max(0.0);
                    velocity_now.y = rebounded + gravity * after;
                }
            }
        }
        out.add_point(position, Vec3::Y, Vec3::new(0.42, 0.72, 1.0), 0.03);
        ages.push(age);
        lives.push(life);
        velocities.push(velocity_now);
    }

    out.attributes.floats.insert("age".to_string(), ages);
    out.attributes.floats.insert("life".to_string(), lives);
    out.attributes.vectors.insert("v".to_string(), velocities);
    out
}

fn ring(count: usize, radius: f32) -> Vec<Vec3> {
    let mut points = Vec::with_capacity(count);
    for index in 0..count {
        let angle = index as f32 / count as f32 * TAU;
        points.push(Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius));
    }
    points
}

fn hash(mut value: u32, seed: u32) -> f32 {
    value = value.wrapping_add(seed).wrapping_mul(0x9e37_79b9);
    value ^= value >> 16;
    value = value.wrapping_mul(0x85eb_ca6b);
    value ^= value >> 13;
    (value & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

// ---- vellum -------------------------------------------------------------------

/// Verlet cloth: distance constraints (structural, shear and bending), gravity,
/// wind, pins and floor collision. Input geometry keeps its topology and point
/// attributes; generated cloth is a grid that hangs above the floor.
pub fn vellum(input: Option<&Geometry>, p: &Values) -> Geometry {
    let time = p.f(0).max(0.0);
    let gravity = p.f(1);
    let stiffness = p.f(2).clamp(0.02, 1.0);
    let iterations = p.iv(3).clamp(1, 8) as usize;
    let pin_spec = p.string(4).trim().to_string();
    let floor = p.f(5);
    let damping = p.f(6).clamp(0.0, 0.99);

    let mut out = match input.filter(|geo| !geo.positions.is_empty()) {
        Some(geometry) => geometry.clone(),
        None => cloth(),
    };
    if out.positions.len() < 2 || out.indices.len() < 3 {
        return out;
    }

    let pins = pin_mask(&out, &pin_spec);
    let links = cloth_links(&out, stiffness);
    let mut positions = out.positions.clone();
    let mut previous = positions.clone();
    let pinned = positions.clone();
    let steps = (time * 60.0).ceil().clamp(0.0, 120.0) as usize;
    let dt = 1.0 / 60.0;

    for step in 0..steps {
        let now = step as f32 * dt;
        for (index, position) in positions.iter_mut().enumerate() {
            if pins[index] {
                continue;
            }
            let velocity = (*position - previous[index]) * (1.0 - damping * dt * 6.0).max(0.0);
            previous[index] = *position;
            let wind = Vec3::new(
                (now * 1.35 + position.y * 2.1).sin() * 0.35,
                0.0,
                (now * 1.1 + position.x * 1.7).cos() * 0.22,
            );
            *position += velocity + (Vec3::Y * gravity + wind) * dt * dt;
        }

        for _ in 0..iterations {
            for link in &links {
                let a = link.a as usize;
                let b = link.b as usize;
                let delta = positions[b] - positions[a];
                let length = delta.length();
                if length < 1e-6 {
                    continue;
                }
                let correction = delta * ((length - link.rest) / length) * 0.5 * link.stiffness;
                match (pins[a], pins[b]) {
                    (false, false) => {
                        positions[a] += correction;
                        positions[b] -= correction;
                    }
                    (true, false) => positions[b] -= correction * 2.0,
                    (false, true) => positions[a] += correction * 2.0,
                    (true, true) => {}
                }
            }
            for index in 0..positions.len() {
                if pins[index] {
                    positions[index] = pinned[index];
                }
                if positions[index].y < floor {
                    positions[index].y = floor;
                }
            }
        }
    }

    let mut velocity = Vec::with_capacity(positions.len());
    for index in 0..positions.len() {
        out.positions[index] = positions[index];
        velocity.push((positions[index] - previous[index]) / dt);
    }
    out.compute_normals();
    out.attributes.vectors.insert("v".to_string(), velocity);
    out
}

struct Link {
    a: u32,
    b: u32,
    rest: f32,
    stiffness: f32,
}

fn cloth() -> Geometry {
    let segments = 14usize;
    let size = 1.6;
    let mut geometry =
        Geometry::with_capacity((segments + 1) * (segments + 1), segments * segments);
    for row in 0..=segments {
        for column in 0..=segments {
            let x = column as f32 / segments as f32 * size - size * 0.5;
            let z = row as f32 / segments as f32 * size - size * 0.5;
            geometry.add_point(
                Vec3::new(x, 1.6, z),
                Vec3::Y,
                Vec3::new(0.55, 0.68, 0.95),
                0.01,
            );
        }
    }
    let stride = segments + 1;
    for row in 0..segments {
        for column in 0..segments {
            let a = (row * stride + column) as u32;
            let b = a + 1;
            let c = a + stride as u32;
            let d = c + 1;
            geometry.add_tri(a, b, d);
            geometry.add_tri(a, d, c);
        }
    }
    geometry
}

fn pin_mask(geometry: &Geometry, spec: &str) -> Vec<bool> {
    let mut pins = vec![false; geometry.positions.len()];
    if spec.is_empty() || spec.eq_ignore_ascii_case("none") {
        return pins;
    }
    if spec.eq_ignore_ascii_case("border") {
        let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
        for triangle in geometry.indices.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                let key = if a < b { (a, b) } else { (b, a) };
                *counts.entry(key).or_default() += 1;
            }
        }
        for ((a, b), count) in counts {
            if count == 1 {
                pins[a as usize] = true;
                pins[b as usize] = true;
            }
        }
        return pins;
    }
    for member in crate::attributes::parse_group(spec, geometry.positions.len()) {
        if let Some(flag) = pins.get_mut(member as usize) {
            *flag = true;
        }
    }
    pins
}

fn cloth_links(geometry: &Geometry, stiffness: f32) -> Vec<Link> {
    let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut links = Vec::new();
    let mut adjacency: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); geometry.positions.len()];
    for triangle in geometry.indices.chunks_exact(3) {
        for (a, b) in [
            (triangle[0], triangle[1]),
            (triangle[1], triangle[2]),
            (triangle[2], triangle[0]),
        ] {
            adjacency[a as usize].insert(b);
            adjacency[b as usize].insert(a);
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                links.push(Link {
                    a,
                    b,
                    rest: geometry.positions[a as usize].distance(geometry.positions[b as usize]),
                    stiffness,
                });
            }
        }
    }
    // Bend constraints: pairs of neighbours around a point that are not
    // directly connected. They keep the sheet from folding sharply.
    for neighbours in &adjacency {
        let neighbours: Vec<u32> = neighbours.iter().copied().collect();
        for first in 0..neighbours.len() {
            for second in (first + 1)..neighbours.len() {
                let (a, b) = (neighbours[first], neighbours[second]);
                let key = if a < b { (a, b) } else { (b, a) };
                if seen.insert(key) {
                    links.push(Link {
                        a,
                        b,
                        rest: geometry.positions[a as usize]
                            .distance(geometry.positions[b as usize]),
                        stiffness: stiffness * 0.25,
                    });
                }
            }
        }
    }
    links
}

// ---- rigid bodies -------------------------------------------------------------

#[derive(Clone)]
struct Body {
    center: Vec3,
    rotation: Quat,
    linear: Vec3,
    angular: Vec3,
    local: Vec<Vec3>,
    radius: f32,
    color: Vec3,
    triangles: Vec<u32>,
}

/// Rigid body solver: input triangles split into connected pieces, or a stack
/// of generated boxes. Bodies integrate gravity and rotation, collide with the
/// floor and push each other apart with a sphere impulse.
pub fn rbd(input: Option<&Geometry>, p: &Values) -> Geometry {
    let time = p.f(0).max(0.0);
    let gravity = p.f(1);
    let count = p.iv(2).clamp(1, 64) as usize;
    let restitution = p.f(3).clamp(0.0, 1.0);
    let spin = p.f(4);
    let floor = p.f(5);
    let iterations = p.iv(6).clamp(1, 8) as usize;
    let steps = (time * 60.0).ceil().clamp(0.0, 120.0) as usize;
    let dt = 1.0 / 60.0;

    let source =
        input.filter(|geometry| !geometry.positions.is_empty() && !geometry.indices.is_empty());
    let generated = source.is_none();
    let mut bodies: Vec<Body> = Vec::new();
    let mut point_body: Vec<usize> = Vec::new();
    let mut point_local: Vec<usize> = Vec::new();
    if generated {
        for index in 0..count {
            let mut mesh = crate::geometry::box_mesh(Vec3::splat(0.6), 1);
            let color = Vec3::new(0.92, 0.62, 0.25)
                .lerp(Vec3::new(0.45, 0.7, 0.95), index as f32 / count as f32);
            for point in &mut mesh.colors {
                *point = color;
            }
            bodies.push(Body {
                center: Vec3::new(
                    ((index % 3) as f32 - 1.0) * 0.35,
                    1.0 + index as f32 * 0.85,
                    ((index / 3) % 3) as f32 * 0.2,
                ),
                rotation: Quat::IDENTITY,
                linear: Vec3::ZERO,
                angular: Vec3::new(
                    hash(index as u32, 5) - 0.5,
                    hash(index as u32, 17) - 0.5,
                    hash(index as u32, 29) - 0.5,
                ) * spin,
                radius: 0.52,
                color,
                local: mesh.positions,
                triangles: mesh.indices,
            });
        }
    }
    let mut out = match source {
        Some(geometry) => geometry.clone(),
        None => Geometry::new(),
    };
    if !generated {
        let geometry = source.expect("checked above");
        let mut roots: Vec<u32> = (0..geometry.positions.len() as u32).collect();
        for triangle in geometry.indices.chunks_exact(3) {
            let a = find_root(&mut roots, triangle[0]);
            let b = find_root(&mut roots, triangle[1]);
            if a != b {
                roots[a as usize] = b;
            }
            let a = find_root(&mut roots, triangle[0]);
            let c = find_root(&mut roots, triangle[2]);
            if a != c {
                roots[a as usize] = c;
            }
        }
        let mut groups: HashMap<u32, Vec<usize>> = HashMap::new();
        for point in 0..geometry.positions.len() {
            let root = find_root(&mut roots, point as u32);
            groups.entry(root).or_default().push(point);
        }
        point_body = vec![0usize; geometry.positions.len()];
        point_local = vec![0usize; geometry.positions.len()];
        let mut roots_sorted: Vec<u32> = groups.keys().copied().collect();
        roots_sorted.sort_unstable();
        for root in roots_sorted {
            let members = groups.remove(&root).expect("group exists");
            let center = members
                .iter()
                .map(|index| geometry.positions[*index])
                .fold(Vec3::ZERO, |sum, point| sum + point)
                / members.len() as f32;
            let body_index = bodies.len();
            let local: Vec<Vec3> = members
                .iter()
                .map(|index| geometry.positions[*index] - center)
                .collect();
            let radius = local
                .iter()
                .map(|point| point.length())
                .fold(0.0f32, f32::max)
                .max(0.05);
            for (local_index, global_index) in members.iter().enumerate() {
                point_body[*global_index] = body_index;
                point_local[*global_index] = local_index;
            }
            let color = members
                .first()
                .and_then(|index| geometry.colors.get(*index).copied())
                .unwrap_or(Vec3::ONE);
            bodies.push(Body {
                center,
                rotation: Quat::IDENTITY,
                linear: Vec3::ZERO,
                angular: Vec3::new(
                    hash(root, 3) - 0.5,
                    hash(root, 23) - 0.5,
                    hash(root, 41) - 0.5,
                ) * spin
                    * 0.15,
                radius,
                color,
                local,
                triangles: Vec::new(),
            });
        }
    }

    for _ in 0..steps {
        for body in &mut bodies {
            body.linear += Vec3::Y * gravity * dt;
            body.center += body.linear * dt;
            if body.angular.length_squared() > 1e-8 {
                body.rotation =
                    (Quat::from_scaled_axis(body.angular * dt) * body.rotation).normalize();
            }
        }
        for _ in 0..iterations {
            for first in 0..bodies.len() {
                for second in (first + 1)..bodies.len() {
                    let delta = bodies[second].center - bodies[first].center;
                    let distance = delta.length();
                    let minimum = bodies[first].radius + bodies[second].radius;
                    if distance > 1e-4 && distance < minimum {
                        let normal = delta / distance;
                        let push = (minimum - distance) * 0.5;
                        bodies[first].center -= normal * push;
                        bodies[second].center += normal * push;
                        let relative = (bodies[second].linear - bodies[first].linear).dot(normal);
                        if relative < 0.0 {
                            let impulse = -(1.0 + restitution) * relative * 0.5;
                            bodies[first].linear -= normal * impulse;
                            bodies[second].linear += normal * impulse;
                        }
                    }
                }
            }
            for body in &mut bodies {
                let lowest = body
                    .local
                    .iter()
                    .map(|point| (body.rotation * *point).y)
                    .fold(f32::INFINITY, f32::min)
                    + body.center.y;
                if lowest < floor {
                    body.center.y += floor - lowest;
                    if body.linear.y < 0.0 {
                        body.linear.y = -body.linear.y * restitution;
                        if body.linear.y < 0.2 {
                            body.linear.y = 0.0;
                        }
                    }
                    body.linear.x *= 0.985;
                    body.linear.z *= 0.985;
                    body.angular *= 0.9;
                }
            }
        }
    }

    if !generated {
        let mut velocity = vec![Vec3::ZERO; out.positions.len()];
        for index in 0..out.positions.len() {
            let body = &bodies[point_body[index]];
            let local = body.local[point_local[index]];
            let offset = body.rotation * local;
            out.positions[index] = body.center + offset;
            velocity[index] = body.linear + body.angular.cross(offset);
        }
        out.compute_normals();
        out.attributes.vectors.insert("v".to_string(), velocity);
        return out;
    }

    let mut merged = Geometry::new();
    for body in &bodies {
        let base = merged.positions.len() as u32;
        for local in &body.local {
            let offset = body.rotation * *local;
            merged.add_point(
                body.center + offset,
                body.rotation * Vec3::Y,
                body.color,
                0.01,
            );
        }
        merged
            .indices
            .extend(body.triangles.iter().map(|index| index + base));
    }
    merged.compute_normals();
    let mut velocity = Vec::with_capacity(merged.positions.len());
    for body in &bodies {
        for local in &body.local {
            let offset = body.rotation * *local;
            velocity.push(body.linear + body.angular.cross(offset));
        }
    }
    merged.attributes.vectors.insert("v".to_string(), velocity);
    merged
}

fn find_root(parent: &mut [u32], mut index: u32) -> u32 {
    while parent[index as usize] != index {
        parent[index as usize] = parent[parent[index as usize] as usize];
        index = parent[index as usize];
    }
    index
}

// ---- FLIP / particle fluid ----------------------------------------------------

/// A particle-grid fluid in a closed box: gravity, density relaxation with a
/// spatial hash, wall collisions, viscosity and a particle-to-grid pressure
/// projection with a PIC velocity blend.
pub fn flip(p: &Values) -> Geometry {
    let time = p.f(0).max(0.0);
    let count = p.iv(1).clamp(64, 1024) as usize;
    let gravity = p.f(2);
    let iterations = p.iv(3).clamp(1, 8) as usize;
    let viscosity = p.f(4).clamp(0.0, 1.0);
    let size = p.f(5).clamp(0.5, 8.0);
    let seed = p.iv(6) as u32;
    let half = size * 0.5;
    let spacing = (size * size * size / count as f32).cbrt() * 1.05;
    let smoothing = (spacing * 1.9).max(0.02);
    let dt = 1.0 / 60.0;
    let steps = (time * 60.0).ceil().clamp(0.0, 180.0) as usize;

    let side = (count as f32).cbrt().ceil() as usize;
    let block = spacing * side as f32 * 0.5;
    let mut positions = Vec::with_capacity(count);
    for index in 0..count {
        let x = index % side;
        let y = (index / side) % side;
        let z = index / (side * side);
        let jitter = |salt: u32| (hash(index as u32, seed ^ salt) - 0.5) * spacing * 0.25;
        positions.push(Vec3::new(
            (x as f32 + 0.5) * spacing - block + jitter(0x51ed),
            (size * 0.45 + y as f32 * spacing + jitter(0x2f1d)).min(size * 0.95),
            (z as f32 + 0.5) * spacing - block + jitter(0x7a3b),
        ));
    }
    let rho0 = (0..count)
        .map(|index| density_at(&positions, index, smoothing))
        .sum::<f32>()
        / count as f32;
    let rho0 = rho0.max(1e-3);
    let mut velocity = vec![Vec3::new(0.0, -0.4, 0.0); count];

    for _ in 0..steps {
        let start = positions.clone();
        for index in 0..count {
            velocity[index] += Vec3::Y * gravity * dt;
            positions[index] += velocity[index] * dt;
        }
        clamp_box(&mut positions, half, size);
        for _ in 0..iterations {
            let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
            for (index, point) in positions.iter().enumerate() {
                grid.entry(cell_key(*point, smoothing))
                    .or_default()
                    .push(index);
            }
            let mut lambda = vec![0.0f32; count];
            for index in 0..count {
                let mut density = 0.0f32;
                let mut gradient = 0.0f32;
                for_each_neighbour(&grid, positions[index], smoothing, |other| {
                    let offset = positions[index] - positions[other];
                    density += poly6(offset.length_squared(), smoothing);
                    if other != index {
                        gradient += spiky_gradient(offset, smoothing).length_squared();
                    }
                });
                let constraint = density / rho0 - 1.0;
                lambda[index] = -constraint / (gradient + 1e-4);
            }
            let mut delta = vec![Vec3::ZERO; count];
            for index in 0..count {
                for_each_neighbour(&grid, positions[index], smoothing, |other| {
                    let offset = positions[index] - positions[other];
                    if offset.length_squared() >= smoothing * smoothing {
                        return;
                    }
                    delta[index] +=
                        (lambda[index] + lambda[other]) * spiky_gradient(offset, smoothing);
                });
            }
            for index in 0..count {
                positions[index] += delta[index] / rho0;
            }
            clamp_box(&mut positions, half, size);
        }
        for index in 0..count {
            let target = (positions[index] - start[index]) / dt;
            velocity[index] =
                velocity[index].lerp(target, 0.6) * (1.0 - viscosity * dt * 4.0).clamp(0.0, 1.0);
        }
        // FLIP transfer: scatter particle velocity to a coarse grid, project
        // it to be divergence free, then interpolate the projected velocity
        // back to the particles.
        flip_grid_project(&positions, &mut velocity, half, size);
    }

    let mut out = Geometry::with_capacity(count, 0);
    let mut densities = Vec::with_capacity(count);
    for index in 0..count {
        let density = density_at(&positions, index, smoothing);
        out.add_point(
            positions[index],
            Vec3::Y,
            Vec3::new(0.22, 0.58, 1.0),
            (spacing * 0.38).max(0.01),
        );
        densities.push(density);
    }
    out.attributes
        .floats
        .insert("density".to_string(), densities);
    out
}

/// Particle-to-grid velocity transfer, pressure projection and grid-to-
/// particle interpolation. This is the grid half of a FLIP/PIC fluid.
fn flip_grid_project(positions: &[Vec3], velocity: &mut [Vec3], half: f32, size: f32) {
    let n = 12usize;
    let spacing = size / (n - 1) as f32;
    let grid = Grid {
        nx: n,
        ny: n,
        nz: n,
        dx: spacing,
        dy: spacing,
        dz: spacing,
    };
    let mut field = vec![Vec3::ZERO; grid.len()];
    let mut weight = vec![0.0f32; grid.len()];
    for (point, speed) in positions.iter().zip(velocity.iter()) {
        let gx = ((point.x + half) / spacing).clamp(0.0, (n - 1) as f32);
        let gy = (point.y / spacing).clamp(0.0, (n - 1) as f32);
        let gz = ((point.z + half) / spacing).clamp(0.0, (n - 1) as f32);
        let (x0, y0, z0) = (
            gx.floor() as usize,
            gy.floor() as usize,
            gz.floor() as usize,
        );
        let (x1, y1, z1) = (
            (x0 + 1).min(n - 1),
            (y0 + 1).min(n - 1),
            (z0 + 1).min(n - 1),
        );
        let (fx, fy, fz) = (gx - x0 as f32, gy - y0 as f32, gz - z0 as f32);
        for (x, wx) in [(x0, 1.0 - fx), (x1, fx)] {
            for (y, wy) in [(y0, 1.0 - fy), (y1, fy)] {
                for (z, wz) in [(z0, 1.0 - fz), (z1, fz)] {
                    let w = wx * wy * wz;
                    if w <= 0.0 {
                        continue;
                    }
                    let index = grid.index(x, y, z);
                    field[index] += *speed * w;
                    weight[index] += w;
                }
            }
        }
    }
    for (value, count) in field.iter_mut().zip(&weight) {
        if *count > 0.0 {
            *value /= *count;
        }
    }
    project(&mut field, &grid, 8);
    for (point, speed) in positions.iter().zip(velocity.iter_mut()) {
        let sx = ((point.x + half) / spacing).clamp(0.0, (n - 1) as f32 - 0.001);
        let sy = (point.y / spacing).clamp(0.0, (n - 1) as f32 - 0.001);
        let sz = ((point.z + half) / spacing).clamp(0.0, (n - 1) as f32 - 0.001);
        let projected = sample_vector(&field, &grid, sx, sy, sz);
        *speed = speed.lerp(projected, 0.5);
    }
}

fn clamp_box(positions: &mut [Vec3], half: f32, height: f32) {
    for point in positions {
        point.x = point.x.clamp(-half * 0.98, half * 0.98);
        point.z = point.z.clamp(-half * 0.98, half * 0.98);
        point.y = point.y.clamp(0.0, height * 0.98);
    }
}

fn cell_key(point: Vec3, size: f32) -> (i32, i32, i32) {
    (
        (point.x / size).floor() as i32,
        (point.y / size).floor() as i32,
        (point.z / size).floor() as i32,
    )
}

fn for_each_neighbour(
    grid: &HashMap<(i32, i32, i32), Vec<usize>>,
    point: Vec3,
    size: f32,
    mut visit: impl FnMut(usize),
) {
    let (x, y, z) = cell_key(point, size);
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if let Some(bucket) = grid.get(&(x + dx, y + dy, z + dz)) {
                    for index in bucket {
                        visit(*index);
                    }
                }
            }
        }
    }
}

fn density_at(positions: &[Vec3], index: usize, size: f32) -> f32 {
    let mut density = 0.0;
    for point in positions {
        density += poly6((positions[index] - *point).length_squared(), size);
    }
    density
}

fn poly6(squared: f32, size: f32) -> f32 {
    let radius = size * size;
    if squared >= radius {
        return 0.0;
    }
    let difference = radius - squared;
    315.0 / (64.0 * PI * size.powi(9)) * difference * difference * difference
}

fn spiky_gradient(offset: Vec3, size: f32) -> Vec3 {
    let length = offset.length();
    if length < 1e-6 || length >= size {
        return Vec3::ZERO;
    }
    let scale = -45.0 / (PI * size.powi(6)) * (size - length) * (size - length) / length;
    offset * scale
}

// ---- pyro ---------------------------------------------------------------------

struct Grid {
    nx: usize,
    ny: usize,
    nz: usize,
    dx: f32,
    dy: f32,
    dz: f32,
}

impl Grid {
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.nx * (y + self.ny * z)
    }

    fn len(&self) -> usize {
        self.nx * self.ny * self.nz
    }
}

/// Eulerian smoke: semi-Lagrangian advection, buoyancy, cooling and a Jacobi
/// pressure projection. Visible density becomes a warm point cloud.
pub fn pyro(p: &Values) -> Geometry {
    let time = p.f(0).max(0.0);
    let resolution = p.iv(1).clamp(8, 32) as usize;
    let buoyancy = p.f(2).clamp(0.0, 30.0);
    let dissipation = p.f(3).clamp(0.0, 5.0);
    let wind = p.v(4);
    let radius = p.f(5).clamp(0.05, 1.5);
    let max_steps = p.iv(6).clamp(1, 120) as usize;
    let grid = Grid {
        nx: resolution,
        ny: resolution * 3 / 2,
        nz: resolution,
        dx: 2.0 / (resolution - 1).max(1) as f32,
        dy: 3.0 / (resolution * 3 / 2 - 1).max(1) as f32,
        dz: 2.0 / (resolution - 1).max(1) as f32,
    };
    let dt = 1.0 / 30.0;
    let steps = (time * 30.0).ceil().clamp(0.0, max_steps as f32) as usize;
    let mut density = vec![0.0f32; grid.len()];
    let mut velocity = vec![Vec3::ZERO; grid.len()];
    let source = Vec3::new(0.0, 0.3, 0.0);

    for step in 0..steps {
        let now = step as f32 * dt;
        // Inject smoke around the source.
        for z in 1..grid.nz - 1 {
            for y in 1..grid.ny - 1 {
                for x in 1..grid.nx - 1 {
                    let world = world_position(&grid, x, y, z);
                    let distance = world.distance(source);
                    if distance < radius {
                        let index = grid.index(x, y, z);
                        density[index] = (density[index] + dt * 9.0).min(4.0);
                        velocity[index].y += dt * 3.0;
                    }
                }
            }
        }

        // Semi-Lagrangian advection, sampled at the previous step.
        let old_density = density.clone();
        let old_velocity = velocity.clone();
        for z in 0..grid.nz {
            for y in 0..grid.ny {
                for x in 0..grid.nx {
                    let index = grid.index(x, y, z);
                    let v = old_velocity[index];
                    let sx = x as f32 - v.x * dt / grid.dx;
                    let sy = y as f32 - v.y * dt / grid.dy;
                    let sz = z as f32 - v.z * dt / grid.dz;
                    density[index] = sample_scalar(&old_density, &grid, sx, sy, sz);
                    let advected = sample_vector(&old_velocity, &grid, sx, sy, sz);
                    velocity[index] = advected;
                }
            }
        }

        for z in 1..grid.nz - 1 {
            for y in 1..grid.ny - 1 {
                for x in 1..grid.nx - 1 {
                    let index = grid.index(x, y, z);
                    // A gentle deterministic swirl plus the wind parameter.
                    let swirl = Vec3::new(
                        (now * 1.7 + y as f32 * 0.4).sin() * 0.25,
                        0.0,
                        (now * 1.3 + x as f32 * 0.35).cos() * 0.25,
                    );
                    velocity[index] += wind * dt + swirl * dt;
                    velocity[index].y += buoyancy * density[index] * dt * 0.35;
                    density[index] *= (1.0 - dissipation * dt).clamp(0.0, 1.0);
                }
            }
        }

        project(&mut velocity, &grid, 8);
        // No flow through the floor: clamp the bottom boundary layer.
        for z in 0..grid.nz {
            for x in 0..grid.nx {
                let index = grid.index(x, 0, z);
                velocity[index].y = velocity[index].y.max(0.0);
            }
        }
    }

    let mut out = Geometry::with_capacity(grid.len(), 0);
    let mut densities = Vec::new();
    for z in 1..grid.nz - 1 {
        for y in 1..grid.ny - 1 {
            for x in 1..grid.nx - 1 {
                let value = density[grid.index(x, y, z)];
                if value > 0.035 {
                    let strength = (value * 0.6).clamp(0.0, 1.0);
                    let color =
                        Vec3::new(0.32, 0.33, 0.36).lerp(Vec3::new(1.0, 0.46, 0.14), strength);
                    out.add_point(
                        world_position(&grid, x, y, z),
                        Vec3::Y,
                        color,
                        grid.dx * 0.8,
                    );
                    densities.push(value);
                }
            }
        }
    }
    out.attributes
        .floats
        .insert("density".to_string(), densities);
    out
}

fn world_position(grid: &Grid, x: usize, y: usize, z: usize) -> Vec3 {
    Vec3::new(
        -1.0 + x as f32 * grid.dx,
        y as f32 * grid.dy,
        -1.0 + z as f32 * grid.dz,
    )
}

fn sample_scalar(field: &[f32], grid: &Grid, x: f32, y: f32, z: f32) -> f32 {
    let x = x.clamp(0.0, grid.nx as f32 - 1.001);
    let y = y.clamp(0.0, grid.ny as f32 - 1.001);
    let z = z.clamp(0.0, grid.nz as f32 - 1.001);
    let (x0, y0, z0) = (x.floor() as usize, y.floor() as usize, z.floor() as usize);
    let (x1, y1, z1) = (
        (x0 + 1).min(grid.nx - 1),
        (y0 + 1).min(grid.ny - 1),
        (z0 + 1).min(grid.nz - 1),
    );
    let (fx, fy, fz) = (x - x0 as f32, y - y0 as f32, z - z0 as f32);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c00 = lerp(
        field[grid.index(x0, y0, z0)],
        field[grid.index(x1, y0, z0)],
        fx,
    );
    let c10 = lerp(
        field[grid.index(x0, y1, z0)],
        field[grid.index(x1, y1, z0)],
        fx,
    );
    let c01 = lerp(
        field[grid.index(x0, y0, z1)],
        field[grid.index(x1, y0, z1)],
        fx,
    );
    let c11 = lerp(
        field[grid.index(x0, y1, z1)],
        field[grid.index(x1, y1, z1)],
        fx,
    );
    lerp(lerp(c00, c10, fy), lerp(c01, c11, fy), fz)
}

fn sample_vector(field: &[Vec3], grid: &Grid, x: f32, y: f32, z: f32) -> Vec3 {
    let x = x.clamp(0.0, grid.nx as f32 - 1.001);
    let y = y.clamp(0.0, grid.ny as f32 - 1.001);
    let z = z.clamp(0.0, grid.nz as f32 - 1.001);
    let (x0, y0, z0) = (x.floor() as usize, y.floor() as usize, z.floor() as usize);
    let (x1, y1, z1) = (
        (x0 + 1).min(grid.nx - 1),
        (y0 + 1).min(grid.ny - 1),
        (z0 + 1).min(grid.nz - 1),
    );
    let (fx, fy, fz) = (x - x0 as f32, y - y0 as f32, z - z0 as f32);
    let lerp = |a: Vec3, b: Vec3, t: f32| a.lerp(b, t);
    let c00 = lerp(
        field[grid.index(x0, y0, z0)],
        field[grid.index(x1, y0, z0)],
        fx,
    );
    let c10 = lerp(
        field[grid.index(x0, y1, z0)],
        field[grid.index(x1, y1, z0)],
        fx,
    );
    let c01 = lerp(
        field[grid.index(x0, y0, z1)],
        field[grid.index(x1, y0, z1)],
        fx,
    );
    let c11 = lerp(
        field[grid.index(x0, y1, z1)],
        field[grid.index(x1, y1, z1)],
        fx,
    );
    lerp(lerp(c00, c10, fy), lerp(c01, c11, fy), fz)
}

fn project(velocity: &mut [Vec3], grid: &Grid, iterations: usize) {
    let mut pressure = vec![0.0f32; grid.len()];
    for _ in 0..iterations {
        for z in 1..grid.nz - 1 {
            for y in 1..grid.ny - 1 {
                for x in 1..grid.nx - 1 {
                    let index = grid.index(x, y, z);
                    // Forward differences for divergence and backward
                    // differences for the gradient give a compact 7-point
                    // Laplacian, so the pressure solve does not leave a
                    // checkerboard mode behind.
                    let divergence = (velocity[grid.index(x + 1, y, z)].x
                        - velocity[grid.index(x, y, z)].x)
                        / grid.dx
                        + (velocity[grid.index(x, y + 1, z)].y - velocity[grid.index(x, y, z)].y)
                            / grid.dy
                        + (velocity[grid.index(x, y, z + 1)].z - velocity[grid.index(x, y, z)].z)
                            / grid.dz;
                    let neighbours = pressure[grid.index(x - 1, y, z)]
                        + pressure[grid.index(x + 1, y, z)]
                        + pressure[grid.index(x, y - 1, z)]
                        + pressure[grid.index(x, y + 1, z)]
                        + pressure[grid.index(x, y, z - 1)]
                        + pressure[grid.index(x, y, z + 1)];
                    pressure[index] = (neighbours - divergence * grid.dx * grid.dx) / 6.0;
                }
            }
        }
    }
    for z in 1..grid.nz - 1 {
        for y in 1..grid.ny - 1 {
            for x in 1..grid.nx - 1 {
                let index = grid.index(x, y, z);
                velocity[index].x -=
                    (pressure[index] - pressure[grid.index(x - 1, y, z)]) / grid.dx;
                velocity[index].y -=
                    (pressure[index] - pressure[grid.index(x, y - 1, z)]) / grid.dy;
                velocity[index].z -=
                    (pressure[index] - pressure[grid.index(x, y, z - 1)]) / grid.dz;
            }
        }
    }
}

// ---- ripple solver ------------------------------------------------------------

/// The damped 2D wave field on a square heightfield. The Ripple SOP rebuilds
/// it from time zero on every cook; a DOP object keeps the same field between
/// frames, so the solver is written once and stepped by whoever owns it.
#[derive(Clone, Debug)]
pub struct RippleField {
    pub resolution: usize,
    pub size: f32,
    pub speed: f32,
    pub damping: f32,
    pub source_radius: f32,
    pub amplitude: f32,
    pub height: Vec<f32>,
    pub velocity: Vec<f32>,
}

impl RippleField {
    pub fn new(
        resolution: usize,
        size: f32,
        speed: f32,
        damping: f32,
        source_radius: f32,
        amplitude: f32,
    ) -> Self {
        let resolution = resolution.clamp(16, 256);
        Self {
            resolution,
            size: size.clamp(0.5, 20.0),
            speed: speed.clamp(0.1, 30.0),
            damping: damping.clamp(0.8, 1.0),
            source_radius: source_radius.clamp(0.05, 2.0),
            amplitude: amplitude.clamp(0.0, 10.0),
            height: vec![0.0; resolution * resolution],
            velocity: vec![0.0; resolution * resolution],
        }
    }

    /// Rebuild a field from stored arrays, as a DOP state does on resume.
    pub fn restore(&mut self, height: &[f32], velocity: &[f32]) {
        let count = (self.resolution * self.resolution).min(height.len());
        for index in 0..count {
            self.height[index] = height[index];
        }
        let count = (self.resolution * self.resolution).min(velocity.len());
        for index in 0..count {
            self.velocity[index] = velocity[index];
        }
    }

    pub fn spacing(&self) -> f32 {
        self.size / (self.resolution.saturating_sub(1)) as f32
    }

    /// Advance the field by `dt` seconds. The step is sub-stepped so the
    /// five-point Laplacian stays stable at every resolution and wave speed.
    pub fn advance(&mut self, dt: f32, sources: &[Vec2]) {
        let resolution = self.resolution;
        let spacing = self.spacing();
        let dt = dt.clamp(0.0, 0.25);
        let substeps = (self.speed * dt / (spacing * 0.5)).ceil().max(1.0) as usize;
        let sub_dt = dt / substeps as f32;
        let coefficient = self.speed * self.speed * sub_dt * sub_dt / (spacing * spacing);
        for _ in 0..substeps {
            for source in sources {
                let centre = (resolution as f32 - 1.0) * 0.5;
                let min_x = (source.x / spacing + centre).floor() as isize - 2;
                let max_x = (source.x / spacing + centre).ceil() as isize + 2;
                let min_z = (source.y / spacing + centre).floor() as isize - 2;
                let max_z = (source.y / spacing + centre).ceil() as isize + 2;
                for z in min_z.max(1)..=max_z.min(resolution as isize - 2) {
                    for x in min_x.max(1)..=max_x.min(resolution as isize - 2) {
                        let px = (x as f32 - (resolution as f32 - 1.0) * 0.5) * spacing;
                        let pz = (z as f32 - (resolution as f32 - 1.0) * 0.5) * spacing;
                        let distance = Vec2::new(px - source.x, pz - source.y).length();
                        let falloff = (-(distance * distance)
                            / (self.source_radius * self.source_radius))
                            .exp();
                        self.height[(z as usize) * resolution + x as usize] +=
                            self.amplitude * falloff * sub_dt;
                    }
                }
            }
            for z in 1..resolution - 1 {
                for x in 1..resolution - 1 {
                    let index = z * resolution + x;
                    let laplacian = self.height[index - 1]
                        + self.height[index + 1]
                        + self.height[index - resolution]
                        + self.height[index + resolution]
                        - 4.0 * self.height[index];
                    self.velocity[index] =
                        (self.velocity[index] + coefficient * laplacian) * self.damping;
                }
            }
            for index in 0..self.height.len() {
                self.height[index] += self.velocity[index];
            }
            // Fixed edges reflect the wave back into the field.
            for x in 0..resolution {
                self.height[x] = 0.0;
                self.velocity[x] = 0.0;
                let bottom = (resolution - 1) * resolution + x;
                self.height[bottom] = 0.0;
                self.velocity[bottom] = 0.0;
            }
            for z in 0..resolution {
                let left = z * resolution;
                let right = left + resolution - 1;
                self.height[left] = 0.0;
                self.velocity[left] = 0.0;
                self.height[right] = 0.0;
                self.velocity[right] = 0.0;
            }
        }
    }

    /// The field as a heightfield grid with `height`, `ripple` and
    /// `wave_velocity` attributes and rebuilt normals.
    pub fn geometry(&self) -> Geometry {
        let resolution = self.resolution;
        let spacing = self.spacing();
        let height = &self.height;
        let velocity = &self.velocity;
        let mut out = Geometry::with_capacity(
            resolution * resolution,
            (resolution - 1) * (resolution - 1) * 2,
        );
        for z in 0..resolution {
            for x in 0..resolution {
                let position = Vec3::new(
                    (x as f32 - (resolution as f32 - 1.0) * 0.5) * spacing,
                    height[z * resolution + x],
                    (z as f32 - (resolution as f32 - 1.0) * 0.5) * spacing,
                );
                let value = height[z * resolution + x];
                let color = Vec3::new(0.12, 0.32, 0.65)
                    .lerp(Vec3::new(0.55, 0.82, 1.0), value.clamp(0.0, 1.0) * 0.75);
                out.add_point(position, Vec3::Y, color, 1.0);
            }
        }
        let stride = resolution as u32;
        for z in 0..resolution as u32 - 1 {
            for x in 0..stride - 1 {
                let a = z * stride + x;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                out.add_tri(a, b, d);
                out.add_tri(a, d, c);
            }
        }
        out.attributes
            .floats
            .insert("height".to_string(), height.clone());
        out.attributes
            .floats
            .insert("ripple".to_string(), height.clone());
        out.attributes
            .floats
            .insert("wave_velocity".to_string(), velocity.clone());
        out.compute_normals();
        out
    }
}

/// A damped 2D wave equation on a square heightfield. Input points act as
/// sources; with no input, one source sits at the centre. The solver
/// sub-steps to keep the wave speed stable at every resolution.
pub fn ripple(input: Option<&Geometry>, p: &Values) -> Geometry {
    let time = p.f(0).max(0.0);
    let resolution = p.iv(1).clamp(16, 256) as usize;
    let size = p.f(2);
    let speed = p.f(3);
    let damping = p.f(4);
    let source_radius = p.f(5);
    let amplitude = p.f(6);

    let sources: Vec<Vec2> = match input.filter(|geo| !geo.positions.is_empty()) {
        Some(geometry) => geometry
            .positions
            .iter()
            .map(|position| Vec2::new(position.x, position.z))
            .collect(),
        None => vec![Vec2::ZERO],
    };
    let steps = (time * 60.0).ceil().clamp(0.0, 600.0) as usize;
    let mut field = RippleField::new(resolution, size, speed, damping, source_radius, amplitude);
    for _ in 0..steps {
        field.advance(1.0 / 60.0, &sources);
    }
    field.geometry()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn values(time: f32) -> Values {
        Values(vec![
            Value::Float(time),
            Value::Int(64),
            Value::Float(-9.8),
            Value::Float(2.0),
            Value::Float(0.5),
            Value::Float(3.0),
            Value::Int(7),
        ])
    }

    fn eight(time: f32) -> Values {
        Values(vec![
            Value::Float(time),
            Value::Float(-9.8),
            Value::Float(1.0),
            Value::Int(3),
            Value::Text("border".to_string()),
            Value::Float(0.0),
            Value::Float(0.02),
            Value::Bool(false),
        ])
    }

    fn rbd_values(time: f32) -> Values {
        Values(vec![
            Value::Float(time),
            Value::Float(-9.8),
            Value::Int(4),
            Value::Float(0.25),
            Value::Float(5.0),
            Value::Float(0.0),
            Value::Int(2),
            Value::Bool(false),
        ])
    }

    #[test]
    fn particles_are_born_and_die_on_time() {
        let early = particles(None, &values(0.5));
        assert!(early.point_count() > 0);
        assert_eq!(early.attributes.floats["age"].len(), early.point_count());
        assert!(
            early
                .positions
                .iter()
                .all(|point| point.is_finite() && point.y >= -0.001)
        );
        assert!(early.positions.iter().any(|point| point.y > 0.2));

        let late = particles(None, &values(5.0));
        assert_eq!(late.point_count(), 0);
    }

    #[test]
    fn particles_leave_the_floor_upward_after_the_bounce() {
        let mut rose = false;
        let mut bounced = false;
        for step in 1..=400 {
            let mut values = values(step as f32 * 0.005);
            values.0[1] = Value::Int(1);
            values.0[4] = Value::Float(1.0);
            values.0[5] = Value::Float(2.0);
            let out = particles(None, &values);
            if out.point_count() == 0 {
                continue;
            }
            let height = out.positions[0].y;
            let rising = out.attributes.vectors["v"][0].y;
            if height > 0.1 {
                rose = true;
            }
            if rose && height < 0.02 && rising > 0.05 {
                bounced = true;
            }
        }
        assert!(bounced, "a particle rebounds before gravity pulls it back");
    }

    #[test]
    fn a_point_emitter_moves_the_source() {
        let mut emitter = Geometry::with_capacity(1, 0);
        emitter.add_point(Vec3::new(5.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 0.05);
        let out = particles(Some(&emitter), &values(0.6));
        assert!(out.point_count() > 0);
        assert!(
            out.positions.iter().all(|point| point.x > 3.0),
            "every particle starts at the emitter"
        );
    }

    #[test]
    fn the_seed_changes_the_stream_but_not_the_count() {
        let a = particles(None, &values(0.7));
        let mut seeded = values(0.7);
        seeded.0[6] = Value::Int(99);
        let b = particles(None, &seeded);
        assert_eq!(a.point_count(), b.point_count());
        assert_ne!(a.positions[0], b.positions[0]);
    }

    #[test]
    fn vellum_cloth_falls_while_pinned_border_stays_put() {
        let rest = vellum(None, &eight(0.0));
        let dropped = vellum(None, &eight(2.0));
        assert_eq!(dropped.point_count(), rest.point_count());
        assert_eq!(dropped.tri_count(), rest.tri_count());
        assert_eq!(
            dropped.positions[0], rest.positions[0],
            "the border is pinned"
        );
        let centre = 7 * 15 + 7;
        assert!(
            dropped.positions[centre].y < rest.positions[centre].y - 0.05,
            "the centre sags, {} -> {}",
            rest.positions[centre].y,
            dropped.positions[centre].y
        );
        let lowest = dropped
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            lowest >= -0.001,
            "the cloth does not pass through the floor"
        );
        assert!(dropped.attributes.vectors.contains_key("v"));
    }

    #[test]
    fn rbd_bodies_fall_rest_and_rotate() {
        let start = rbd(None, &rbd_values(0.0));
        let fallen = rbd(None, &rbd_values(2.5));
        assert_eq!(fallen.point_count(), start.point_count());
        assert!(fallen.positions.iter().all(|point| point.y >= -0.001));
        let lowest = fallen
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(lowest < 0.2, "a body rests on the floor, lowest {lowest}");
        let normal = |geo: &Geometry| {
            let triangle = &geo.indices[0..3];
            (geo.positions[triangle[1] as usize] - geo.positions[triangle[0] as usize])
                .cross(geo.positions[triangle[2] as usize] - geo.positions[triangle[0] as usize])
                .normalize_or(Vec3::Y)
        };
        assert!(
            normal(&start).cross(normal(&fallen)).length() > 0.05,
            "the falling body keeps its spin"
        );
    }

    #[test]
    fn flip_particles_stay_in_the_container_and_spread() {
        let mut settings = eight(1.5);
        settings.0[1] = Value::Int(160);
        settings.0[2] = Value::Float(-9.8);
        settings.0[3] = Value::Int(2);
        settings.0[4] = Value::Float(0.1);
        settings.0[5] = Value::Float(2.0);
        settings.0[6] = Value::Int(3);
        let fluid = flip(&settings);
        assert!(fluid.point_count() > 100);
        assert!(fluid.positions.iter().all(|point| {
            point.is_finite()
                && point.x.abs() <= 1.01
                && point.z.abs() <= 1.01
                && (0.0..=2.01).contains(&point.y)
        }));
        let spread = fluid
            .positions
            .iter()
            .map(|point| Vec3::new(point.x, 0.0, point.z).length())
            .fold(0.0f32, f32::max);
        assert!(spread > 0.9, "the fluid spreads out, radius {spread}");
        let mut early = settings.clone();
        early.0[0] = Value::Float(0.0);
        assert_eq!(flip(&early).point_count(), fluid.point_count());
        assert!(fluid.attributes.floats.contains_key("density"));
    }

    #[test]
    fn pyro_smoke_rises_above_the_source() {
        let mut settings = eight(1.6);
        settings.0[1] = Value::Int(12);
        settings.0[2] = Value::Float(5.0);
        settings.0[3] = Value::Float(0.3);
        settings.0[4] = Value::Vec3(Vec3::ZERO);
        settings.0[5] = Value::Float(0.35);
        settings.0[6] = Value::Int(60);
        let smoke = pyro(&settings);
        assert!(smoke.point_count() > 20, "the plume is visible");
        let mean =
            smoke.positions.iter().map(|point| point.y).sum::<f32>() / smoke.point_count() as f32;
        assert!(mean > 0.6, "smoke rises, mean height {mean}");
        assert_eq!(
            smoke.attributes.floats["density"].len(),
            smoke.point_count()
        );
    }

    #[test]
    fn projection_reduces_divergence() {
        let grid = Grid {
            nx: 12,
            ny: 12,
            nz: 12,
            dx: 0.2,
            dy: 0.2,
            dz: 0.2,
        };
        let mut velocity: Vec<Vec3> = (0..grid.len())
            .map(|index| {
                let x = (index % grid.nx) as f32 / (grid.nx - 1) as f32;
                // A sine profile has no net flux through the box, so the
                // pressure projection can remove its divergence.
                Vec3::new((x * PI).sin() * 4.0, 0.0, 0.0)
            })
            .collect();
        let divergence = |field: &[Vec3]| {
            let mut total = 0.0;
            for z in 1..grid.nz - 1 {
                for y in 1..grid.ny - 1 {
                    for x in 1..grid.nx - 1 {
                        total += ((field[grid.index(x + 1, y, z)].x
                            - field[grid.index(x - 1, y, z)].x)
                            / (2.0 * grid.dx))
                            .abs();
                    }
                }
            }
            total
        };
        let before = divergence(&velocity);
        project(&mut velocity, &grid, 120);
        let after = divergence(&velocity);
        assert!(after < before * 0.7, "divergence {before} -> {after}");
    }
    #[test]
    fn ripple_sends_a_wave_out_from_the_source() {
        use crate::nodes::{Value, Values};
        let params = Values(vec![
            Value::Float(0.5),
            Value::Int(64),
            Value::Float(4.0),
            Value::Float(4.0),
            Value::Float(0.985),
            Value::Float(0.3),
            Value::Float(1.0),
            Value::Bool(false),
        ]);
        let out = ripple(None, &params);
        assert_eq!(out.point_count(), 64 * 64);
        assert_eq!(out.tri_count(), 63 * 63 * 2);
        let height = out
            .attributes
            .floats
            .get("ripple")
            .expect("ripple attribute");
        let centre = 32 * 64 + 32;
        assert!(height[centre] > 0.001, "centre {}", height[centre]);
        let away = (0..height.len()).any(|index| {
            let x = (index % 64) as f32;
            let z = (index / 64) as f32;
            let distance = ((x - 31.5).powi(2) + (z - 31.5).powi(2)).sqrt() * (4.0 / 63.0);
            distance > 0.4 && height[index].abs() > 1e-4
        });
        assert!(away, "no wave outside the source");
        assert_eq!(out.positions[0].y, 0.0, "fixed edge");
    }

    #[test]
    fn ripple_respects_damping() {
        use crate::nodes::{Value, Values};
        let make = |damping: f32| {
            Values(vec![
                Value::Float(1.0),
                Value::Int(48),
                Value::Float(4.0),
                Value::Float(4.0),
                Value::Float(damping),
                Value::Float(0.3),
                Value::Float(1.0),
                Value::Bool(false),
            ])
        };
        let live = ripple(None, &make(1.0));
        let damped = ripple(None, &make(0.9));
        let energy = |geo: &Geometry| {
            geo.attributes.floats["wave_velocity"]
                .iter()
                .map(|value| value * value)
                .sum::<f32>()
        };
        assert!(energy(&damped) < energy(&live));
        assert!(energy(&damped) > 0.0);
    }
}
