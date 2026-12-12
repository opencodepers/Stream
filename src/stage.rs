//! A small USD stage author. The SOP graph evaluates one detail; this module
//! turns that detail into a scene graph with a default prim, an Xform root, a
//! mesh or a point instancer, a preview material, the scene camera and the
//! scene lights, and writes ASCII `.usda`.
//!
//! This is the authoring and export half of a LOP stage, not a LOP network:
//! the stage is built from the current display detail and is not edited as its
//! own graph yet.

use std::fmt::Write as _;

use glam::{Mat4, Quat, Vec3};

use crate::geometry::Geometry;
use crate::nodes::LightData;

pub struct StageCamera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y: f32,
    /// Image aspect (width / height), used for the sensor aperture.
    pub aspect: f32,
}

/// Sanitise a name into a USD prim identifier.
fn ident(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out = "Geometry".to_string();
    }
    if out.starts_with(|character: char| character.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn mesh_color(geo: &Geometry) -> Vec3 {
    if geo.colors.is_empty() {
        return Vec3::new(0.8, 0.8, 0.8);
    }
    geo.colors.iter().copied().sum::<Vec3>() / geo.colors.len() as f32
}

fn write_material(out: &mut String, color: Vec3, indent: &str) {
    let _ = writeln!(out, "{indent}def Material \"StreamPreview\"");
    let _ = writeln!(out, "{indent}{{");
    let _ = writeln!(
        out,
        "{indent}    token outputs:surface.connect = </Root/StreamPreview/PreviewSurface.outputs:surface>"
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "{indent}    def Shader \"PreviewSurface\"");
    let _ = writeln!(out, "{indent}    {{");
    let _ = writeln!(
        out,
        "{indent}        uniform token info:id = \"UsdPreviewSurface\""
    );
    let _ = writeln!(
        out,
        "{indent}        color3f inputs:diffuseColor = ({:.6}, {:.6}, {:.6})",
        color.x, color.y, color.z
    );
    let _ = writeln!(out, "{indent}        float inputs:metallic = 0.0");
    let _ = writeln!(out, "{indent}        float inputs:roughness = 0.55");
    let _ = writeln!(out, "{indent}        token outputs:surface");
    let _ = writeln!(out, "{indent}    }}");
    let _ = writeln!(out, "{indent}}}");
}

fn write_mesh(out: &mut String, name: &str, geo: &Geometry, indent: &str) {
    let _ = writeln!(out, "{indent}def Mesh \"{name}\"");
    let _ = writeln!(out, "{indent}{{");
    let _ = write!(out, "{indent}    int[] faceVertexCounts = [");
    for tri in 0..geo.tri_count() {
        let _ = write!(out, "{}{}", if tri == 0 { "" } else { ", " }, 3);
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "{indent}    int[] faceVertexIndices = [");
    for (index, point) in geo.indices.iter().enumerate() {
        let _ = write!(out, "{}{}", if index == 0 { "" } else { ", " }, point);
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "{indent}    point3f[] points = [");
    for (index, position) in geo.positions.iter().enumerate() {
        let _ = write!(
            out,
            "{}({:.6}, {:.6}, {:.6})",
            if index == 0 { "" } else { ", " },
            position.x,
            position.y,
            position.z
        );
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "{indent}    normal3f[] primvars:normals = [");
    for index in 0..geo.positions.len() {
        let normal = geo.normals.get(index).copied().unwrap_or(Vec3::Y);
        let _ = write!(
            out,
            "{}({:.6}, {:.6}, {:.6})",
            if index == 0 { "" } else { ", " },
            normal.x,
            normal.y,
            normal.z
        );
    }
    let _ = writeln!(out, "] (");
    let _ = writeln!(out, "{indent}        interpolation = \"vertex\"");
    let _ = writeln!(out, "{indent}    )");
    let bounds = geo.bounds();
    if bounds.is_valid() {
        let _ = writeln!(
            out,
            "{indent}    float3[] extent = [({:.6}, {:.6}, {:.6}), ({:.6}, {:.6}, {:.6})]",
            bounds.min.x, bounds.min.y, bounds.min.z, bounds.max.x, bounds.max.y, bounds.max.z
        );
    }
    let _ = writeln!(
        out,
        "{indent}    uniform token subdivisionScheme = \"none\""
    );
    let _ = writeln!(
        out,
        "{indent}    rel material:binding = </Root/StreamPreview>"
    );
    let _ = writeln!(out, "{indent}}}");
}

fn write_instancer(out: &mut String, name: &str, geo: &Geometry, indent: &str) {
    let _ = writeln!(out, "{indent}def PointInstancer \"{name}\"");
    let _ = writeln!(out, "{indent}{{");
    let _ = write!(out, "{indent}    int[] protoIndices = [");
    for index in 0..geo.point_count() {
        let _ = write!(out, "{}{}", if index == 0 { "" } else { ", " }, 0);
    }
    let _ = writeln!(out, "]");
    let _ = writeln!(
        out,
        "{indent}    rel prototypes = [</Root/Prototypes/StreamSphere>]"
    );
    let _ = write!(out, "{indent}    point3f[] positions = [");
    for (index, position) in geo.positions.iter().enumerate() {
        let _ = write!(
            out,
            "{}({:.6}, {:.6}, {:.6})",
            if index == 0 { "" } else { ", " },
            position.x,
            position.y,
            position.z
        );
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "{indent}    quatf[] orientations = [");
    for index in 0..geo.point_count() {
        let _ = write!(out, "{}(1, 0, 0, 0)", if index == 0 { "" } else { ", " });
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "{indent}    float3[] scales = [");
    for index in 0..geo.point_count() {
        let scale = geo.pscale.get(index).copied().unwrap_or(1.0).max(0.001);
        let _ = write!(
            out,
            "{}({:.6}, {:.6}, {:.6})",
            if index == 0 { "" } else { ", " },
            scale,
            scale,
            scale
        );
    }
    let _ = writeln!(out, "]");
    let _ = writeln!(out, "{indent}}}");
}

fn usd_matrix(matrix: Mat4) -> String {
    // USD matrices are row-major and use row vectors. glam stores column-major
    // column vectors, so the flat column-major order is already the row-major
    // order of the transposed matrix USD expects.
    let values = matrix.to_cols_array();
    let mut out = String::new();
    for row in 0..4 {
        let _ = write!(
            out,
            "({:.6}, {:.6}, {:.6}, {:.6})",
            values[row * 4],
            values[row * 4 + 1],
            values[row * 4 + 2],
            values[row * 4 + 3]
        );
        if row < 3 {
            out.push_str(", ");
        }
    }
    out
}

fn view_matrix(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let forward = (target - eye).normalize_or(Vec3::NEG_Z);
    let side = forward.cross(up).normalize_or(Vec3::X);
    let up = side.cross(forward);
    Mat4::from_cols(
        glam::Vec4::new(side.x, up.x, -forward.x, 0.0),
        glam::Vec4::new(side.y, up.y, -forward.y, 0.0),
        glam::Vec4::new(side.z, up.z, -forward.z, 0.0),
        glam::Vec4::new(-side.dot(eye), -up.dot(eye), forward.dot(eye), 1.0),
    )
}

fn write_camera(out: &mut String, camera: &StageCamera, indent: &str) {
    let view = view_matrix(camera.eye, camera.target, camera.up);
    let world = view.inverse();
    let aspect = camera.aspect.clamp(0.1, 10.0);
    let vertical_aperture = 36.0 / aspect;
    let fov_x = 2.0 * ((camera.fov_y.clamp(0.01, 2.9) * 0.5).tan() * aspect).atan();
    let focal = (18.0 / (fov_x * 0.5).tan()).clamp(4.0, 400.0);
    let _ = writeln!(out, "{indent}def Camera \"Camera\"");
    let _ = writeln!(out, "{indent}{{");
    let _ = writeln!(out, "{indent}    float focalLength = {focal:.3}");
    let _ = writeln!(out, "{indent}    float horizontalAperture = 36");
    let _ = writeln!(
        out,
        "{indent}    float verticalAperture = {vertical_aperture:.3}"
    );
    let _ = writeln!(out, "{indent}    float2 clippingRange = (0.01, 10000)");
    let _ = writeln!(
        out,
        "{indent}    matrix4d xformOp:transform = ({})",
        usd_matrix(world)
    );
    let _ = writeln!(
        out,
        "{indent}    uniform token[] xformOpOrder = [\"xformOp:transform\"]"
    );
    let _ = writeln!(out, "{indent}}}");
}

fn write_lights(out: &mut String, lights: &[LightData], indent: &str) {
    for (index, light) in lights.iter().take(8).enumerate() {
        let color = light.color.max(Vec3::ZERO);
        match light.kind {
            0 => {
                let _ = writeln!(out, "{indent}def SphereLight \"PointLight_{index}\"");
                let _ = writeln!(out, "{indent}{{");
                let _ = writeln!(
                    out,
                    "{indent}    color3f inputs:color = ({:.4}, {:.4}, {:.4})",
                    color.x, color.y, color.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:intensity = {:.3}",
                    light.intensity.max(0.0) * 10.0
                );
                let _ = writeln!(out, "{indent}    float inputs:radius = 0.05");
                let _ = writeln!(
                    out,
                    "{indent}    double3 xformOp:translate = ({:.6}, {:.6}, {:.6})",
                    light.position.x, light.position.y, light.position.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    uniform token[] xformOpOrder = [\"xformOp:translate\"]"
                );
                let _ = writeln!(out, "{indent}}}");
            }
            1 => {
                let direction = light.direction.normalize_or(Vec3::NEG_Y);
                let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction);
                let angle = light.cone.clamp(-1.0, 1.0).acos().to_degrees();
                let _ = writeln!(out, "{indent}def SpotLight \"SpotLight_{index}\"");
                let _ = writeln!(out, "{indent}{{");
                let _ = writeln!(
                    out,
                    "{indent}    color3f inputs:color = ({:.4}, {:.4}, {:.4})",
                    color.x, color.y, color.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:intensity = {:.3}",
                    light.intensity.max(0.0) * 10.0
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:shaping:cone:angle = {angle:.3}"
                );
                let _ = writeln!(out, "{indent}    float inputs:shaping:cone:softness = 0.1");
                let _ = writeln!(
                    out,
                    "{indent}    double3 xformOp:translate = ({:.6}, {:.6}, {:.6})",
                    light.position.x, light.position.y, light.position.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    quatf xformOp:orient = ({:.6}, {:.6}, {:.6}, {:.6})",
                    rotation.w, rotation.x, rotation.y, rotation.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    uniform token[] xformOpOrder = [\"xformOp:translate\", \"xformOp:orient\"]"
                );
                let _ = writeln!(out, "{indent}}}");
            }
            3 => {
                let direction = light.direction.normalize_or(Vec3::NEG_Y);
                let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction);
                let _ = writeln!(out, "{indent}def RectLight \"AreaLight_{index}\"");
                let _ = writeln!(out, "{indent}{{");
                let _ = writeln!(
                    out,
                    "{indent}    color3f inputs:color = ({:.4}, {:.4}, {:.4})",
                    color.x, color.y, color.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:intensity = {:.3}",
                    light.intensity.max(0.0) * 10.0
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:width = {:.3}",
                    light.width.max(0.01)
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:height = {:.3}",
                    light.height.max(0.01)
                );
                let _ = writeln!(
                    out,
                    "{indent}    double3 xformOp:translate = ({:.6}, {:.6}, {:.6})",
                    light.position.x, light.position.y, light.position.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    quatf xformOp:orient = ({:.6}, {:.6}, {:.6}, {:.6})",
                    rotation.w, rotation.x, rotation.y, rotation.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    uniform token[] xformOpOrder = [\"xformOp:translate\", \"xformOp:orient\"]"
                );
                let _ = writeln!(out, "{indent}}}");
            }
            2 => {
                let direction = light.direction.normalize_or(Vec3::NEG_Y);
                let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction);
                let _ = writeln!(out, "{indent}def DistantLight \"DistantLight_{index}\"");
                let _ = writeln!(out, "{indent}{{");
                let _ = writeln!(
                    out,
                    "{indent}    color3f inputs:color = ({:.4}, {:.4}, {:.4})",
                    color.x, color.y, color.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:intensity = {:.3}",
                    light.intensity.max(0.0)
                );
                let _ = writeln!(
                    out,
                    "{indent}    quatf xformOp:orient = ({:.6}, {:.6}, {:.6}, {:.6})",
                    rotation.w, rotation.x, rotation.y, rotation.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    uniform token[] xformOpOrder = [\"xformOp:orient\"]"
                );
                let _ = writeln!(out, "{indent}}}");
            }
            4 | 5 => {
                let _ = writeln!(out, "{indent}def DomeLight \"Environment_{index}\"");
                let _ = writeln!(out, "{indent}{{");
                let _ = writeln!(
                    out,
                    "{indent}    color3f inputs:color = ({:.4}, {:.4}, {:.4})",
                    color.x, color.y, color.z
                );
                let _ = writeln!(
                    out,
                    "{indent}    float inputs:intensity = {:.3}",
                    light.intensity.max(0.0)
                );
                let _ = writeln!(out, "{indent}}}");
            }
            _ => {}
        }
    }
}

/// Build an ASCII USD stage from the display detail. Triangle geometry becomes
/// a Mesh; a point cloud becomes a PointInstancer of unit spheres scaled by
/// `pscale`. Camera and lights are optional scene extras.
pub fn export(
    geo: &Geometry,
    name: &str,
    camera: Option<&StageCamera>,
    lights: &[LightData],
) -> String {
    let root = ident(name);
    let mut out = String::with_capacity(geo.point_count() * 48 + 4096);
    let _ = writeln!(out, "#usda 1.0");
    let _ = writeln!(out, "(");
    let _ = writeln!(out, "    defaultPrim = \"Root\"");
    let _ = writeln!(out, "    metersPerUnit = 1");
    let _ = writeln!(out, "    upAxis = \"Y\"");
    let _ = writeln!(out, ")");
    let _ = writeln!(out);
    let _ = writeln!(out, "def Xform \"Root\"");
    let _ = writeln!(out, "{{");
    write_material(&mut out, mesh_color(geo), "    ");
    let _ = writeln!(out);
    if geo.tri_count() > 0 {
        write_mesh(&mut out, &root, geo, "    ");
    } else if geo.point_count() > 0 {
        let _ = writeln!(out, "    def Scope \"Prototypes\"");
        let _ = writeln!(out, "    {{");
        let _ = writeln!(out, "        def Sphere \"StreamSphere\"");
        let _ = writeln!(out, "        {{");
        let _ = writeln!(out, "            double radius = 1");
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "    }}");
        write_instancer(&mut out, &root, geo, "    ");
    }
    if let Some(camera) = camera {
        let _ = writeln!(out);
        write_camera(&mut out, camera, "    ");
    }
    if !lights.is_empty() {
        let _ = writeln!(out);
        write_lights(&mut out, lights, "    ");
    }
    let _ = writeln!(out, "}}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> StageCamera {
        StageCamera {
            eye: Vec3::new(3.0, 2.0, 5.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            aspect: 16.0 / 9.0,
        }
    }

    #[test]
    fn a_stage_has_a_root_mesh_material_camera_and_light() {
        let geo = crate::geometry::grid_mesh(glam::Vec2::splat(2.0), 3);
        let light = LightData {
            kind: 2,
            direction: Vec3::new(-0.5, -1.0, -0.3).normalize(),
            color: Vec3::new(1.0, 0.9, 0.8),
            intensity: 2.0,
            ..LightData::default()
        };
        let text = export(&geo, "my grid", Some(&camera()), &[light]);
        assert!(text.starts_with("#usda 1.0"));
        assert!(text.contains("defaultPrim = \"Root\""));
        assert!(text.contains("upAxis = \"Y\""));
        assert!(text.contains("def Xform \"Root\""));
        assert!(text.contains("def Mesh \"my_grid\""));
        assert!(text.contains("def Material \"StreamPreview\""));
        assert!(text.contains("UsdPreviewSurface"));
        assert!(text.contains("def Camera \"Camera\""));
        assert!(text.contains("float horizontalAperture = 36"));
        assert!(text.contains("float verticalAperture = 20.250"));
        assert!(text.contains("matrix4d xformOp:transform"));
        assert!(text.contains("def DistantLight \"DistantLight_0\""));
        assert!(text.contains("rel material:binding = </Root/StreamPreview>"));
        assert!(text.contains("faceVertexCounts"));
        assert!(text.contains("primvars:normals"));
        // The mesh still round-trips through the SOP importer.
        let restored = crate::import::load(text.as_bytes(), crate::import::Format::Usd, None)
            .expect("import the stage");
        assert_eq!(restored.point_count(), geo.point_count());
        assert_eq!(restored.tri_count(), geo.tri_count());
    }

    #[test]
    fn a_point_cloud_becomes_a_scaled_point_instancer() {
        let mut points = Geometry::new();
        points.add_point(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, Vec3::ONE, 0.25);
        points.add_point(Vec3::new(1.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 0.5);
        let text = export(&points, "dust", None, &[]);
        assert!(text.contains("def PointInstancer \"dust\""));
        assert!(text.contains("rel prototypes = [</Root/Prototypes/StreamSphere>]"));
        assert!(text.contains("int[] protoIndices = [0, 0]"));
        assert!(text.contains("float3[] scales = [(0.250000, 0.250000, 0.250000), (0.500000"));
        assert!(text.contains("point3f[] positions = [(0.000000, 1.000000, 0.000000)"));
        assert!(!text.contains("def Mesh"));
    }

    #[test]
    fn the_camera_matrix_is_a_finite_row_major_transform() {
        let camera = camera();
        let view = view_matrix(camera.eye, camera.target, camera.up);
        assert!((view.transform_point3(camera.eye)).length() < 1e-4);
        let text = export(&Geometry::new(), "empty", Some(&camera), &[]);
        assert!(text.contains("matrix4d xformOp:transform = ("));
        assert!(!text.contains("nan") && !text.contains("NaN"));
    }
}
