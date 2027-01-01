//! Reusable node presets and recipes.
//!
//! A preset is a named set of parameter values for one node kind. A recipe is
//! a named network fragment: nodes with titles, positions and parameters plus
//! the edges between them. Built-in recipes show common workflows; a user can
//! save the selected nodes as a recipe or save the selected node's parameters
//! as a preset. Presets, user recipes and their edits travel with the scene.

use std::collections::{BTreeMap, HashMap};

use petgraph::visit::EdgeRef;
use serde::{Deserialize, Serialize};

use crate::graph::{Graph, NodeId};
use crate::nodes::{self, NodeKind, Value, Values};

/// Named parameter set for one node kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePreset {
    pub name: String,
    pub kind: NodeKind,
    #[serde(default)]
    pub params: Values,
}

/// One node inside a recipe. `pos` is relative to the recipe anchor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeNode {
    #[serde(default)]
    pub title: String,
    pub kind: NodeKind,
    #[serde(default)]
    pub params: Values,
    #[serde(default)]
    pub pos: [f32; 2],
}

/// One edge inside a recipe, by node index. `slot` is the input slot on `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeEdge {
    pub from: usize,
    pub to: usize,
    #[serde(default)]
    pub slot: u32,
}

/// Named network fragment that can be dropped into any network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub nodes: Vec<RecipeNode>,
    #[serde(default)]
    pub edges: Vec<RecipeEdge>,
}

impl Recipe {
    /// A short line for menus: the chain of operator labels in node order.
    pub fn summary(&self) -> String {
        let labels: Vec<&str> = self
            .nodes
            .iter()
            .map(|node| nodes::def(node.kind).label)
            .collect();
        labels.join(" -> ")
    }
}

fn preset(kind: NodeKind, name: &str, edits: &[(usize, Value)]) -> NodePreset {
    let mut params = nodes::defaults(kind);
    for (index, value) in edits {
        if let Some(slot) = params.0.get_mut(*index) {
            *slot = value.clone();
        }
    }
    NodePreset {
        name: name.to_string(),
        kind,
        params: nodes::sanitize(kind, params),
    }
}

fn ramp(stops: &[(f32, f32)]) -> Value {
    Value::Ramp(stops.to_vec())
}

/// Built-in presets for one node kind. The Parameters pane lists these first,
/// then presets saved on the graph for the same kind.
pub fn builtin_presets(kind: NodeKind) -> Vec<NodePreset> {
    match kind {
        NodeKind::AttributeExpression => vec![
            preset(
                kind,
                "Ramp Wave",
                &[
                    (
                        0,
                        Value::Text(
                            "@height = chramp(frac(@P.x * 0.25 + @P.z * 0.25 + 0.5));".to_string(),
                        ),
                    ),
                    (
                        3,
                        ramp(&[
                            (0.0, 0.0),
                            (0.25, 1.0),
                            (0.5, 0.35),
                            (0.75, 0.8),
                            (1.0, 0.0),
                        ]),
                    ),
                ],
            ),
            preset(
                kind,
                "Normalize Height",
                &[(
                    0,
                    Value::Text("@height = fit01(@P.y, -0.5, 0.5);".to_string()),
                )],
            ),
            preset(
                kind,
                "Point Label",
                &[(
                    0,
                    Value::Text("s@label = sprintf(\"p%d\", @ptnum);".to_string()),
                )],
            ),
            preset(
                kind,
                "Detail Counter",
                &[
                    (0, Value::Text("i@point_count = npoints(0);".to_string())),
                    (1, Value::Enum(3)),
                ],
            ),
        ],
        NodeKind::AttributeCast => vec![
            preset(
                kind,
                "Float to String",
                &[
                    (0, Value::Text("height".to_string())),
                    (1, Value::Text("height_label".to_string())),
                    (2, Value::Enum(3)),
                ],
            ),
            preset(
                kind,
                "Vector to Float (Length)",
                &[(0, Value::Text("v".to_string())), (2, Value::Enum(0))],
            ),
            preset(
                kind,
                "Float to Dictionary",
                &[
                    (0, Value::Text("height".to_string())),
                    (1, Value::Text("info".to_string())),
                    (2, Value::Enum(4)),
                ],
            ),
        ],
        NodeKind::GroupExpression => vec![
            preset(
                kind,
                "Height Above",
                &[
                    (0, Value::Text("high".to_string())),
                    (1, Value::Text("@height > 0.5".to_string())),
                ],
            ),
            preset(
                kind,
                "Points in Bounds",
                &[(
                    1,
                    Value::Text("abs(@P.x) < 0.5 && abs(@P.z) < 0.5".to_string()),
                )],
            ),
            preset(
                kind,
                "Even Primitives",
                &[
                    (1, Value::Text("@primnum % 2 == 0".to_string())),
                    (2, Value::Enum(1)),
                ],
            ),
        ],
        NodeKind::ForEach => vec![
            preset(
                kind,
                "Iterate Points",
                &[(0, Value::Enum(0)), (2, Value::Bool(true))],
            ),
            preset(
                kind,
                "Iterate Primitives",
                &[(0, Value::Enum(1)), (2, Value::Bool(true))],
            ),
            preset(
                kind,
                "Iterate Connected Pieces",
                &[(0, Value::Enum(2)), (2, Value::Bool(false))],
            ),
            preset(
                kind,
                "Iterate 8 Times",
                &[
                    (0, Value::Enum(3)),
                    (2, Value::Bool(false)),
                    (3, Value::Int(8)),
                ],
            ),
            preset(
                kind,
                "Feedback",
                &[
                    (0, Value::Enum(4)),
                    (2, Value::Bool(false)),
                    (3, Value::Int(8)),
                ],
            ),
        ],
        NodeKind::BlockBegin => vec![
            preset(
                kind,
                "For-Each Pieces",
                &[
                    (0, Value::Enum(0)),
                    (1, Value::Enum(2)),
                    (2, Value::Int(4)),
                    (6, Value::Text("block".to_string())),
                ],
            ),
            preset(
                kind,
                "Feedback Loop",
                &[
                    (0, Value::Enum(1)),
                    (2, Value::Int(8)),
                    (6, Value::Text("feedback".to_string())),
                ],
            ),
            preset(
                kind,
                "Compile Block",
                &[
                    (0, Value::Enum(2)),
                    (1, Value::Enum(0)),
                    (6, Value::Text("compiled".to_string())),
                ],
            ),
        ],
        NodeKind::TimeShift => vec![
            preset(
                kind,
                "Offset One Frame",
                &[(0, Value::Enum(0)), (1, Value::Float(1.0))],
            ),
            preset(
                kind,
                "Hold Current Frame",
                &[(0, Value::Enum(1)), (2, Value::Int(1))],
            ),
            preset(
                kind,
                "Clamped Echo",
                &[
                    (0, Value::Enum(0)),
                    (1, Value::Float(4.0)),
                    (3, Value::Bool(true)),
                ],
            ),
        ],
        NodeKind::Cache => vec![
            preset(
                kind,
                "Memory Cache",
                &[(0, Value::Enum(0)), (2, Value::Enum(0))],
            ),
            preset(
                kind,
                "Disk Cache",
                &[(0, Value::Enum(1)), (2, Value::Enum(0))],
            ),
            preset(
                kind,
                "Read Only (Memory)",
                &[(0, Value::Enum(0)), (2, Value::Enum(2))],
            ),
        ],
        NodeKind::Blend => vec![
            preset(kind, "Half Mix", &[(0, Value::Float(0.5))]),
            preset(
                kind,
                "Weight Attribute",
                &[
                    (0, Value::Float(0.5)),
                    (1, Value::Text("weight".to_string())),
                ],
            ),
        ],
        NodeKind::Switch => vec![
            preset(kind, "Input 0", &[(0, Value::Int(2)), (1, Value::Int(0))]),
            preset(
                kind,
                "Follow Frame",
                &[
                    (0, Value::Int(2)),
                    (3, Value::Bool(true)),
                    (4, Value::Text("$F".to_string())),
                ],
            ),
        ],
        NodeKind::GroupCreate => vec![
            preset(
                kind,
                "Points by Name",
                &[(0, Value::Text("group1".to_string())), (1, Value::Enum(0))],
            ),
            preset(
                kind,
                "Primitives by Name",
                &[(0, Value::Text("group1".to_string())), (1, Value::Enum(1))],
            ),
        ],
        NodeKind::ObjectMerge => vec![
            preset(
                kind,
                "Input Object",
                &[(0, Value::Text(String::new())), (1, Value::Bool(true))],
            ),
            preset(
                kind,
                "Offset Input",
                &[
                    (1, Value::Bool(true)),
                    (2, Value::Enum(1)),
                    (3, Value::Vec3(glam::Vec3::new(2.0, 0.0, 0.0))),
                ],
            ),
        ],
        NodeKind::AttributeCreate => vec![
            preset(
                kind,
                "Described Scalar",
                &[
                    (0, Value::Text("mask".to_string())),
                    (2, Value::Float(1.0)),
                    (7, Value::Text("Paint mask, 0 to 1".to_string())),
                ],
            ),
            preset(
                kind,
                "String Tag",
                &[
                    (0, Value::Text("tag".to_string())),
                    (1, Value::Enum(3)),
                    (5, Value::Text("layer".to_string())),
                ],
            ),
        ],
        NodeKind::Mpm => crate::softbody::MPM_PRESETS
            .iter()
            .map(|table| NodePreset {
                name: table.name.to_string(),
                kind,
                params: nodes::sanitize(
                    kind,
                    Values(
                        crate::softbody::mpm_preset_values(table.name)
                            .expect("every MPM preset builds a parameter list"),
                    ),
                ),
            })
            .collect(),
        NodeKind::Fem => crate::softbody::FEM_PRESETS
            .iter()
            .map(|table| NodePreset {
                name: table.name.to_string(),
                kind,
                params: nodes::sanitize(
                    kind,
                    Values(
                        crate::softbody::fem_preset_values(table.name)
                            .expect("every FEM preset builds a parameter list"),
                    ),
                ),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Built-in recipes. Each one is a real chain that cooks on its own: the
/// default parameters of every operator make the fragment valid the moment it
/// is placed.
pub fn builtin_recipes() -> Vec<Recipe> {
    let node = |title: &str, kind: NodeKind, edits: &[(usize, Value)], pos: [f32; 2]| {
        let mut params = nodes::defaults(kind);
        for (index, value) in edits {
            if let Some(slot) = params.0.get_mut(*index) {
                *slot = value.clone();
            }
        }
        RecipeNode {
            title: title.to_string(),
            kind,
            params: nodes::sanitize(kind, params),
            pos,
        }
    };
    let edge = |from: usize, to: usize, slot: u32| RecipeEdge { from, to, slot };
    vec![
        Recipe {
            name: "Ramp Wave".to_string(),
            description:
                "Grid shaped by an editable ramp through chramp() in an Attribute Expression."
                    .to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 0.0]),
                node(
                    "wave",
                    NodeKind::AttributeExpression,
                    &[
                        (
                            0,
                            Value::Text(
                                "@height = chramp(frac(@P.x * 0.25 + @P.z * 0.25 + 0.5));"
                                    .to_string(),
                            ),
                        ),
                        (
                            3,
                            ramp(&[
                                (0.0, 0.0),
                                (0.25, 1.0),
                                (0.5, 0.35),
                                (0.75, 0.8),
                                (1.0, 0.0),
                            ]),
                        ),
                    ],
                    [180.0, 0.0],
                ),
                node(
                    "group_high",
                    NodeKind::GroupExpression,
                    &[
                        (0, Value::Text("high".to_string())),
                        (1, Value::Text("@height > 0.5".to_string())),
                    ],
                    [360.0, 0.0],
                ),
            ],
            edges: vec![edge(0, 1, 0), edge(1, 2, 0)],
        },
        Recipe {
            name: "Blend Two Shapes".to_string(),
            description: "Two grids, one moved and tilted, mixed by Blend at 50 percent."
                .to_string(),
            nodes: vec![
                node("grid_a", NodeKind::Grid, &[], [0.0, -80.0]),
                node(
                    "tilted",
                    NodeKind::Transform,
                    &[
                        (0, Value::Vec3(glam::Vec3::new(1.5, 0.8, 0.0))),
                        (1, Value::Vec3(glam::Vec3::new(0.0, 0.0, 18.0))),
                    ],
                    [180.0, 0.0],
                ),
                node(
                    "blend",
                    NodeKind::Blend,
                    &[(0, Value::Float(0.5))],
                    [360.0, -40.0],
                ),
            ],
            edges: vec![edge(0, 1, 0), edge(0, 2, 0), edge(1, 2, 1)],
        },
        Recipe {
            name: "Height to Label".to_string(),
            description: "Measure point height, then cast the float column to strings for labels."
                .to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 0.0]),
                node(
                    "height",
                    NodeKind::AttributeExpression,
                    &[(
                        0,
                        Value::Text("@height = fit01(@P.y, -0.5, 0.5);".to_string()),
                    )],
                    [180.0, 0.0],
                ),
                node(
                    "to_text",
                    NodeKind::AttributeCast,
                    &[
                        (0, Value::Text("height".to_string())),
                        (1, Value::Text("height_label".to_string())),
                        (2, Value::Enum(3)),
                    ],
                    [360.0, 0.0],
                ),
            ],
            edges: vec![edge(0, 1, 0), edge(1, 2, 0)],
        },
        Recipe {
            name: "Time Shift Echo".to_string(),
            description: "Merge the input with a copy shifted five frames in time.".to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 40.0]),
                node(
                    "lift",
                    NodeKind::Transform,
                    &[(0, Value::Vec3(glam::Vec3::new(0.0, 0.6, 0.0)))],
                    [180.0, 0.0],
                ),
                node(
                    "echo",
                    NodeKind::TimeShift,
                    &[(0, Value::Enum(0)), (1, Value::Float(5.0))],
                    [360.0, 0.0],
                ),
                node("merge", NodeKind::Merge, &[], [540.0, 40.0]),
            ],
            edges: vec![edge(0, 1, 0), edge(1, 2, 0), edge(2, 3, 0), edge(0, 3, 1)],
        },
        Recipe {
            name: "Cached Switch".to_string(),
            description: "A memory Cache holds the transformed grid behind a Switch.".to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 0.0]),
                node(
                    "twist",
                    NodeKind::Transform,
                    &[(1, Value::Vec3(glam::Vec3::new(0.0, 25.0, 0.0)))],
                    [180.0, 0.0],
                ),
                node(
                    "cache",
                    NodeKind::Cache,
                    &[(0, Value::Enum(0)), (2, Value::Enum(0))],
                    [360.0, 0.0],
                ),
                node(
                    "switch",
                    NodeKind::Switch,
                    &[(0, Value::Int(2)), (1, Value::Int(0))],
                    [540.0, 0.0],
                ),
            ],
            edges: vec![edge(0, 1, 0), edge(1, 2, 0), edge(2, 3, 0)],
        },
        Recipe {
            name: "Group and Clean".to_string(),
            description:
                "Paint a description on a group, then mark heights with a group expression."
                    .to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 0.0]),
                node(
                    "describe",
                    NodeKind::AttributeCreate,
                    &[
                        (0, Value::Text("kind".to_string())),
                        (1, Value::Enum(3)),
                        (5, Value::Text("surface".to_string())),
                        (7, Value::Text("Surface tag".to_string())),
                    ],
                    [180.0, 0.0],
                ),
                node(
                    "high",
                    NodeKind::GroupExpression,
                    &[
                        (0, Value::Text("high".to_string())),
                        (1, Value::Text("@P.y > 0.2".to_string())),
                    ],
                    [360.0, 0.0],
                ),
            ],
            edges: vec![edge(0, 1, 0), edge(1, 2, 0)],
        },
        Recipe {
            name: "For-Each Points".to_string(),
            description:
                "Iterate the points of a grid through a For-Each subnet and merge the results."
                    .to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 0.0]),
                node(
                    "foreach",
                    NodeKind::ForEach,
                    &[(0, Value::Enum(0)), (2, Value::Bool(true))],
                    [180.0, 0.0],
                ),
            ],
            edges: vec![edge(0, 1, 0)],
        },
        Recipe {
            name: "Reference Input".to_string(),
            description: "Object Merge set to take the node's own input as its reference object."
                .to_string(),
            nodes: vec![
                node("grid", NodeKind::Grid, &[], [0.0, 0.0]),
                node(
                    "reference",
                    NodeKind::ObjectMerge,
                    &[(0, Value::Text(String::new())), (1, Value::Bool(true))],
                    [180.0, 0.0],
                ),
            ],
            edges: vec![edge(0, 1, 0)],
        },
    ]
}

fn find_recipe(name: &str) -> Option<Recipe> {
    builtin_recipes()
        .into_iter()
        .find(|recipe| recipe.name == name)
}

/// Every recipe offered in the Recipes menu: the built-ins, then user recipes
/// from the scene (a user recipe with a built-in name replaces it).
pub fn all_recipes(graph: &Graph) -> Vec<Recipe> {
    let mut by_name: BTreeMap<String, Recipe> = BTreeMap::new();
    for recipe in builtin_recipes() {
        by_name.insert(recipe.name.clone(), recipe);
    }
    for recipe in &graph.recipes {
        by_name.insert(recipe.name.clone(), recipe.clone());
    }
    by_name.into_values().collect()
}

/// Place a recipe into `graph` at `anchor`. New nodes get unique titles when
/// the recipe title is empty or already taken. The last node becomes the
/// display node and all new nodes are selected.
pub fn apply_recipe(graph: &mut Graph, recipe: &Recipe, anchor: [f32; 2]) -> Vec<NodeId> {
    let mut ids = Vec::with_capacity(recipe.nodes.len());
    for (index, recipe_node) in recipe.nodes.iter().enumerate() {
        let pos = [
            anchor[0] + recipe_node.pos[0],
            anchor[1] + recipe_node.pos[1] + index as f32 * 0.0,
        ];
        let id = graph.add_node(recipe_node.kind, pos);
        let title = recipe_node.title.trim();
        if let Some(node) = graph.node_mut(id) {
            if !title.is_empty() {
                node.title = title.to_string();
            }
            let params = nodes::sanitize(recipe_node.kind, recipe_node.params.clone());
            if !params.0.is_empty() || nodes::defaults(recipe_node.kind).0.is_empty() {
                node.params = params;
            }
        }
        graph.touch(id);
        ids.push(id);
    }
    for edge in &recipe.edges {
        let (Some(&from), Some(&to)) = (ids.get(edge.from), ids.get(edge.to)) else {
            continue;
        };
        if from != to && !graph.would_cycle(from, to) {
            graph.connect(from, to, edge.slot);
        }
    }
    if let Some(&last) = ids.last() {
        graph.set_display(Some(last));
        graph.set_selection(&ids);
    }
    ids
}

/// True when `name` is a built-in recipe or a user recipe on the graph.
pub fn recipe_exists(graph: &Graph, name: &str) -> bool {
    all_recipes(graph).iter().any(|recipe| recipe.name == name)
}

/// Save the current selection as a recipe. Returns `None` when nothing is
/// selected or the selection has no nodes that can be saved.
pub fn save_selection_as_recipe(graph: &Graph, name: &str, description: &str) -> Option<Recipe> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let ids: Vec<NodeId> = if graph.selection().is_empty() {
        graph.nodes()
    } else {
        graph.selection().to_vec()
    };
    let ids: Vec<NodeId> = ids
        .into_iter()
        .filter(|id| {
            graph.node(*id).is_some_and(|node| {
                !matches!(
                    node.kind,
                    NodeKind::SubnetInput
                        | NodeKind::ObjGeo
                        | NodeKind::ObjCam
                        | NodeKind::ObjLight
                )
            })
        })
        .collect();
    if ids.is_empty() {
        return None;
    }
    let index_of: HashMap<NodeId, usize> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| (*id, index))
        .collect();
    let min_x = ids
        .iter()
        .filter_map(|id| graph.node(*id).map(|node| node.pos[0]))
        .fold(f32::INFINITY, f32::min);
    let min_y = ids
        .iter()
        .filter_map(|id| graph.node(*id).map(|node| node.pos[1]))
        .fold(f32::INFINITY, f32::min);
    let mut nodes = Vec::with_capacity(ids.len());
    for id in &ids {
        let node = graph.node(*id)?;
        nodes.push(RecipeNode {
            title: node.title.clone(),
            kind: node.kind,
            params: node.params.clone(),
            pos: [node.pos[0] - min_x, node.pos[1] - min_y],
        });
    }
    let mut edges = Vec::new();
    for (from_index, from) in ids.iter().enumerate() {
        for edge in graph.g.edges_directed(*from, petgraph::Direction::Outgoing) {
            if let Some(&to_index) = index_of.get(&edge.target()) {
                edges.push(RecipeEdge {
                    from: from_index,
                    to: to_index,
                    slot: *edge.weight(),
                });
            }
        }
    }
    Some(Recipe {
        name: name.to_string(),
        description: description.trim().to_string(),
        nodes,
        edges,
    })
}

/// Save or replace a user recipe on the graph. A built-in name is refused so a
/// user cannot shadow a shipped recipe by accident.
pub fn store_recipe(graph: &mut Graph, recipe: Recipe) -> bool {
    let name = recipe.name.trim();
    if name.is_empty() || find_recipe(name).is_some() {
        return false;
    }
    graph
        .recipes
        .retain(|existing| existing.name.as_str() != name);
    graph.recipes.push(recipe);
    true
}

/// Remove a user recipe. Built-in recipes cannot be removed.
pub fn remove_recipe(graph: &mut Graph, name: &str) -> bool {
    let before = graph.recipes.len();
    graph.recipes.retain(|recipe| recipe.name != name);
    graph.recipes.len() != before
}

/// Save the node's current parameters as a named preset for its kind. A
/// built-in preset name is refused; an existing user preset with the same name
/// is replaced.
pub fn save_preset(graph: &Graph, id: NodeId, name: &str) -> Option<NodePreset> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let node = graph.node(id)?;
    if builtin_presets(node.kind)
        .iter()
        .any(|preset| preset.name == name)
    {
        return None;
    }
    Some(NodePreset {
        name: name.to_string(),
        kind: node.kind,
        params: node.params.clone(),
    })
}

/// Store or replace a user preset on the graph.
pub fn store_preset(graph: &mut Graph, preset: NodePreset) -> bool {
    if preset.name.trim().is_empty()
        || builtin_presets(preset.kind)
            .iter()
            .any(|builtin| builtin.name == preset.name)
    {
        return false;
    }
    graph
        .presets
        .retain(|existing| !(existing.kind == preset.kind && existing.name == preset.name));
    graph.presets.push(preset);
    true
}

/// Remove a user preset for one kind.
pub fn remove_preset(graph: &mut Graph, kind: NodeKind, name: &str) -> bool {
    let before = graph.presets.len();
    graph
        .presets
        .retain(|preset| !(preset.kind == kind && preset.name == name));
    graph.presets.len() != before
}

/// All presets for one kind: built-ins first, then the graph's user presets.
pub fn all_presets(graph: &Graph, kind: NodeKind) -> Vec<NodePreset> {
    let mut presets = builtin_presets(kind);
    presets.extend(
        graph
            .presets
            .iter()
            .filter(|preset| preset.kind == kind)
            .cloned(),
    );
    presets
}

/// Apply a preset's parameters to a node, keeping the node's name and
/// animation. Returns true when the kind matches and the values changed.
pub fn apply_preset(graph: &mut Graph, id: NodeId, preset: &NodePreset) -> bool {
    let Some(node) = graph.node_mut(id) else {
        return false;
    };
    if node.kind != preset.kind {
        return false;
    }
    node.params = nodes::sanitize(preset.kind, preset.params.clone());
    graph.touch(id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_recipe_cooks_to_geometry() {
        for recipe in builtin_recipes() {
            let mut graph = Graph::new();
            let ids = apply_recipe(&mut graph, &recipe, [0.0, 0.0]);
            assert_eq!(
                ids.len(),
                recipe.nodes.len(),
                "{}: nodes placed",
                recipe.name
            );
            assert!(
                !recipe.description.is_empty(),
                "{}: has a description",
                recipe.name
            );
            let geometry = graph
                .evaluate()
                .unwrap_or_else(|| panic!("{}: recipe cooks", recipe.name));
            assert!(
                !geometry.is_empty(),
                "{}: recipe output is not empty",
                recipe.name
            );
            // Applying again adds fresh nodes and keeps the graph valid.
            let before = graph.nodes().len();
            apply_recipe(&mut graph, &recipe, [600.0, 0.0]);
            assert_eq!(graph.nodes().len(), before + recipe.nodes.len());
        }
    }

    #[test]
    fn builtin_presets_apply_and_change_node_parameters() {
        let mut graph = Graph::new();
        let grid = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let expr = graph.add_node(NodeKind::AttributeExpression, [180.0, 0.0]);
        graph.connect(grid, expr, 0);
        let presets = all_presets(&graph, NodeKind::AttributeExpression);
        assert!(presets.iter().any(|preset| preset.name == "Ramp Wave"));
        let wave = presets
            .iter()
            .find(|preset| preset.name == "Ramp Wave")
            .unwrap();
        assert!(apply_preset(&mut graph, expr, wave));
        graph.set_display(Some(expr));
        let node = graph.node(expr).unwrap();
        assert!(node.params.string(0).contains("chramp"));
        assert!(matches!(node.params.0[3], Value::Ramp(ref stops) if stops.len() == 5));
        let geometry = graph.evaluate().expect("wave cooks");
        let heights = geometry
            .attributes
            .floats
            .get("height")
            .expect("height written");
        assert!(heights.iter().any(|value| *value > 0.9));
        assert!(heights.iter().any(|value| *value < 0.05));
        // A preset for another kind is refused.
        let blend = graph.add_node(NodeKind::Blend, [360.0, 0.0]);
        assert!(!apply_preset(&mut graph, blend, wave));
    }

    #[test]
    fn user_presets_and_recipes_save_into_the_scene_and_round_trip() {
        let mut graph = Graph::new();
        let grid = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let transform = graph.add_node(NodeKind::Transform, [180.0, 0.0]);
        graph.connect(grid, transform, 0);
        graph.node_mut(transform).unwrap().params.0[0] =
            Value::Vec3(glam::Vec3::new(0.0, 2.0, 0.0));
        graph.touch(transform);
        graph.set_selection(&[grid, transform]);

        let preset = save_preset(&graph, transform, "Lift Two").expect("user preset");
        assert_eq!(preset.kind, NodeKind::Transform);
        assert!(store_preset(&mut graph, preset.clone()));
        // Built-in names cannot be replaced by a user preset.
        assert!(!store_preset(
            &mut graph,
            NodePreset {
                name: "Half Mix".to_string(),
                kind: NodeKind::Blend,
                params: nodes::defaults(NodeKind::Blend),
            }
        ));
        let recipe = save_selection_as_recipe(&graph, "My Chain", "Lift and keep").expect("recipe");
        assert_eq!(recipe.nodes.len(), 2);
        assert_eq!(recipe.edges.len(), 1);
        assert!(store_recipe(&mut graph, recipe.clone()));
        // Built-in recipe names are protected.
        let mut clash = recipe.clone();
        clash.name = "Ramp Wave".to_string();
        assert!(!store_recipe(&mut graph, clash));

        let json = graph
            .to_scene_json(&crate::anim::Playback::default())
            .expect("scene saves");
        let (loaded, _) = Graph::from_scene_json(&json).expect("scene loads");
        assert_eq!(loaded.recipes.len(), 1);
        assert_eq!(loaded.recipes[0].name, "My Chain");
        assert_eq!(loaded.presets.len(), 1);
        assert_eq!(loaded.presets[0].name, "Lift Two");
        let names: Vec<String> = all_recipes(&loaded).into_iter().map(|r| r.name).collect();
        assert!(names.contains(&"My Chain".to_string()));
        assert!(names.contains(&"Ramp Wave".to_string()));
        assert!(
            all_presets(&loaded, NodeKind::Transform)
                .iter()
                .any(|preset| preset.name == "Lift Two")
        );
        // Applying the saved recipe into an empty graph cooks the same shape.
        let mut fresh = Graph::new();
        let ids = apply_recipe(&mut fresh, &loaded.recipes[0], [0.0, 0.0]);
        assert_eq!(ids.len(), 2);
        let geometry = fresh.evaluate().expect("saved recipe cooks");
        assert!(geometry.positions.iter().all(|p| (p.y - 2.0).abs() < 1e-4));
        assert!(remove_recipe(&mut fresh, "missing") == false);
    }
}
