//! WGSL sources. Shared parts are joined as text; `DEPTH_TEXTURE` is filled in according to the
//! MSAA sample count.
use crate::pipelines::Extra;

macro_rules! source {
    ($($file:literal),+) => { concat!($(include_str!(concat!("shaders/", $file, ".wgsl")), "\n"),+) };
}

const MESH: &str = source!("color", "common", "shadow", "pattern", "mesh");
pub const SKY: &str = source!("color", "common", "sky");
pub const UI: &str = source!("color", "common", "ui");
pub const MIP: &str = source!("quad", "mip");
pub const POST: &str = source!("color", "quad", "post");
pub const CONVERT: &str = source!("convert");
pub const OCCLUSION: &str = source!("color", "common", "quad", "occlusion");
const BEAM: &str = source!("color", "common", "shadow", "beam");
const SPRITE: &str = source!("color", "common", "sprite");
const DOF: &str = source!("color", "quad", "post", "dof");

fn depth(source: &str, multisampled: bool) -> String {
    let ty = if multisampled {
        "texture_depth_multisampled_2d"
    } else {
        "texture_depth_2d"
    };
    source.replace("DEPTH_TEXTURE", ty)
}
/// The surface shader with only the parts this frame needs. Text, because naga 31 panics on
/// `override` constants inside `if`.
pub fn mesh(extra: Extra) -> String {
    let mut source = MESH.to_string();
    for (name, on) in [
        ("LAMP_SHADOWS", extra.lamp_shadows),
        ("OCCLUSION", extra.occlusion),
        ("REFLECTIONS", extra.reflections),
    ] {
        source = source.replace(
            &format!("const {name} = false;"),
            &format!("const {name} = {on};"),
        );
    }
    source
}
pub fn beam(samples: u32) -> String {
    depth(BEAM, samples > 1).replace("SAMPLE_COUNT", &samples.to_string())
}
pub fn sprite(multisampled: bool) -> String {
    depth(SPRITE, multisampled)
}
pub fn dof(multisampled: bool) -> String {
    depth(DOF, multisampled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Bone, FrameUniform, GpuLight, Instance};
    use crate::post::Params;
    use crate::readback::ConvertInfo;
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    use std::mem::{offset_of, size_of};

    fn module(name: &str, source: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{name}:\n{}", e.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}:\n{}", e.emit_to_string(source)));
        module
    }

    #[test]
    fn every_shader_is_valid() {
        let everything = mesh(Extra {
            lamp_shadows: true,
            occlusion: true,
            reflections: true,
        });
        for name in ["LAMP_SHADOWS", "OCCLUSION", "REFLECTIONS"] {
            assert!(everything.contains(&format!("const {name} = true;")));
        }
        for (name, source) in [
            ("mesh", MESH.to_string()),
            ("mesh with everything", everything),
            ("sky", SKY.into()),
            ("ui", UI.into()),
            ("mip", MIP.into()),
            ("post", POST.into()),
            ("convert", CONVERT.into()),
            ("occlusion", OCCLUSION.into()),
            ("beam", beam(1)),
            ("beam msaa", beam(4)),
            ("sprite", sprite(false)),
            ("sprite msaa", sprite(true)),
            ("dof", dof(false)),
            ("dof msaa", dof(true)),
        ] {
            assert!(!module(name, &source).entry_points.is_empty(), "{name}");
        }
    }

    /// The size and offset of every member of a WGSL struct must match the Rust struct.
    fn same_layout(module: &naga::Module, name: &str, size: usize, fields: &[(&str, usize)]) {
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("struct {name} is missing"));
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("{name} is not a struct")
        };
        assert_eq!(*span as usize, size, "size of {name}");
        let found: Vec<_> = members
            .iter()
            .map(|m| (m.name.as_deref().unwrap_or(""), m.offset as usize))
            .collect();
        assert_eq!(found, fields, "{name}");
    }
    macro_rules! check {
        ($module:expr, $wgsl:literal, $ty:ty, $($field:ident),+) => {
            same_layout($module, $wgsl, size_of::<$ty>(), &[$((stringify!($field), offset_of!($ty, $field))),+]);
        };
    }

    #[test]
    fn struct_layouts_match() {
        let mesh = module("mesh", MESH);
        check!(
            &mesh,
            "Frame",
            FrameUniform,
            view_proj,
            light_view_proj,
            camera,
            right,
            up,
            forward,
            viewport,
            sun_direction,
            sun_color,
            shadow,
            ambient,
            sky_top,
            sky_horizon,
            fog,
            lights,
            effects
        );
        check!(
            &mesh, "Instance", Instance, row_x, row_y, row_z, color, emissive, surface, outline,
            fill, uv, info
        );
        check!(&mesh, "Light", GpuLight, position, color, direction, extra);
        same_layout(
            &mesh,
            "Affine",
            size_of::<Bone>(),
            &[("x", 0), ("y", 16), ("z", 32)],
        );
        let convert = module("convert", CONVERT);
        check!(&convert, "Info", ConvertInfo, width, height, words, stride);
        let post = module("post", POST);
        same_layout(&post, "Params", size_of::<Params>(), &[("p", 0)]);
    }

    #[test]
    fn shared_constants_match() {
        let (x, y) = crate::math::TILES;
        assert!(MESH.contains(&format!("const TILES = vec2f({x}.0, {y}.0);")));
        assert!(MESH.contains(&format!(
            "const SHADOW_SIZE = {}.0;",
            crate::math::SHADOW_SIZE
        )));
        assert!(MESH.contains(&format!(
            "const SHADOW_FAR = {}.0;",
            crate::math::SHADOW_FAR
        )));
        assert!(MESH.contains(&format!("const LAMP_SIZE = {}.0;", crate::math::LAMP_SIZE)));
        assert!(MESH.contains(&format!("const LAMP_NEAR = {};", crate::math::LAMP_NEAR)));
        assert!(MESH.contains(&format!(
            "const MIRROR_ROUGH = {};",
            crate::frame::MIRROR_ROUGH
        )));
        use crate::frame::{MIRRORED, NORMAL_MAP, SKINNED, UNLIT};
        for (name, value) in [
            ("UNLIT", UNLIT),
            ("NORMAL_MAP", NORMAL_MAP),
            ("SKINNED", SKINNED),
            ("MIRRORED", MIRRORED),
        ] {
            assert!(
                MESH.contains(&format!("const {name} = {value}u;")),
                "{name}"
            );
        }
    }
}
