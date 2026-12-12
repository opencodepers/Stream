//! Scenario files for the FEM network. Every file in `tests/fem` is one cook,
//! and the assertions below are the proof behind the rows.

use glam::Vec3;
use serde_json::Value as Json;

use crate::dop::Collider;
use crate::fem::{
    self, CollideSettings, ElasticSettings, FemNode, IntegrateSettings, Network, PinSettings,
    SourceMode, TetSettings,
};
use crate::geometry::Geometry;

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

fn build_network(scenario: &Json) -> Network {
    let mut nodes = vec![FemNode::Tetrahedralize(TetSettings {
        resolution: integer(scenario, "resolution").clamp(1, 12) as u32,
        source: if scenario["source"].as_str() == Some("box") {
            SourceMode::Box
        } else {
            SourceMode::Surface
        },
        size: number(scenario, "size").max(0.05),
        mass: number(scenario, "mass").max(0.001),
    })];
    if scenario["pin"].as_bool().unwrap_or(false) {
        nodes.push(FemNode::Pin(PinSettings {
            group: scenario["pin_group"].as_str().unwrap_or("pin").to_string(),
            radius: number(scenario, "pin_radius"),
        }));
    }
    nodes.push(FemNode::Gravity(vector(scenario, "gravity")));
    nodes.push(FemNode::Elastic(ElasticSettings {
        mu: number(scenario, "stiffness").max(0.0),
        damping: number(scenario, "damping").clamp(0.0, 1.0),
    }));
    nodes.push(FemNode::Integrate(IntegrateSettings {
        max_substeps: integer(scenario, "max_substeps").clamp(1, 512) as u32,
    }));
    if scenario["collide"].as_bool().unwrap_or(true) {
        nodes.push(FemNode::Collide(CollideSettings {
            floor: number(scenario, "floor"),
            restitution: number(scenario, "restitution").clamp(0.0, 0.95),
            friction: number(scenario, "friction").clamp(0.0, 1.0),
        }));
    }
    Network {
        name: "fem".to_string(),
        fps: number(scenario, "fps").max(1.0),
        cache: String::new(),
        resume: false,
        write: false,
        nodes,
        colliders: Vec::new(),
    }
}

/// The display surface: a box, a sphere, or a box with its top slab in a point
/// group called `pin`.
fn surface(scenario: &Json) -> Geometry {
    let size = number(scenario, "surface_size").max(0.05);
    let shift = number(scenario, "shift_y");
    let mut geometry = if scenario["surface"].as_str() == Some("sphere") {
        crate::geometry::sphere_mesh(
            size * 0.5,
            integer(scenario, "surface_divisions").max(2) as u32,
        )
    } else {
        crate::geometry::box_mesh(
            Vec3::splat(size),
            integer(scenario, "surface_divisions").max(1) as u32,
        )
    };
    for position in &mut geometry.positions {
        position.y += shift;
    }
    if scenario["pin"].as_bool().unwrap_or(false) {
        let top = shift + size * 0.5;
        let members: Vec<u32> = geometry
            .positions
            .iter()
            .enumerate()
            .filter(|(_, position)| position.y > top - 0.01)
            .map(|(index, _)| index as u32)
            .collect();
        geometry.groups.points.insert("pin".to_string(), members);
    }
    geometry
}

fn colliders(scenario: &Json) -> Vec<Collider> {
    let Some(centre) = scenario["collider"].as_array() else {
        return Vec::new();
    };
    let point = Vec3::new(
        centre.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
        centre.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
        centre.get(2).and_then(Json::as_f64).unwrap_or(0.0) as f32,
    );
    vec![Collider {
        center: point,
        radius: number(scenario, "collider_radius"),
        extent: scenario
            .get("collider_extent")
            .and_then(Json::as_array)
            .map(|_| vector(scenario, "collider_extent")),
    }]
}

fn text(state: &fem::FemState) -> String {
    serde_json::to_string(state).expect("fem json")
}

fn mean_height(body: &fem::TetBody) -> f32 {
    body.positions
        .iter()
        .map(|position| position.y)
        .sum::<f32>()
        / body.positions.len().max(1) as f32
}

fn scenario_files() -> Vec<(String, Json)> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fem");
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
fn every_fem_scenario_file_passes() {
    let files = scenario_files();
    assert!(files.len() >= 8, "only {} FEM scenarios found", files.len());
    for (name, scenario) in files {
        let network = build_network(&scenario);
        let source = surface(&scenario);
        let colliders = colliders(&scenario);
        let frames = integer(&scenario, "frames").max(1);
        match operation(&scenario) {
            "build" => {
                let mesh = fem::tetrahedralize(&source, integer(&scenario, "resolution") as u32);
                assert!(!mesh.tets.is_empty(), "{name}: no tetrahedra");
                assert!(
                    mesh.tets.len() >= integer(&scenario, "min_tets") as usize,
                    "{name}: {} tets is fewer than expected",
                    mesh.tets.len()
                );
                assert_eq!(mesh.embed_tet.len(), source.point_count(), "{name}");
                for weights in &mesh.embed_weights {
                    let total: f32 = weights.iter().sum();
                    assert!(
                        (total - 1.0).abs() < 1e-3,
                        "{name}: weights add up to {total}"
                    );
                    assert!(
                        weights.iter().all(|weight| *weight >= 0.0),
                        "{name}: a weight is negative"
                    );
                }
                assert!(mesh.volume > 0.0, "{name}");
                assert!(mesh.min_edge > 0.0, "{name}");
                let body = network.new_body("fem1".to_string(), source.clone());
                assert_eq!(body.tets.len(), mesh.tets.len(), "{name}");
                let mass: f32 = body.masses.iter().sum();
                assert!(
                    (mass - number(&scenario, "mass")).abs() < 0.05,
                    "{name}: the masses add up to {mass}"
                );
            }
            "settle" => {
                let cook = fem::cook(&network, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let body = &cook.state.bodies[0];
                let floor = number(&scenario, "floor");
                let lowest = body
                    .positions
                    .iter()
                    .map(|position| position.y)
                    .fold(f32::MAX, f32::min);
                assert!(
                    lowest >= floor - 1e-3,
                    "{name}: a node sank to {lowest}, below the floor {floor}"
                );
                assert!(
                    mean_height(body) < number(&scenario, "shift_y") + 0.1,
                    "{name}: the body did not fall, mean height {}",
                    mean_height(body)
                );
                assert!(
                    body.mean_speed() < number(&scenario, "rest_speed").max(0.01),
                    "{name}: the body is still moving, mean speed {}",
                    body.mean_speed()
                );
                assert!(
                    body.positions.iter().all(|position| position.is_finite()),
                    "{name}: a node is not finite"
                );
            }
            "pin" => {
                let cook = fem::cook(&network, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let body = &cook.state.bodies[0];
                assert!(body.pinned_count() > 0, "{name}: nothing is pinned");
                for (index, pinned) in body.pinned.iter().enumerate() {
                    if *pinned {
                        assert_eq!(
                            body.positions[index], body.rest[index],
                            "{name}: pinned node {index} moved"
                        );
                        assert_eq!(body.velocities[index], Vec3::ZERO, "{name}: node {index}");
                    }
                }
                let others = body.pinned.iter().filter(|pinned| !**pinned).count();
                assert!(others > 0, "{name}: the whole body is pinned");
            }
            "resume" => {
                let resume_from = integer(&scenario, "resume_from");
                let fresh = fem::cook(&network, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let directory = std::env::temp_dir()
                    .join(format!("stream-fem-scenario-{}-{name}", std::process::id()));
                let _ = std::fs::remove_dir_all(&directory);
                let cache = directory.to_string_lossy().to_string();
                let mut writer = build_network(&scenario);
                writer.cache = cache.clone();
                writer.write = true;
                let first = fem::cook(&writer, &source, &colliders, resume_from)
                    .unwrap_or_else(|error| panic!("{name} writer: {error}"));
                assert_eq!(first.state.frame, resume_from, "{name}");
                assert!(
                    fem::state_path(&cache, resume_from).exists(),
                    "{name}: no state file at frame {resume_from} in {cache}: {:?}",
                    std::fs::read_dir(&directory)
                        .map(|entries| entries
                            .filter_map(|entry| entry.ok())
                            .map(|entry| entry.file_name())
                            .collect::<Vec<_>>())
                        .unwrap_or_default()
                );
                let mut reader = build_network(&scenario);
                reader.cache = cache.clone();
                reader.resume = true;
                let resumed = fem::cook(&reader, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name} reader: {error}"));
                assert_eq!(resumed.resumed_from, Some(resume_from), "{name}");
                assert_eq!(resumed.stepped, frames - resume_from, "{name}");
                assert_eq!(
                    text(&fresh.state),
                    text(&resumed.state),
                    "{name}: the resumed FEM state differs"
                );
                let _ = std::fs::remove_dir_all(&directory);
            }
            "bridge" => {
                let cook = fem::cook(&network, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let geometry = fem::state_to_geometry(&cook.state);
                assert_eq!(
                    geometry.point_count(),
                    source.point_count(),
                    "{name}: the bridge keeps every surface point"
                );
                assert_eq!(geometry.tri_count(), source.tri_count(), "{name}");
                assert_eq!(
                    geometry.normals.len(),
                    geometry.point_count(),
                    "{name}: one normal per vertex"
                );
                for name in ["fem_id", "fem_pin", "fem_speed"] {
                    assert_eq!(
                        geometry.attributes.floats[name].len(),
                        geometry.point_count(),
                        "{name}: {name}"
                    );
                }
                assert_eq!(
                    geometry.attributes.vectors["v"].len(),
                    geometry.point_count(),
                    "{name}: v"
                );
                assert_eq!(
                    geometry.detail_attributes.floats["fem_tets"][0],
                    cook.state.tet_count() as f32,
                    "{name}"
                );
                assert!(
                    geometry
                        .positions
                        .iter()
                        .all(|position| position.is_finite()),
                    "{name}: a position is not finite"
                );
            }
            "stiffness" => {
                let soft = fem::cook(&network, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let mut stiff = build_network(&scenario);
                let scale = number(&scenario, "stiffness_scale").max(2.0);
                for node in &mut stiff.nodes {
                    if let FemNode::Elastic(settings) = node {
                        settings.mu *= scale;
                    }
                }
                let hard = fem::cook(&stiff, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let soft_body = &soft.state.bodies[0];
                let hard_body = &hard.state.bodies[0];
                assert!(
                    hard_body.mean_speed() >= 0.0 && soft_body.mean_speed() >= 0.0,
                    "{name}"
                );
                let top = |body: &fem::TetBody| {
                    body.positions
                        .iter()
                        .map(|position| position.y)
                        .fold(f32::MIN, f32::max)
                };
                assert!(
                    top(hard_body) >= top(soft_body) - 1e-3,
                    "{name}: the stiff body tops out at {} and the soft one at {}",
                    top(hard_body),
                    top(soft_body)
                );
                assert!(
                    hard.state.substeps >= soft.state.substeps,
                    "{name}: a stiffer body must not need fewer substeps, {} against {}",
                    hard.state.substeps,
                    soft.state.substeps
                );
            }
            "collider" => {
                let cook = fem::cook(&network, &source, &colliders, frames)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let body = &cook.state.bodies[0];
                let collider = &colliders[0];
                let extent = collider
                    .extent
                    .map(Vec3::abs)
                    .unwrap_or(Vec3::splat(collider.radius));
                let inside = body.positions.iter().any(|position| {
                    let offset = (*position - collider.center).abs();
                    offset.x < extent.x - 1e-3
                        && offset.y < extent.y - 1e-3
                        && offset.z < extent.z - 1e-3
                });
                assert!(!inside, "{name}: a node rests inside the collider");
            }
            other => panic!("{name}: unknown op {other}"),
        }
    }
}
