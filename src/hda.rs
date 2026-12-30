//! Houdini-style digital asset parameter interface.
//!
//! A Subnet becomes a digital asset by promoting child parameters onto the
//! parent node. Each promoted parameter has a real type, range, default and a
//! binding to one child node parameter. The promoted values drive the child
//! network every time the asset evaluates, and the whole interface saves inside
//! the `.streamhda` asset.

use serde::{Deserialize, Serialize};

use crate::graph::{Graph, NodeId};
use crate::nodes::{self, Value, Values};

/// The child parameter that a promoted parameter drives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HdaBinding {
    /// Child node title. Titles are unique inside a network and survive a save.
    pub node: String,
    /// Parameter schema index on the child node.
    pub parameter: usize,
}

/// One promoted parameter on the asset.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HdaParam {
    /// Machine name, for example `height`.
    pub name: String,
    /// Inspector label, for example `Height`.
    pub label: String,
    pub default: Value,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub binding: Option<HdaBinding>,
}

impl HdaParam {
    /// Build a promoted parameter from a child node parameter.
    pub fn from_child(child: &Graph, id: NodeId, parameter: usize) -> Option<Self> {
        let node = child.node(id)?;
        let schema = nodes::def(node.kind).params.get(parameter)?;
        let options = schema
            .options
            .iter()
            .map(|value| value.to_string())
            .collect();
        Some(Self {
            name: slug(schema.label),
            label: schema.label.to_string(),
            // Promote the value the artist already tuned on the child, not the
            // schema default, so making an asset never resets the network.
            default: node
                .params
                .0
                .get(parameter)
                .cloned()
                .unwrap_or_else(|| schema.default.clone()),
            min: schema.min,
            max: schema.max,
            step: schema.step,
            options,
            binding: Some(HdaBinding {
                node: node.title.clone(),
                parameter,
            }),
        })
    }

    /// Point this parameter at another child parameter. The type, range,
    /// default and menu options are re-derived from the new child schema.
    pub fn rebind(&mut self, child: &Graph, binding: &HdaBinding) -> bool {
        let Some(id) = child.nodes().into_iter().find(|id| {
            child
                .node(*id)
                .is_some_and(|node| node.title == binding.node)
        }) else {
            return false;
        };
        let Some(node) = child.node(id) else {
            return false;
        };
        let Some(schema) = nodes::def(node.kind).params.get(binding.parameter) else {
            return false;
        };
        self.binding = Some(binding.clone());
        self.default = node
            .params
            .0
            .get(binding.parameter)
            .cloned()
            .unwrap_or_else(|| schema.default.clone());
        self.min = schema.min;
        self.max = schema.max;
        self.step = schema.step;
        self.options = schema
            .options
            .iter()
            .map(|value| value.to_string())
            .collect();
        true
    }

    /// The parameter type as a short label.
    pub fn type_label(&self) -> &'static str {
        match self.default {
            Value::Float(_) => "Float",
            Value::Int(_) => "Integer",
            Value::Bool(_) => "Toggle",
            Value::Vec3(_) => "Vector",
            Value::Color(_) => "Colour",
            Value::Enum(_) => "Menu",
            Value::Text(_) => "Text",
            Value::Ramp(_) => "Ramp",
        }
    }

    /// The child-side name, when the binding still resolves.
    pub fn binding_label(&self, child: &Graph) -> String {
        let Some(binding) = &self.binding else {
            return "unbound".to_string();
        };
        let Some(node) = child.nodes().into_iter().find_map(|id| {
            child
                .node(id)
                .filter(|node| node.title == binding.node)
                .map(|node| (id, node))
        }) else {
            return format!("missing node {}", binding.node);
        };
        let label = nodes::def(node.1.kind)
            .params
            .get(binding.parameter)
            .map_or("?", |param| param.label);
        format!("{} · {}", binding.node, label)
    }
}

/// The full parameter interface of an asset.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HdaInterface {
    pub label: String,
    pub description: String,
    #[serde(default)]
    pub params: Vec<HdaParam>,
}

impl HdaInterface {
    /// Use the current promoted values as the new defaults.
    pub fn set_defaults(&mut self, values: &Values) {
        for (index, param) in self.params.iter_mut().enumerate() {
            if let Some(value) = values.0.get(index) {
                param.default = value.clone();
            }
        }
    }

    /// Pad, truncate and repair values so they match the interface.
    pub fn coerce(&self, mut values: Values) -> Values {
        while values.0.len() < self.params.len() {
            values.0.push(self.params[values.0.len()].default.clone());
        }
        values.0.truncate(self.params.len());
        for (value, param) in values.0.iter_mut().zip(&self.params) {
            let same_type = matches!(
                (&*value, &param.default),
                (Value::Float(_), Value::Float(_))
                    | (Value::Int(_), Value::Int(_))
                    | (Value::Bool(_), Value::Bool(_))
                    | (Value::Vec3(_), Value::Vec3(_))
                    | (Value::Color(_), Value::Color(_))
                    | (Value::Enum(_), Value::Enum(_))
                    | (Value::Text(_), Value::Text(_))
            );
            if !same_type {
                *value = param.default.clone();
            }
        }
        values
    }

    /// Remove a parameter and keep values aligned.
    pub fn remove(&mut self, index: usize, values: &mut Values) {
        if index < self.params.len() {
            self.params.remove(index);
        }
        if index < values.0.len() {
            values.0.remove(index);
        }
        while values.0.len() < self.params.len() {
            values.0.push(self.params[values.0.len()].default.clone());
        }
    }
}

/// Apply promoted values to the child network. Returns the number of bindings
/// that resolved to a real child parameter.
pub fn apply(interface: &HdaInterface, values: &Values, child: &mut Graph) -> usize {
    let mut applied = 0;
    for (index, parameter) in interface.params.iter().enumerate() {
        let value = values
            .0
            .get(index)
            .cloned()
            .unwrap_or_else(|| parameter.default.clone());
        let Some(binding) = &parameter.binding else {
            continue;
        };
        let target = child.nodes().into_iter().find(|id| {
            child
                .node(*id)
                .is_some_and(|node| node.title == binding.node)
        });
        let Some(id) = target else {
            continue;
        };
        let Some(node) = child.node_mut(id) else {
            continue;
        };
        if binding.parameter >= node.params.0.len() {
            continue;
        }
        if node.params.0[binding.parameter] != value {
            node.params.0[binding.parameter] = value;
            child.touch(id);
        }
        applied += 1;
    }
    applied
}

/// Machine name from a label: lowercase, words joined with underscores.
pub fn slug(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut last_underscore = true;
    for character in label.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore {
            out.push('_');
            last_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "parameter".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::NodeKind;

    fn promoted_subnet() -> (Graph, NodeId) {
        let mut graph = Graph::new();
        let subnet = graph.add_node(NodeKind::Subnet, [0.0, 0.0]);
        let grid = {
            let child = graph.subnet_mut(subnet).expect("child network");
            let grid = child.add_node(NodeKind::Grid, [0.0, 0.0]);
            child.set_display(Some(grid));
            grid
        };
        let child = graph.subnet(subnet).expect("child network");
        let parameter = HdaParam::from_child(child, grid, 1).expect("Grid Rows parameter");
        let mut interface = HdaInterface {
            label: "Cloth".to_string(),
            description: "A promoted grid".to_string(),
            params: vec![parameter],
        };
        interface.params[0].default = Value::Int(3);
        let values = Values(vec![Value::Int(9)]);
        let node = graph.node_mut(subnet).expect("subnet");
        node.hda = Some(interface);
        node.hda_values = values;
        graph.set_display(Some(subnet));
        (graph, subnet)
    }

    #[test]
    fn a_promoted_parameter_drives_the_child_network() {
        let (mut graph, _) = promoted_subnet();
        let geometry = graph.evaluate().expect("subnet result");
        // Grid rows 9 creates 9 x 9 quads, not the default 10 x 10.
        assert_eq!(geometry.tri_count(), 9 * 9 * 2);
    }

    #[test]
    fn applying_values_overrides_the_child_and_bumps_its_cache() {
        let (mut graph, subnet) = promoted_subnet();
        let mut values = Values(vec![Value::Int(4)]);
        let interface = graph.node(subnet).unwrap().hda.clone().unwrap();
        let child = graph.subnet_mut(subnet).expect("child network");
        let applied = apply(&interface, &values, child);
        assert_eq!(applied, 1);
        assert_eq!(
            graph
                .subnet(subnet)
                .unwrap()
                .node(graph.subnet(subnet).unwrap().display.unwrap())
                .unwrap()
                .params
                .0[1],
            Value::Int(4)
        );
        values.0[0] = Value::Int(7);
        let child = graph.subnet_mut(subnet).unwrap();
        apply(&interface, &values, child);
        assert_eq!(
            graph
                .subnet(subnet)
                .unwrap()
                .node(graph.subnet(subnet).unwrap().display.unwrap())
                .unwrap()
                .params
                .0[1],
            Value::Int(7)
        );
    }

    #[test]
    fn rebinding_adopts_the_new_child_type_and_value() {
        let mut graph = Graph::new();
        let subnet = graph.add_node(NodeKind::Subnet, [0.0, 0.0]);
        let (grid, cube) = {
            let child = graph.subnet_mut(subnet).expect("child network");
            let grid = child.add_node(NodeKind::Grid, [0.0, 0.0]);
            let cube = child.add_node(NodeKind::Box, [0.0, 90.0]);
            child.set_display(Some(grid));
            (grid, cube)
        };
        let mut parameter =
            HdaParam::from_child(graph.subnet(subnet).expect("child network"), grid, 1)
                .expect("Grid Rows");
        assert!(matches!(parameter.default, Value::Int(_)));
        let binding = HdaBinding {
            node: graph
                .subnet(subnet)
                .and_then(|child| child.node(cube))
                .map(|node| node.title.clone())
                .expect("Box node"),
            parameter: 0,
        };
        assert!(parameter.rebind(graph.subnet(subnet).unwrap(), &binding));
        assert!(matches!(parameter.default, Value::Vec3(_)));
        assert_eq!(parameter.binding.as_ref(), Some(&binding));
        assert_eq!(parameter.type_label(), "Vector");
    }

    #[test]
    fn slug_and_type_labels_are_readable() {
        assert_eq!(slug("Source Radius"), "source_radius");
        assert_eq!(slug("  "), "parameter");
        let param = HdaParam {
            name: "rows".to_string(),
            label: "Rows".to_string(),
            default: Value::Int(4),
            min: 1.0,
            max: 10.0,
            step: 1.0,
            options: Vec::new(),
            binding: None,
        };
        assert_eq!(param.type_label(), "Integer");
        assert_eq!(param.binding_label(&Graph::new()), "unbound");
    }
}
