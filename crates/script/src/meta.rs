//! Knowledge about Roblox classes: properties, defaults, events, and suggestions for typos.

use rbx_reflection::{
    ClassDescriptor, ClassTag, DataType, PropertyDescriptor, PropertyKind, PropertySerialization,
    ReflectionDatabase, Scriptability,
};
use rbx_types::{Variant, VariantType};
use std::sync::OnceLock;
use voidcam_core::glam::{Affine3A, Mat3, Vec2, Vec3};
use voidcam_core::{Color3, ColorKey, EnumItem, Error, NumberKey, Result, UDim, UDim2, Value};

pub fn db() -> &'static ReflectionDatabase<'static> {
    static DB: OnceLock<&'static ReflectionDatabase<'static>> = OnceLock::new();
    // Always use the bundled database: a local copy owned by the user could change the results.
    DB.get_or_init(rbx_reflection_database::get_bundled)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Bool,
    Number,
    Int,
    String,
    /// A String that holds a file path or an asset key.
    Content,
    Vector2,
    Vector3,
    CFrame,
    Color3,
    BrickColor,
    UDim,
    UDim2,
    NumberRange,
    NumberSequence,
    ColorSequence,
    Enum(&'static str),
    /// Stored as the text "family, weight, Italic".
    Font,
    /// Stored as the text "x0, y0, x1, y1".
    Rect,
    Ref,
    /// Exists in Roblox but cannot be stored in `Dom`; holds the explanation.
    Unsupported(&'static str),
}

#[derive(Debug)]
pub struct Prop {
    /// The canonical spelling; old aliases such as `CoordinateFrame` have been translated.
    pub name: &'static str,
    pub kind: Kind,
    pub read_only: bool,
    pub default: Value,
}

pub fn class(name: &str) -> Option<&'static ClassDescriptor<'static>> {
    db().classes.get(name)
}

pub fn is_a(class_name: &str, ancestor: &str) -> bool {
    match class(class_name) {
        Some(c) => db().superclasses_iter(c).any(|s| s.name == ancestor),
        None => class_name == ancestor,
    }
}

pub fn is_service(name: &str) -> bool {
    class(name).is_some_and(|c| c.tags.contains(&ClassTag::Service))
}

pub fn check_creatable(name: &str) -> Result<()> {
    let Some(c) = class(name) else {
        return Err(Error::new(format!(
            "Unknown class '{name}'{}",
            suggest(name, creatable())
        )));
    };
    if c.tags.contains(&ClassTag::Service) {
        return Err(Error::new(format!(
            "'{name}' is a service; use game:GetService(\"{name}\")"
        )));
    }
    if c.tags.contains(&ClassTag::NotCreatable) {
        return Err(Error::new(format!(
            "Class '{name}' cannot be created with Instance.new"
        )));
    }
    Ok(())
}

fn creatable() -> impl Iterator<Item = &'static str> {
    db().classes.values().filter_map(|c| {
        (!c.tags.contains(&ClassTag::NotCreatable) && !c.tags.contains(&ClassTag::Service))
            .then_some(c.name)
    })
}

pub fn services() -> impl Iterator<Item = &'static str> {
    db().classes
        .values()
        .filter_map(|c| c.tags.contains(&ClassTag::Service).then_some(c.name))
}

/// Additional properties of this tool (see ARCHITECTURE.md) and those of classes that Roblox does
/// not open to scripts.
const EXTRA: &[(&str, &str, Kind)] = &[
    ("BasePart", "Roughness", Kind::Number),
    ("BasePart", "Metalness", Kind::Number),
    ("BasePart", "Emissive", Kind::Color3),
    ("BasePart", "EmissiveStrength", Kind::Number),
    ("BasePart", "SurfaceMap", Kind::Content),
    ("BasePart", "EmissiveMap", Kind::Content),
    ("BasePart", "DoubleSided", Kind::Bool),
    ("BasePart", "AlphaCutoff", Kind::Number),
    ("BasePart", "Unlit", Kind::Bool),
    ("SurfaceAppearance", "Unlit", Kind::Bool),
    ("SurfaceAppearance", "Roughness", Kind::Number),
    ("SurfaceAppearance", "Metalness", Kind::Number),
    ("SurfaceAppearance", "Emissive", Kind::Color3),
    ("SurfaceAppearance", "EmissiveStrength", Kind::Number),
    ("SurfaceAppearance", "SurfaceMap", Kind::Content),
    ("SurfaceAppearance", "EmissiveMap", Kind::Content),
    ("SurfaceAppearance", "DoubleSided", Kind::Bool),
    ("SurfaceAppearance", "AlphaCutoff", Kind::Number),
    ("Decal", "Unlit", Kind::Bool),
    ("ColorCorrectionEffect", "Vignette", Kind::Number),
    ("LuaSourceContainer", "Source", Kind::String),
    ("AnimationTrack", "AnimationId", Kind::Content),
];

pub fn prop(class_name: &str, name: &str) -> Option<Prop> {
    let c = class(class_name)?;
    let open = |p: &&PropertyDescriptor| {
        !matches!(p.scriptability, Scriptability::None | Scriptability::Custom)
    };
    let Some(found) = descriptor(c, name).filter(open) else {
        let (_, name, kind) = EXTRA
            .iter()
            .find(|(owner, n, _)| *n == name && is_a(class_name, owner))?;
        let default = if *kind == Kind::String {
            zero(*kind)
        } else {
            Value::Nil
        };
        return Some(Prop {
            name,
            kind: *kind,
            read_only: false,
            default,
        });
    };
    let found = match &found.kind {
        PropertyKind::Alias { alias_for } => descriptor(c, alias_for)?,
        _ => found,
    };
    let kind = if found.name == "EmissiveMaskContent" {
        // Has no old name, so it is set directly to a file path.
        Kind::Content
    } else {
        kind(&found.data_type)
    };
    // `MeshId` and its relatives are read-only in Roblox but stored in files: here they may be set.
    let read_only = matches!(found.scriptability, Scriptability::Read)
        && matches!(
            found.kind,
            PropertyKind::Canonical {
                serialization: PropertySerialization::DoesNotSerialize
            }
        );
    let default = drawn_default(class_name, found.name).unwrap_or_else(|| {
        db().find_default_property(c, found.name)
            .and_then(|v| from_variant(v, kind))
            .unwrap_or_else(|| zero(kind))
    });
    Some(Prop {
        name: found.name,
        kind,
        read_only,
        default,
    })
}

/// The defaults `sim` uses for empty properties, where they differ from the database.
fn drawn_default(class_name: &str, name: &str) -> Option<Value> {
    match (class_name, name) {
        ("Lighting", "GlobalShadows") => Some(Value::Bool(true)),
        ("Lighting", "ClockTime") => Some(Value::Number(14.0)),
        _ => None,
    }
}

/// Visual and sound properties that are accepted but have no effect yet: (class, name, hint).
const IGNORED: &[(&str, &[&str], &str)] = &[
    (
        "Camera",
        &["ProjectionType", "OrthographicSize", "OrthographicMode"],
        "the camera is always perspective; for an isometric look use a small FieldOfView (for example 5) from far away",
    ),
    (
        "Camera",
        &[
            "DiagonalFieldOfView",
            "MaxAxisFieldOfView",
            "FieldOfViewMode",
        ],
        "use FieldOfView, which is the vertical angle",
    ),
    (
        "BasePart",
        &["MaterialVariant"],
        "set the textures through SurfaceAppearance",
    ),
    (
        "Decal",
        &[
            "ColorMap",
            "NormalMap",
            "RoughnessMap",
            "MetalnessMap",
            "EmissiveMaskContent",
            "EmissiveStrength",
            "EmissiveTint",
        ],
        "only Texture is drawn; use SurfaceAppearance on a MeshPart",
    ),
    (
        "ParticleEmitter",
        &[
            "WarpEnabled",
            "BaseWarpStrength",
            "DetailEnabled",
            "AlphaErosion",
        ],
        "use a flipbook or another texture",
    ),
    (
        "Sound",
        &["PlaybackRegionsEnabled", "PlaybackRegion", "LoopRegion"],
        "trim the sound file, or control TimePosition and Stop",
    ),
    ("Sound", &["PlayOnRemove"], "call Play yourself"),
    ("SoundService", &["AmbientReverb"], "use Reverb in Synth"),
    (
        "Sky",
        &[
            "SunAngularSize",
            "MoonAngularSize",
            "SunTextureId",
            "MoonTextureId",
            "SkyboxOrientation",
        ],
        "the sky is drawn as a gradient",
    ),
    (
        "ColorCorrectionEffect",
        &["ColorLutContent"],
        "use Brightness, Contrast, Saturation, and TintColor",
    ),
    ("Atmosphere", &["StartDistance"], "adjust Density and Haze"),
    (
        "SurfaceAppearance",
        &["ResampleMode"],
        "textures are always smoothed",
    ),
    ("Decal", &["ResampleMode"], "textures are always smoothed"),
];

/// (name, hint) of this class's properties that have no effect yet.
pub fn ignored(class_name: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    IGNORED
        .iter()
        .filter(move |(owner, ..)| is_a(class_name, owner))
        .flat_map(|(_, names, hint)| names.iter().map(move |n| (*n, *hint)))
}

pub fn ignored_message(class_name: &str, name: &str, hint: &str) -> String {
    format!("{class_name}.{name} has no effect in this tool yet; {hint}")
}

/// Read-only values that are not computed: reading them is an error, not a misleading zero.
pub fn unknown_value(name: &str) -> Option<&'static str> {
    Some(match name {
        "PlaybackLoudness" => "drive it from known beats, for example with Timeline:Call",
        "AssemblyRootPart" => "keep the main part yourself, for example in Model.PrimaryPart",
        "AssemblyCenterOfMass" | "CenterOfMass" | "CurrentPhysicalProperties" => {
            "compute it from CFrame, Size, and Mass"
        }
        "AbsoluteRotation" => "add up the Rotation of its ancestors",
        "AbsoluteCanvasSize"
        | "AbsoluteWindowSize"
        | "AbsoluteContentSize"
        | "AbsoluteCellCount"
        | "AbsoluteCellSize" => "compute it from Size, Position, and Stage.Size",
        "ContentText" | "LocalizedText" => "read Text",
        "FrameNumber" => "compute it from Stage.Time * Stage.FPS",
        "RootMotion" | "RootMotionWeight" => "move its root with CFrame",
        _ => return None,
    })
}

fn descriptor(
    c: &'static ClassDescriptor<'static>,
    name: &str,
) -> Option<&'static PropertyDescriptor<'static>> {
    db().superclasses_iter(c)
        .find_map(|s| s.properties.get(name))
}

pub fn prop_names(class_name: &str) -> Vec<&'static str> {
    let Some(c) = class(class_name) else {
        return vec![];
    };
    db().superclasses_iter(c)
        .flat_map(|s| s.properties.values())
        .filter(|p| !matches!(p.scriptability, Scriptability::None | Scriptability::Custom))
        .map(|p| p.name)
        .chain(EXTRA.iter().filter(|e| is_a(class_name, e.0)).map(|e| e.1))
        .collect()
}

fn kind(ty: &DataType<'static>) -> Kind {
    use VariantType as T;
    match ty {
        DataType::Enum(name) => Kind::Enum(name),
        DataType::Value(t) => match t {
            T::Bool => Kind::Bool,
            T::Float32 | T::Float64 => Kind::Number,
            T::Int32 | T::Int64 => Kind::Int,
            T::String | T::BinaryString | T::SharedString => Kind::String,
            T::ContentId => Kind::Content,
            T::Vector2 | T::Vector2int16 => Kind::Vector2,
            T::Vector3 | T::Vector3int16 => Kind::Vector3,
            T::CFrame | T::OptionalCFrame => Kind::CFrame,
            T::Color3 | T::Color3uint8 => Kind::Color3,
            T::BrickColor => Kind::BrickColor,
            T::UDim => Kind::UDim,
            T::UDim2 => Kind::UDim2,
            T::NumberRange => Kind::NumberRange,
            T::NumberSequence => Kind::NumberSequence,
            T::ColorSequence => Kind::ColorSequence,
            T::Ref => Kind::Ref,
            T::Content => Kind::Unsupported(
                "use the older text property, for example TextureID, MeshId, Texture, or Image",
            ),
            T::Font => Kind::Font,
            T::Rect => Kind::Rect,
            T::PhysicalProperties => Kind::Unsupported("mass and friction follow Material"),
            _ => Kind::Unsupported("its data type is not supported yet"),
        },
        _ => Kind::Unsupported("its data type is not supported yet"),
    }
}

fn zero(kind: Kind) -> Value {
    match kind {
        Kind::Bool => Value::Bool(false),
        Kind::Number | Kind::Int => Value::Number(0.0),
        Kind::String | Kind::Content => Value::String(String::new()),
        Kind::Vector2 => Value::Vector2(Vec2::ZERO),
        Kind::Vector3 => Value::Vector3(Vec3::ZERO),
        Kind::CFrame => Value::CFrame(Affine3A::IDENTITY),
        Kind::Color3 => Value::Color3(Color3::WHITE),
        Kind::UDim => Value::UDim(UDim::default()),
        Kind::UDim2 => Value::UDim2(UDim2::default()),
        Kind::NumberRange => Value::NumberRange(0.0, 0.0),
        Kind::Enum(ty) => enum_by_value(ty, 0).map_or(Value::Nil, Value::Enum),
        Kind::Ref => Value::Ref(None),
        Kind::Rect => Value::String("0, 0, 0, 0".into()),
        Kind::Font => Value::String("Arial".into()),
        _ => Value::Nil,
    }
}

fn from_variant(v: &Variant, kind: Kind) -> Option<Value> {
    let v3 = |v: &rbx_types::Vector3| Vec3::new(v.x, v.y, v.z);
    let c3 = |c: &rbx_types::Color3| Color3::new(c.r, c.g, c.b);
    let cf = |c: &rbx_types::CFrame| {
        let m = &c.orientation;
        Affine3A::from_mat3_translation(
            Mat3::from_cols(v3(&m.x), v3(&m.y), v3(&m.z)).transpose(),
            v3(&c.position),
        )
    };
    Some(match v {
        Variant::Bool(v) => Value::Bool(*v),
        Variant::Float32(v) => Value::Number(*v as f64),
        Variant::Float64(v) => Value::Number(*v),
        Variant::Int32(v) => Value::Number(*v as f64),
        Variant::Int64(v) => Value::Number(*v as f64),
        Variant::String(v) => Value::String(v.clone()),
        Variant::ContentId(v) => Value::String(v.as_str().into()),
        Variant::Vector2(v) => Value::Vector2(Vec2::new(v.x, v.y)),
        Variant::Vector3(v) => Value::Vector3(v3(v)),
        Variant::CFrame(v) => Value::CFrame(cf(v)),
        Variant::OptionalCFrame(v) => Value::CFrame(v.as_ref().map(cf).unwrap_or_default()),
        Variant::Color3(v) => Value::Color3(c3(v)),
        Variant::Color3uint8(v) => Value::Color3(c3(&(*v).into())),
        Variant::UDim(v) => Value::UDim(UDim {
            scale: v.scale,
            offset: v.offset as f32,
        }),
        Variant::UDim2(v) => Value::UDim2(UDim2 {
            x: UDim {
                scale: v.x.scale,
                offset: v.x.offset as f32,
            },
            y: UDim {
                scale: v.y.scale,
                offset: v.y.offset as f32,
            },
        }),
        Variant::NumberRange(v) => Value::NumberRange(v.min, v.max),
        Variant::NumberSequence(v) => Value::NumberSequence(
            v.keypoints
                .iter()
                .map(|k| NumberKey {
                    time: k.time,
                    value: k.value,
                    envelope: k.envelope,
                })
                .collect(),
        ),
        Variant::ColorSequence(v) => Value::ColorSequence(
            v.keypoints
                .iter()
                .map(|k| ColorKey {
                    time: k.time,
                    color: c3(&k.color),
                })
                .collect(),
        ),
        Variant::Rect(r) => Value::String(format!(
            "{}, {}, {}, {}",
            r.min.x, r.min.y, r.max.x, r.max.y
        )),
        Variant::Font(f) => {
            let italic = if f.style == rbx_types::FontStyle::Italic {
                ", Italic"
            } else {
                ""
            };
            Value::String(format!("{}, {:?}{italic}", f.family, f.weight))
        }
        Variant::Enum(v) => match kind {
            Kind::Enum(ty) => Value::Enum(enum_by_value(ty, v.to_u32())?),
            _ => return None,
        },
        _ => return None,
    })
}

pub fn enum_by_value(ty: &str, value: u32) -> Option<EnumItem> {
    let items = &db().enums.get(ty)?.items;
    // Some values have an old and a new name; taking the first alphabetically keeps it stable.
    let name = items
        .iter()
        .filter(|(_, v)| **v == value)
        .map(|(n, _)| *n)
        .min()?;
    Some(EnumItem {
        ty: ty.into(),
        name: name.into(),
        value,
    })
}

pub fn enum_by_name(ty: &str, name: &str) -> Result<EnumItem> {
    let e = db().enums.get(ty).ok_or_else(|| {
        Error::new(format!(
            "Unknown Enum.{ty}{}",
            suggest(ty, db().enums.keys().copied())
        ))
    })?;
    // Roblox renamed the zero key to None and kept Unknown as a legacy name.
    let name = if ty == "KeyCode" && name == "Unknown" {
        "None"
    } else {
        name
    };
    match e.items.get(name) {
        Some(value) => Ok(EnumItem {
            ty: ty.into(),
            name: name.into(),
            value: *value,
        }),
        None => Err(Error::new(format!(
            "'{name}' is not a member of Enum.{ty}{}",
            suggest(name, e.items.keys().copied())
        ))),
    }
}

/// Events per class. Those that never happen without players or physics are in `SILENT_EVENTS`.
const EVENTS: &[(&str, &[&str])] = &[
    (
        "Instance",
        &[
            "Changed",
            "ChildAdded",
            "ChildRemoved",
            "DescendantAdded",
            "DescendantRemoving",
            "AncestryChanged",
            "AttributeChanged",
            "Destroying",
        ],
    ),
    (
        "RunService",
        &[
            "PreRender",
            "RenderStepped",
            "PreAnimation",
            "PreSimulation",
            "Stepped",
            "PostSimulation",
            "Heartbeat",
        ],
    ),
    (
        "UserInputService",
        &[
            "InputBegan",
            "InputChanged",
            "InputEnded",
            "LastInputTypeChanged",
        ],
    ),
    ("Players", &["PlayerAdded", "PlayerRemoving"]),
    ("RemoteEvent", &["OnServerEvent", "OnClientEvent"]),
    ("TweenBase", &["Completed"]),
    ("AnimationTrack", &["Stopped", "Ended", "DidLoop"]),
    ("Animator", &["AnimationPlayed"]),
    ("AnimationController", &["AnimationPlayed"]),
    ("Humanoid", &["AnimationPlayed"]),
    (
        "Sound",
        &[
            "Played", "Paused", "Resumed", "Stopped", "Ended", "DidLoop", "Loaded",
        ],
    ),
    ("BindableEvent", &["Event"]),
];

const SILENT_EVENTS: &[(&str, &[&str])] = &[
    ("BasePart", &["Touched", "TouchEnded"]),
    (
        "Humanoid",
        &[
            "Died",
            "Running",
            "Jumping",
            "StateChanged",
            "HealthChanged",
            "Touched",
            "MoveToFinished",
            "FreeFalling",
            "Seated",
        ],
    ),
    (
        "UserInputService",
        &[
            "JumpRequest",
            "TouchTap",
            "WindowFocused",
            "WindowFocusReleased",
        ],
    ),
    (
        "GuiButton",
        &[
            "Activated",
            "MouseButton1Click",
            "MouseButton1Down",
            "MouseButton1Up",
            "MouseButton2Click",
        ],
    ),
    (
        "GuiObject",
        &[
            "InputBegan",
            "InputChanged",
            "InputEnded",
            "MouseEnter",
            "MouseLeave",
            "MouseMoved",
        ],
    ),
    ("AnimationTrack", &["KeyframeReached"]),
    (
        "ProximityPrompt",
        &["Triggered", "TriggerEnded", "PromptShown", "PromptHidden"],
    ),
    (
        "ClickDetector",
        &[
            "MouseClick",
            "RightMouseClick",
            "MouseHoverEnter",
            "MouseHoverLeave",
        ],
    ),
    ("DataModel", &["Close", "Loaded"]),
];

/// `Some(true)` = an event that will never fire in this tool.
pub fn event(class_name: &str, name: &str) -> Option<(&'static str, bool)> {
    let find = |list: &'static [(&str, &[&str])]| {
        list.iter()
            .filter(|(owner, _)| is_a(class_name, owner))
            .find_map(|(_, names)| names.iter().copied().find(|n| *n == name))
    };
    find(EVENTS)
        .map(|n| (n, false))
        .or_else(|| find(SILENT_EVENTS).map(|n| (n, true)))
}

/// The phrase ". Did you mean 'X'?", or empty when nothing is similar.
pub fn suggest<'a>(name: &str, options: impl Iterator<Item = &'a str>) -> String {
    let wanted = name.to_lowercase();
    options
        .map(|o| (distance(&wanted, &o.to_lowercase()), o))
        .filter(|(d, _)| *d <= name.len().div_ceil(3))
        .min()
        .map(|(_, o)| format!(". Did you mean '{o}'?"))
        .unwrap_or_default()
}

/// The number of typos; two swapped letters count as one.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    d[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        d[i][0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}
