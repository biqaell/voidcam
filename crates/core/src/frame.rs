use glam::{Affine2, Mat4, Quat, Vec2, Vec3, Vec4};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    /// Linear, multiplied by the material color. White when unused.
    pub color: Vec4,
    pub joints: [u16; 4],
    /// Sums to 1 for a skinned mesh, all 0 for an ordinary mesh.
    pub weights: Vec4,
}

/// Triangles are counterclockwise when seen from the front.
#[derive(Debug, Clone, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Debug, Clone)]
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    /// 8-bit RGBA, first row at the top.
    pub rgba: Vec<u8>,
    /// True for color, false for normal maps and metalness/roughness.
    pub srgb: bool,
}

/// Asset key: a file path or a made-up name, for example `glb:chair.glb#mesh0` or `shape:Ball`. The
/// content behind a key must never change; an edited mesh gets a new key (`edit:12:v3`).
pub type AssetKey = Arc<str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    Translation,
    Rotation,
    Scale,
    Morph(u8),
}

#[derive(Debug, Clone)]
pub struct ClipTrack {
    /// The name of the Bone or Motor6D being moved.
    pub target: String,
    pub channel: Channel,
    pub times: Vec<f32>,
    /// xyz for translation and scale, an xyzw quaternion for rotation. Local values relative to the
    /// parent.
    pub values: Vec<Vec4>,
    pub step: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Clip {
    pub duration: f32,
    pub tracks: Vec<ClipTrack>,
}

#[derive(Debug, Default)]
pub struct Assets {
    pub meshes: HashMap<AssetKey, Arc<MeshData>>,
    pub morphs: HashMap<AssetKey, Arc<[crate::MorphTarget]>>,
    pub images: HashMap<AssetKey, Arc<ImageData>>,
    pub clips: HashMap<AssetKey, Arc<Clip>>,
    pub smooth_grids: HashMap<crate::Id, Vec<u8>>,
    pub expanded_grids: HashMap<crate::Id, Vec<(String, Vec<u8>)>>,
}

/// Texture properties that hold numbers rather than color, and are therefore read without sRGB.
pub fn is_data_map(prop: &str) -> bool {
    matches!(
        prop,
        "NormalMap" | "MetalnessMap" | "RoughnessMap" | "SurfaceMap" | "EmissiveMaskContent"
    )
}

impl Assets {
    /// The image key for `text` in property `prop`. The same file can be used as color and as data;
    /// its data version is registered with the suffix `#data`.
    pub fn image_for(&self, prop: &str, text: &str) -> Option<&AssetKey> {
        let data = is_data_map(prop)
            .then(|| self.images.get_key_value(format!("{text}#data").as_str()))
            .flatten();
        data.or_else(|| self.images.get_key_value(text))
            .map(|found| found.0)
    }
}

/// Procedural surface patterns computed in the shader, without texture files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum Pattern {
    #[default]
    None = 0,
    Stone,
    Wood,
    Metal,
    Grass,
    Sand,
    Brick,
    Fabric,
    Ice,
    Concrete,
}

#[derive(Debug, Clone)]
pub struct Material {
    /// Linear, alpha = 1 - Transparency.
    pub color: Vec4,
    pub color_map: Option<AssetKey>,
    pub normal_map: Option<AssetKey>,
    /// Green = roughness, blue = metalness (glTF layout).
    pub surface_map: Option<AssetKey>,
    pub roughness: f32,
    pub metalness: f32,
    /// Emitted light, linear, may be far above 1 to trigger bloom.
    pub emissive: Vec3,
    pub emissive_map: Option<AssetKey>,
    pub pattern: Pattern,
    /// Discard pixels with alpha below this value; 0 means ordinary transparent blending.
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub unlit: bool,
    /// Tiling, offset, and rotation of all textures on top of the mesh UVs.
    pub uv: Affine2,
    /// The texture covers 0..1 exactly once: its edges are not blended with the opposite side.
    pub clamp: bool,
    /// Lies exactly on the surface of the previous `Draw` (same mesh and transform): drawn after
    /// it, in list order.
    pub layer: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Vec4::ONE,
            color_map: None,
            normal_map: None,
            surface_map: None,
            roughness: 0.7,
            metalness: 0.0,
            emissive: Vec3::ZERO,
            emissive_map: None,
            pattern: Pattern::None,
            alpha_cutoff: 0.0,
            double_sided: false,
            unlit: false,
            uv: Affine2::IDENTITY,
            clamp: false,
            layer: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Draw {
    /// The part it came from, for scene checks; the renderer does not use it.
    pub id: Option<crate::Id>,
    pub mesh: AssetKey,
    pub transform: Mat4,
    pub material: Material,
    /// World matrix * inverse bind per bone; `transform` is ignored when this is filled.
    pub skin: Option<Arc<Vec<Mat4>>>,
    pub cast_shadow: bool,
    /// Outline and fill color from `Highlight`, linear; alpha 0 means off.
    pub outline: Vec4,
    pub fill: Vec4,
}

#[derive(Debug, Clone, Copy)]
pub struct Light {
    pub position: Vec3,
    pub direction: Vec3,
    /// Linear, already multiplied by brightness.
    pub color: Vec3,
    pub range: f32,
    /// Cosine of half the cone angle; -1 for a point light.
    pub cone: f32,
    pub shadows: bool,
    /// Strength of the visible cone of light in the air, 0..1; 0 = off.
    pub beam: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Sprite {
    pub position: Vec3,
    pub size: Vec2,
    pub rotation: f32,
    pub color: Vec4,
    /// Top-left corner and size of the texture region (flipbook).
    pub uv: Vec4,
    /// When set, the sprite is stretched along this vector (ParticleOrientation.VelocityParallel).
    pub stretch: Vec3,
}

#[derive(Debug, Clone)]
pub struct SpriteBatch {
    /// `None` means a soft round dot of light.
    pub texture: Option<AssetKey>,
    /// 0 = ordinary blending, 1 = additive light (LightEmission).
    pub additive: f32,
    /// 0 = unaffected by lights (LightInfluence).
    pub lit: f32,
    pub sprites: Vec<Sprite>,
}

/// A triangle strip for Trail and Beam: each pair of consecutive points is left and right.
#[derive(Debug, Clone)]
pub struct Ribbon {
    pub texture: Option<AssetKey>,
    pub additive: f32,
    pub points: Vec<(Vec3, Vec2, Vec4)>,
}

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub position: Vec3,
    pub rotation: Quat,
    /// Vertical field of view in radians.
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 5.0, 15.0),
            rotation: Quat::IDENTITY,
            fov: 1.2217,
            near: 0.1,
            far: 5000.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Environment {
    /// Direction toward the sun or the moon.
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub ambient: Vec3,
    pub sky_top: Vec3,
    pub sky_horizon: Vec3,
    pub stars: f32,
    pub fog_color: Vec3,
    /// Exponential fog density per stud.
    pub fog_density: f32,
    pub shadows: bool,
    /// Screen-space ambient occlusion, 0..1; 0 = off.
    pub ambient_occlusion: f32,
    /// Screen-space reflections on smooth surfaces, 0..1; 0 = off.
    pub reflections: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            sun_direction: Vec3::new(0.4, 0.8, 0.45).normalize(),
            sun_color: Vec3::splat(3.0),
            ambient: Vec3::splat(0.35),
            sky_top: Vec3::new(0.10, 0.25, 0.60),
            sky_horizon: Vec3::new(0.55, 0.70, 0.90),
            stars: 0.0,
            fog_color: Vec3::new(0.55, 0.70, 0.90),
            fog_density: 0.0,
            shadows: true,
            ambient_occlusion: 0.0,
            reflections: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Post {
    /// In stops: 0 = neutral, +1 = twice as bright.
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub bloom_threshold: f32,
    /// 0..1, a fraction of the screen height.
    pub bloom_size: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub tint: Vec3,
    /// Blur radius as a fraction of the screen height.
    pub blur: f32,
    /// (focus distance, sharp range, near blur strength, far blur strength); strength 0 = off.
    pub depth_of_field: Vec4,
    pub vignette: f32,
}

impl Default for Post {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            bloom_intensity: 0.0,
            bloom_threshold: 1.0,
            bloom_size: 0.05,
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            tint: Vec3::ONE,
            blur: 0.0,
            depth_of_field: Vec4::ZERO,
            vignette: 0.0,
        }
    }
}

/// 2D rectangles from ScreenGui, in pixels from the top left, drawn in order after post-processing.
#[derive(Debug, Clone)]
pub struct UiQuad {
    pub position: Vec2,
    pub size: Vec2,
    pub rotation: f32,
    pub color: Vec4,
    pub corner_radius: f32,
    pub texture: Option<AssetKey>,
    pub uv: Vec4,
}

#[derive(Debug, Clone, Default)]
pub struct FrameScene {
    pub camera: Camera,
    pub environment: Environment,
    pub post: Post,
    pub draws: Vec<Draw>,
    pub lights: Vec<Light>,
    pub sprites: Vec<SpriteBatch>,
    pub ribbons: Vec<Ribbon>,
    pub ui: Vec<UiQuad>,
}

/// A sound that starts playing at second `start` of the video.
#[derive(Debug, Clone)]
pub struct SoundCue {
    pub path: std::path::PathBuf,
    pub start: f64,
    /// The second it is stopped; `None` = until the file ends.
    pub stop: Option<f64>,
    /// Start from this second inside the file.
    pub offset: f64,
    pub volume: f32,
    /// Stereo balance from -1 (left) to 1 (right).
    pub pan: f32,
    pub speed: f32,
    pub looped: bool,
}
