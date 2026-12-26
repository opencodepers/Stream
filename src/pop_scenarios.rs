//! Scenario files for the POP network. Every file in `tests/pop` is one
//! particle cook, and the assertions below are the proof behind the rows.

use glam::Vec3;
use serde_json::Value as Json;

use crate::geometry::Geometry;
use crate::pop::{
    self, Age, Birth, BirthMode, Collision, CollisionMode, EmitMode, EmitVelocity, Force, Group,
    GroupFilter, Network, PopNode, PopState,
};

fn number(scenario: &Json, key: &str) -> f32 {
    scenario[key].as_f64().unwrap_or(0.0) as f32
}

fn integer(scenario: &Json, key: &str) -> i32 {
    scenario[key].as_f64().unwrap_or(0.0) as i32
}

fn vector(scenario: &Json, key: &str) -> Vec3 {
    let values = scenario[key].as_array();
    let component = |index: usize| {
        values
            .and_then(|values| values.get(index))
            .and_then(Json::as_f64)
            .unwrap_or(0.0) as f32
    };
    Vec3::new(component(0), component(1), component(2))
}

fn operation(scenario: &Json) -> &str {
    scenario["op"].as_str().unwrap_or("")
}

fn filter(index: i32) -> GroupFilter {
    match index {
        1 => GroupFilter::Only(0),
        2 => GroupFilter::Only(1),
        _ => GroupFilter::All,
    }
}

fn build_network(scenario: &Json) -> Network {
    let op = operation(scenario);
    let mut nodes = vec![PopNode::Birth(Birth {
        rate: number(scenario, "rate"),
        life: number(scenario, "life"),
        life_variance: number(scenario, "life_variance"),
        mode: if scenario["birth_mode"].as_str() == Some("volume") {
            BirthMode::Volume
        } else {
            BirthMode::Surface
        },
        group: integer(scenario, "birth_group"),
        radius: number(scenario, "radius"),
    })];
    nodes.push(PopNode::EmitVelocity(EmitVelocity {
        mode: match scenario["emit_mode"].as_str() {
            Some("cone") => EmitMode::Cone,
            Some("inherit") => EmitMode::Inherit,
            _ => EmitMode::Normal,
        },
        speed: number(scenario, "emit_speed"),
        cone_angle: number(scenario, "cone_angle"),
    }));
    nodes.push(PopNode::Force(Force {
        gravity: vector(scenario, "gravity"),
        wind: vector(scenario, "wind"),
        drag: number(scenario, "drag"),
        group: filter(integer(scenario, "force_group")),
        wind_noise: 0.0,
        wind_scale: 0.8,
        seed: 3,
        vortex: 0.0,
        vortex_axis: Vec3::Y,
        vortex_center: Vec3::ZERO,
    }));
    if op == "collision" {
        nodes.push(PopNode::Collision(Collision {
            mode: if scenario["collision_mode"].as_str() == Some("slide") {
                CollisionMode::Slide
            } else {
                CollisionMode::Kill
            },
            bounce: number(scenario, "bounce"),
            friction: number(scenario, "friction"),
            group: GroupFilter::All,
            ground: false,
            ground_height: 0.0,
            stick: false,
        }));
    }
    nodes.push(PopNode::Age(Age {
        increment: true,
        kill: scenario["age_kill"].as_bool().unwrap_or(true),
        group: GroupFilter::All,
    }));
    if op == "group" {
        nodes.push(PopNode::Group(Group {
            from: GroupFilter::All,
            to: integer(scenario, "group_to").clamp(0, 1) as u8,
        }));
    }
    Network {
        name: "pop".to_string(),
        fps: number(scenario, "fps").max(1.0),
        cache: String::new(),
        resume: false,
        write: false,
        nodes,
    }
}

fn source(scenario: &Json) -> Geometry {
    let count = integer(scenario, "source_points").max(1) as usize;
    let size = number(scenario, "source_size").max(0.0);
    let mut geometry = Geometry::new();
    for index in 0..count {
        let x = if count > 1 {
            index as f32 / (count - 1) as f32 * 2.0 - 1.0
        } else {
            0.0
        } * size;
        let normal = if scenario["source_normal"].is_null() {
            Vec3::Y
        } else {
            vector(scenario, "source_normal").normalize_or(Vec3::Y)
        };
        geometry.add_point(
            Vec3::new(x, number(scenario, "source_y"), 0.0),
            normal,
            Vec3::ONE,
            1.0,
        );
    }
    if let Some(values) = scenario["source_velocity"].as_array() {
        let velocity = Vec3::new(
            values.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
            values.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
            values.get(2).and_then(Json::as_f64).unwrap_or(0.0) as f32,
        );
        geometry
            .attributes
            .vectors
            .insert("v".to_string(), vec![velocity; count]);
    }
    if scenario.get("volume_radius").is_some() {
        let radius = number(scenario, "volume_radius");
        geometry
            .attributes
            .floats
            .insert("radius".to_string(), vec![radius; count]);
    }
    geometry
}

fn collision_geometry(scenario: &Json) -> Geometry {
    let mut geometry = Geometry::new();
    let centre = vector(scenario, "collider_center");
    geometry.add_point(
        centre,
        Vec3::Y,
        Vec3::ONE,
        number(scenario, "collider_radius"),
    );
    if scenario.get("collider_extent").is_some() {
        geometry.attributes.vectors.insert(
            "extent".to_string(),
            vec![vector(scenario, "collider_extent")],
        );
    }
    geometry
}

fn text(state: &PopState) -> String {
    serde_json::to_string(state).expect("pop json")
}

fn scenario_files() -> Vec<(String, Json)> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pop");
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
fn every_pop_scenario_file_passes() {
    let files = scenario_files();
    assert!(files.len() >= 8, "only {} POP scenarios found", files.len());
    for (name, scenario) in files {
        let network = build_network(&scenario);
        let source = source(&scenario);
        let collision = collision_geometry(&scenario);
        let frames = integer(&scenario, "frames").max(1);
        let op = operation(&scenario);
        match op {
            "resume" => {
                let resume_from = integer(&scenario, "resume_from");
                let fresh = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let directory = std::env::temp_dir()
                    .join(format!("stream-pop-scenario-{}-{name}", std::process::id()));
                let _ = std::fs::remove_dir_all(&directory);
                let cache = directory.to_string_lossy().to_string();
                let mut writer = build_network(&scenario);
                writer.cache = cache.clone();
                writer.write = true;
                let first = pop::cook(&writer, &source, &collision, resume_from)
                    .unwrap_or_else(|error| panic!("{name} writer: {error}"));
                assert_eq!(first.state.frame, resume_from, "{name}");
                let mut reader = build_network(&scenario);
                reader.cache = cache.clone();
                reader.resume = true;
                let resumed = pop::cook(&reader, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name} reader: {error}"));
                assert_eq!(resumed.resumed_from, Some(resume_from), "{name}");
                assert_eq!(resumed.stepped, frames - resume_from, "{name}");
                assert_eq!(
                    text(&fresh.state),
                    text(&resumed.state),
                    "{name}: the resumed particle state differs"
                );
                let _ = std::fs::remove_dir_all(&directory);
            }
            "birth" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let expected = number(&scenario, "rate") * frames as f32 / number(&scenario, "fps");
                let actual = cook.state.particles.len() as f32;
                assert!(
                    (actual - expected).abs()
                        <= number(&scenario, "rate") / number(&scenario, "fps") + 1.0,
                    "{name}: expected about {expected} particles, got {actual}"
                );
                let life = number(&scenario, "life");
                let variance = number(&scenario, "life_variance");
                assert!(
                    cook.state.particles.iter().all(|particle| particle.life
                        <= life * (1.0 + variance / 2.0) + 1e-3
                        && particle.life >= life * (1.0 - variance / 2.0) - 1e-3),
                    "{name}: a life is outside the spread"
                );
            }
            "emit" => {
                let cook = pop::cook(&network, &source, &collision, 2)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert!(!cook.state.particles.is_empty(), "{name}");
                let speed = number(&scenario, "emit_speed");
                match scenario["emit_mode"].as_str() {
                    Some("inherit") => {
                        let expected = vector(&scenario, "source_velocity");
                        assert!(
                            cook.state
                                .particles
                                .iter()
                                .all(|particle| (particle.velocity - expected).length() < 1e-4),
                            "{name}: inherit must copy the source velocity"
                        );
                    }
                    Some("cone") => {
                        let normal = if scenario["source_normal"].is_null() {
                            Vec3::Y
                        } else {
                            vector(&scenario, "source_normal").normalize_or(Vec3::Y)
                        };
                        let limit = number(&scenario, "cone_angle").to_radians().cos();
                        assert!(
                            cook.state.particles.iter().all(|particle| {
                                (particle.velocity.length() - speed).abs() < 1e-3
                                    && particle.velocity.normalize_or(normal).dot(normal)
                                        >= limit - 1e-3
                            }),
                            "{name}: a particle is outside the cone"
                        );
                    }
                    _ => {
                        assert!(
                            cook.state.particles.iter().all(|particle| (particle
                                .velocity
                                .length()
                                - speed)
                                .abs()
                                < 1e-4),
                            "{name}: normal emit must follow the normal at the emit speed"
                        );
                    }
                }
            }
            "force" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let start = number(&scenario, "source_y");
                let lowest = cook
                    .state
                    .particles
                    .iter()
                    .map(|particle| particle.position.y)
                    .fold(f32::MAX, f32::min);
                assert!(
                    lowest < start - 1.0,
                    "{name}: gravity pulled the lowest to {lowest}"
                );
                let wind = vector(&scenario, "wind").x;
                if wind != 0.0 {
                    let drift = cook
                        .state
                        .particles
                        .iter()
                        .map(|particle| particle.position.x)
                        .fold(f32::MIN, f32::max);
                    assert!(
                        drift.signum() == wind.signum() && drift.abs() > 0.01,
                        "{name}: wind must push the particles, x reached {drift}"
                    );
                }
                assert!(
                    cook.state
                        .particles
                        .iter()
                        .all(|particle| particle.position.y < start + 0.1),
                    "{name}: a particle flew away from the source"
                );
            }
            "collision" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let centre = vector(&scenario, "collider_center");
                let extent = if scenario.get("collider_extent").is_some() {
                    Some(vector(&scenario, "collider_extent"))
                } else {
                    None
                };
                for particle in &cook.state.particles {
                    let offset = particle.position - centre;
                    let inside = match extent {
                        Some(extent) => {
                            let reach = particle.radius - 1e-3;
                            offset.x.abs() < extent.x.abs() + reach
                                && offset.y.abs() < extent.y.abs() + reach
                                && offset.z.abs() < extent.z.abs() + reach
                        }
                        None => {
                            offset.length()
                                < number(&scenario, "collider_radius") + particle.radius - 1e-3
                        }
                    };
                    assert!(
                        !inside,
                        "{name}: particle {} is inside the collider at {:?}",
                        particle.id, particle.position
                    );
                }
                if scenario["collision_mode"].as_str() == Some("slide") {
                    assert!(
                        !cook.state.particles.is_empty(),
                        "{name}: slide keeps particles"
                    );
                }
            }
            "age" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert!(
                    cook.state
                        .particles
                        .iter()
                        .all(|particle| particle.age < particle.life),
                    "{name}: a dead particle is still alive"
                );
                let alive = cook.state.particles.len() as f32;
                let expected = number(&scenario, "rate") * number(&scenario, "life");
                assert!(
                    alive <= expected + 2.0,
                    "{name}: {alive} particles is more than a life of births ({expected})"
                );
            }
            "group" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let to = integer(&scenario, "group_to").clamp(0, 1) as u8;
                assert!(!cook.state.particles.is_empty(), "{name}");
                assert!(
                    cook.state
                        .particles
                        .iter()
                        .all(|particle| particle.group == to),
                    "{name}: the Group node did not move every particle"
                );
            }
            "filter" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let start = number(&scenario, "source_y");
                let pulled: Vec<_> = cook
                    .state
                    .particles
                    .iter()
                    .filter(|particle| particle.group == 0)
                    .collect();
                let free: Vec<_> = cook
                    .state
                    .particles
                    .iter()
                    .filter(|particle| particle.group == 1)
                    .collect();
                assert!(
                    !pulled.is_empty() && !free.is_empty(),
                    "{name}: both groups"
                );
                let lowest = pulled
                    .iter()
                    .map(|particle| particle.position.y)
                    .fold(f32::MAX, f32::min);
                assert!(
                    lowest < start - 0.5,
                    "{name}: group 0 must feel the force, lowest {lowest}"
                );
                assert!(
                    pulled
                        .iter()
                        .all(|particle| particle.position.y < start + 0.001),
                    "{name}: group 0 must not rise"
                );
                assert!(
                    free.iter()
                        .all(|particle| particle.position.y >= start - 1e-3),
                    "{name}: group 1 must not feel the force"
                );
            }
            "bridge" => {
                let cook = pop::cook(&network, &source, &collision, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let geometry = pop::state_to_geometry(&cook.state);
                let points = geometry.point_count();
                assert_eq!(points, cook.state.particles.len(), "{name}");
                for name in ["age", "life", "id"] {
                    assert_eq!(
                        geometry.attributes.floats[name].len(),
                        points,
                        "{name}: {name}"
                    );
                }
                assert_eq!(geometry.attributes.vectors["v"].len(), points, "{name}: v");
                assert_eq!(
                    geometry.detail_attributes.floats["pop_particles"][0],
                    points as f32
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
