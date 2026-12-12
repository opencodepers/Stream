//! Scenario files for the DOP network. Every file in `tests/dop` is one
//! simulation, and the assertions below are the proof behind the parity rows.

use glam::{Vec2, Vec3};
use serde_json::Value as Json;

use crate::dop::{
    self, Collider, DopState, MicroSolver, Network, ObjectKind, RigidSettings, RippleSettings,
    WireSettings,
};
use crate::geometry::Geometry;

fn number(scenario: &Json, key: &str) -> f32 {
    scenario[key].as_f64().unwrap_or(0.0) as f32
}

fn integer(scenario: &Json, key: &str) -> i32 {
    scenario[key].as_f64().unwrap_or(0.0) as i32
}

fn vector(scenario: &Json, key: &str) -> Vec3 {
    let fallback = [0.0, 0.0, 0.0];
    let values = scenario[key]
        .as_array()
        .map(|values| {
            [
                values.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
                values.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
                values.get(2).and_then(Json::as_f64).unwrap_or(0.0) as f32,
            ]
        })
        .unwrap_or(fallback);
    Vec3::new(values[0], values[1], values[2])
}

fn operation(scenario: &Json) -> &str {
    scenario["op"].as_str().unwrap_or("")
}

fn build_network(scenario: &Json) -> Network {
    let op = operation(scenario);
    let kind = match op {
        "ripple" => ObjectKind::Ripple,
        "wire" => ObjectKind::Wire,
        _ => ObjectKind::Rigid,
    };
    let mut solvers = vec![MicroSolver::Gravity(vector(scenario, "gravity"))];
    if op == "ripple" {
        solvers.push(MicroSolver::Ripple(RippleSettings {
            resolution: integer(scenario, "resolution"),
            size: number(scenario, "size"),
            speed: number(scenario, "speed"),
            damping: number(scenario, "damping"),
            amplitude: number(scenario, "amplitude"),
        }));
    }
    if op == "wire" {
        solvers.push(MicroSolver::Wire(WireSettings {
            segments: integer(scenario, "segments").max(2) as u32,
            stiffness: number(scenario, "stiffness"),
            elasticity: number(scenario, "elasticity"),
            plasticity: number(scenario, "plasticity"),
            iterations: integer(scenario, "iterations").max(1) as u32,
        }));
    }
    solvers.push(MicroSolver::Rigid(RigidSettings {
        restitution: number(scenario, "restitution"),
        friction: number(scenario, "friction"),
        floor: number(scenario, "floor"),
        iterations: integer(scenario, "iterations").max(1) as u32,
    }));
    if let Some(spawn_frame) = scenario.get("spawn_frame") {
        solvers.insert(
            0,
            MicroSolver::Spawn(dop::SpawnSettings {
                frame: spawn_frame.as_i64().unwrap_or(1) as i32,
                count: integer(scenario, "spawn_count").max(1) as u32,
                position: vector(scenario, "spawn_at"),
                radius: number(scenario, "spawn_radius").max(0.01),
                mass: number(scenario, "mass").max(0.001),
                velocity: Vec3::ZERO,
                lifetime: None,
            }),
        );
    }
    if scenario.get("lifetime").is_some() && op == "lifetime" {
        solvers.push(MicroSolver::Lifetime(1.0));
    }
    let lifetime = scenario
        .get("lifetime")
        .and_then(Json::as_f64)
        .map(|seconds| seconds as f32)
        .filter(|seconds| *seconds > 0.0);
    let mut colliders = Vec::new();
    if scenario.get("collider_center").is_some() {
        colliders.push(Collider {
            center: vector(scenario, "collider_center"),
            radius: number(scenario, "collider_radius"),
            extent: scenario.get("extent").map(|_| vector(scenario, "extent")),
        });
    }
    Network {
        name: "sim".to_string(),
        kind,
        mass: number(scenario, "mass").max(0.001),
        lifetime,
        radius: number(scenario, "radius"),
        fps: number(scenario, "fps").max(1.0),
        cache: String::new(),
        resume: false,
        write: false,
        solvers,
        colliders,
    }
}

fn object_geometry(scenario: &Json) -> Vec<Geometry> {
    let start = match scenario.get("start") {
        Some(_) => vector(scenario, "start"),
        None => Vec3::new(0.0, 3.0, 0.0),
    };
    match operation(scenario) {
        "ripple" => {
            let mut geometry = Geometry::new();
            geometry.add_point(start, Vec3::Y, Vec3::ONE, 1.0);
            vec![geometry]
        }
        "wire" => {
            let mut geometry = Geometry::new();
            geometry.add_point(start, Vec3::Y, Vec3::ONE, 1.0);
            geometry.add_point(vector(scenario, "end"), Vec3::Y, Vec3::ONE, 1.0);
            vec![geometry]
        }
        _ => {
            let mut geometry = dop::ball(number(scenario, "radius").max(0.01));
            for position in &mut geometry.positions {
                *position += start;
            }
            vec![geometry]
        }
    }
}

fn sources(geometry: &[Geometry]) -> Vec<Vec2> {
    let Some(first) = geometry.first() else {
        return vec![Vec2::ZERO];
    };
    if first.positions.is_empty() {
        return vec![Vec2::ZERO];
    }
    first
        .positions
        .iter()
        .map(|position| Vec2::new(position.x, position.z))
        .collect()
}

fn resume_text(state: &DopState) -> String {
    serde_json::to_string(state).expect("state json")
}

fn scenario_files() -> Vec<(String, Json)> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/dop");
    let mut files: Vec<(String, Json)> = std::fs::read_dir(&directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| {
                    entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "json")
                })
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let text = std::fs::read_to_string(entry.path()).ok()?;
                    let scenario: Json = serde_json::from_str(&text)
                        .unwrap_or_else(|error| panic!("{name} is not valid JSON: {error}"));
                    Some((name, scenario))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

#[test]
fn every_dop_scenario_file_passes() {
    let files = scenario_files();
    assert!(files.len() >= 9, "only {} DOP scenarios found", files.len());
    for (name, scenario) in files {
        let network = build_network(&scenario);
        let objects = object_geometry(&scenario);
        let sources = sources(&objects);
        let frames = integer(&scenario, "frames").max(1);
        let op = operation(&scenario);
        match op {
            "resume" => {
                let resume_from = integer(&scenario, "resume_from");
                let fresh = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let directory = std::env::temp_dir()
                    .join(format!("stream-dop-scenario-{}-{name}", std::process::id()));
                let _ = std::fs::remove_dir_all(&directory);
                let cache = directory.to_string_lossy().to_string();
                let mut writer = build_network(&scenario);
                writer.cache = cache.clone();
                writer.write = true;
                let first = dop::cook(&writer, &objects, &sources, resume_from)
                    .unwrap_or_else(|error| panic!("{name} writer: {error}"));
                assert_eq!(first.state.frame, resume_from, "{name}");
                let mut reader = build_network(&scenario);
                reader.cache = cache.clone();
                reader.resume = true;
                let resumed = dop::cook(&reader, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name} reader: {error}"));
                assert_eq!(resumed.resumed_from, Some(resume_from), "{name}");
                assert_eq!(resumed.stepped, frames - resume_from, "{name}");
                assert_eq!(
                    resume_text(&fresh.state),
                    resume_text(&resumed.state),
                    "{name}: the resumed state differs from the fresh one"
                );
                let _ = std::fs::remove_dir_all(&directory);
            }
            "settle" => {
                let cook = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(cook.state.objects.len(), 1, "{name}");
                let object = &cook.state.objects[0];
                let rest = network
                    .colliders
                    .first()
                    .map(|collider| collider.center.y)
                    .unwrap_or(number(&scenario, "floor"))
                    + object.radius;
                assert!(
                    (object.position.y - rest).abs() < 0.05,
                    "{name}: the body should rest at {rest}, it is at {}",
                    object.position.y
                );
                assert!(
                    object.velocity.length() < 1e-3,
                    "{name}: the body should stop, speed {}",
                    object.velocity.length()
                );
            }
            "sphere" | "box" => {
                let cook = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let object = &cook.state.objects[0];
                let collider = network.colliders[0];
                let centre = collider.center;
                match collider.extent {
                    Some(extent) => assert!(
                        object.position.y >= centre.y + extent.y.abs() + object.radius - 1e-3,
                        "{name}: the body is inside the box at y = {}",
                        object.position.y
                    ),
                    None => {
                        let gap = object.position.distance(centre);
                        assert!(
                            gap >= collider.radius + object.radius - 1e-3,
                            "{name}: the body is inside the sphere, gap {gap}"
                        );
                    }
                }
            }
            "spawn" => {
                let spawn_frame = integer(&scenario, "spawn_frame");
                let before = dop::cook(&network, &objects, &sources, spawn_frame - 1)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let after = dop::cook(&network, &objects, &sources, spawn_frame)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let expected = integer(&scenario, "spawn_count").max(1) as usize;
                assert_eq!(before.state.objects.len(), 1, "{name} before");
                assert_eq!(after.state.objects.len(), 1 + expected, "{name} after");
                let ids: Vec<u32> = after.state.objects.iter().map(|object| object.id).collect();
                assert_eq!(
                    ids,
                    (1..=ids.len() as u32).collect::<Vec<_>>(),
                    "{name}: ids are unique and increasing"
                );
            }
            "lifetime" => {
                let cook = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert!(
                    cook.state.objects.is_empty(),
                    "{name}: {} objects should have expired",
                    cook.state.objects.len()
                );
            }
            "ripple" => {
                let cook = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let object = &cook.state.objects[0];
                let heights = &object.geometry.attributes.floats["ripple"];
                let highest = heights.iter().copied().fold(f32::MIN, f32::max);
                assert!(
                    highest > number(&scenario, "min_height"),
                    "{name}: the highest point is {highest}"
                );
                assert!(
                    heights.iter().all(|height| height.is_finite()),
                    "{name}: the field holds a non-finite height"
                );
                let resolution = integer(&scenario, "resolution") as usize;
                let corners = [
                    0,
                    resolution - 1,
                    (resolution - 1) * resolution,
                    resolution * resolution - 1,
                ];
                assert!(
                    corners.iter().all(|index| heights[*index] == 0.0),
                    "{name}: the field edge must stay at rest"
                );
            }
            "wire" => {
                let cook = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let object = &cook.state.objects[0];
                let points = object.geometry.point_count();
                let start = vector(&scenario, "start");
                let end = vector(&scenario, "end");
                assert_eq!(
                    points,
                    integer(&scenario, "segments") as usize + 1,
                    "{name}"
                );
                let middle = object.geometry.positions[points / 2];
                assert!(
                    middle.y < start.y - number(&scenario, "min_sag"),
                    "{name}: the middle only reached {}",
                    middle.y
                );
                assert!(
                    object.geometry.positions[0].distance(start) < 0.05,
                    "{name}: the first pin moved to {:?}",
                    object.geometry.positions[0]
                );
                assert!(
                    object.geometry.positions[points - 1].distance(end) < 0.05,
                    "{name}: the last pin moved to {:?}",
                    object.geometry.positions[points - 1]
                );
            }
            "bridge" => {
                let cook = dop::cook(&network, &objects, &sources, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let geometry = dop::state_to_geometry(&cook.state);
                let points = geometry.point_count();
                for name in ["dop_id", "dop_mass", "dop_lifetime", "dop_speed"] {
                    assert_eq!(
                        geometry.attributes.floats[name].len(),
                        points,
                        "{name}: every point carries the attribute"
                    );
                }
                assert_eq!(
                    geometry.prim_attributes.floats["dop_id"].len(),
                    geometry.tri_count(),
                    "every primitive carries dop_id"
                );
                assert_eq!(
                    geometry.detail_attributes.floats["dop_frame"][0],
                    frames as f32
                );
                assert_eq!(
                    geometry.detail_attributes.floats["dop_objects"][0],
                    cook.state.objects.len() as f32
                );
                assert!(
                    geometry
                        .positions
                        .iter()
                        .all(|position| position.is_finite())
                );
            }
            other => panic!("{name}: unknown op {other}"),
        }
    }
}
