//! Translates property names and values between Roblox files and `Dom`.

use panggung_core::glam::{Affine3A, Mat3, Vec2, Vec3};
use panggung_core::{Color3, ColorKey, EnumItem, Id, NumberKey, UDim, UDim2, Value};
use rbx_reflection::{
    DataType, PropertyDescriptor, PropertyKind, PropertyMigration, PropertySerialization,
    ReflectionDatabase,
};
use rbx_types::{self as rt, Variant, VariantType};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Attribute prefix for properties Roblox cannot store.
pub const PREFIX: &str = "Panggung_";

pub type Property = PropertyDescriptor<'static>;

/// Always the bundled database: a local copy owned by the user could change the results.
pub fn db() -> &'static ReflectionDatabase<'static> {
    static DB: OnceLock<&'static ReflectionDatabase<'static>> = OnceLock::new();
    DB.get_or_init(rbx_reflection_database::get_bundled)
}

fn owners(class: &str) -> impl Iterator<Item = &'static rbx_reflection::ClassDescriptor<'static>> {
    let first = db().classes.get(class);
    first.into_iter().flat_map(|c| db().superclasses_iter(c))
}

pub fn is_service(class: &str) -> bool {
    db().classes
        .get(class)
        .is_some_and(|c| c.tags.contains(&rbx_reflection::ClassTag::Service))
}

/// The canonical descriptor; old aliases are followed.
pub fn property(class: &str, name: &str) -> Option<&'static Property> {
    let find = |name: &str| owners(class).find_map(|c| c.properties.get(name));
    let found = find(name)?;
    match &found.kind {
        PropertyKind::Alias { alias_for } => find(alias_for),
        _ => Some(found),
    }
}

pub fn is_default(class: &str, name: &str, value: &Variant) -> bool {
    owners(class).find_map(|c| c.default_properties.get(name)) == Some(value)
}

/// Holds a file path or an asset key.
pub fn is_content(class: &str, name: &str) -> bool {
    match property(class, name) {
        Some(p) => matches!(
            p.data_type.ty(),
            VariantType::ContentId | VariantType::Content
        ),
        None => matches!(name, "SurfaceMap" | "EmissiveMap"),
    }
}

type Old = (&'static Property, &'static PropertyMigration<'static>);

/// The old name scripts use for a property that results from a migration: `MeshContent` comes from
/// `MeshId`.
fn old_name(class: &str, name: &str) -> Option<Old> {
    static OLD: OnceLock<HashMap<(&'static str, &'static str), Old>> = OnceLock::new();
    let map = OLD.get_or_init(|| {
        let mut map = HashMap::new();
        for c in db().classes.values() {
            for p in c.properties.values() {
                let PropertyKind::Canonical {
                    serialization: PropertySerialization::Migrate(m),
                } = &p.kind
                else {
                    continue;
                };
                // `Color` is already the name scripts use.
                if p.data_type.ty() != VariantType::BrickColor {
                    for new in m.new_property_names() {
                        map.insert((c.name, *new), (p, m));
                    }
                }
            }
        }
        map
    });
    owners(class).find_map(|c| map.get(&(c.name, name)).copied())
}

/// The reverse of a migration: (public name, value). `None` when this property does not come from a
/// migration or its value has no old counterpart.
pub fn unmigrate(class: &str, name: &str, value: &Variant) -> Option<(&'static str, Value)> {
    let (old, migration) = old_name(class, name)?;
    let same = |v: Variant| migration.perform(&v).is_ok_and(|new| new == *value);
    let value = match old.data_type.ty() {
        VariantType::ContentId => from_variant(value, None)?,
        VariantType::Int64 => {
            let Variant::Content(c) = value else {
                return None;
            };
            let digits = c.as_uri().unwrap_or("0").rsplit(['/', '=']).next()?;
            Value::Number(digits.parse().ok()?)
        }
        VariantType::Bool => Value::Bool([true, false].into_iter().find(|b| same((*b).into()))?),
        VariantType::UDim => from_variant(value, None)?,
        VariantType::Enum => {
            let Variant::Font(font) = value else {
                return None;
            };
            let all = (0..64).map(rt::Enum::from_u32);
            let exact = all.clone().find(|e| same((*e).into()));
            let family = |e: &rt::Enum| matches!(migration.perform(&(*e).into()), Ok(Variant::Font(f)) if f.family == font.family);
            let item = exact.or_else(|| all.clone().find(family))?;
            Value::Enum(enum_by_value("Font", item.to_u32())?)
        }
        _ => return None,
    };
    Some((old.name, value))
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

/// For names written in this crate's own code.
pub fn enum_value(ty: &str, name: &str) -> Value {
    let value = db().enums.get(ty).and_then(|e| e.items.get(name)).copied();
    Value::Enum(EnumItem {
        ty: ty.into(),
        name: name.into(),
        value: value.unwrap_or(0),
    })
}

fn vec3(v: &rt::Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
fn vector3(v: Vec3) -> rt::Vector3 {
    rt::Vector3::new(v.x, v.y, v.z)
}
fn color3(c: rt::Color3) -> Color3 {
    Color3::new(c.r, c.g, c.b)
}
fn to_color3(c: Color3) -> rt::Color3 {
    rt::Color3::new(c.r, c.g, c.b)
}

// `Matrix3` is stored by row in the file, by column in glam.
fn affine(c: &rt::CFrame) -> Affine3A {
    let m = &c.orientation;
    let rows = Mat3::from_cols(vec3(&m.x), vec3(&m.y), vec3(&m.z));
    Affine3A::from_mat3_translation(rows.transpose(), vec3(&c.position))
}
fn cframe(a: &Affine3A) -> rt::CFrame {
    let rows = Mat3::from(a.matrix3).transpose();
    rt::CFrame::new(
        vector3(a.translation.into()),
        rt::Matrix3::new(
            vector3(rows.x_axis),
            vector3(rows.y_axis),
            vector3(rows.z_axis),
        ),
    )
}
fn udim(u: &rt::UDim) -> UDim {
    UDim {
        scale: u.scale,
        offset: u.offset as f32,
    }
}
fn to_udim(u: &UDim) -> rt::UDim {
    rt::UDim::new(u.scale, u.offset.round() as i32)
}

/// `None` when the type has no counterpart. `Ref` is translated by the caller.
pub fn from_variant(v: &Variant, enum_type: Option<&str>) -> Option<Value> {
    Some(match v {
        Variant::Bool(v) => Value::Bool(*v),
        Variant::Float32(v) => Value::Number(*v as f64),
        Variant::Float64(v) => Value::Number(*v),
        Variant::Int32(v) => Value::Number(*v as f64),
        Variant::Int64(v) => Value::Number(*v as f64),
        Variant::String(v) => Value::String(v.clone()),
        Variant::ContentId(v) => Value::String(v.as_str().into()),
        Variant::Content(v) => match v.value() {
            rt::ContentType::None => Value::String(String::new()),
            rt::ContentType::Uri(uri) => Value::String(uri.clone()),
            _ => return None,
        },
        Variant::Vector2(v) => Value::Vector2(Vec2::new(v.x, v.y)),
        Variant::Vector2int16(v) => Value::Vector2(Vec2::new(v.x.into(), v.y.into())),
        Variant::Vector3(v) => Value::Vector3(vec3(v)),
        Variant::Vector3int16(v) => Value::Vector3(Vec3::new(v.x.into(), v.y.into(), v.z.into())),
        Variant::CFrame(v) => Value::CFrame(affine(v)),
        Variant::OptionalCFrame(v) => v.as_ref().map_or(Value::Nil, |c| Value::CFrame(affine(c))),
        Variant::Color3(v) => Value::Color3(color3(*v)),
        Variant::Color3uint8(v) => Value::Color3(color3((*v).into())),
        Variant::BrickColor(v) => Value::Color3(color3(v.to_color3uint8().into())),
        Variant::UDim(v) => Value::UDim(udim(v)),
        Variant::UDim2(v) => Value::UDim2(UDim2 {
            x: udim(&v.x),
            y: udim(&v.y),
        }),
        Variant::NumberRange(v) => Value::NumberRange(v.min, v.max),
        Variant::NumberSequence(v) => {
            let key = |k: &rt::NumberSequenceKeypoint| NumberKey {
                time: k.time,
                value: k.value,
                envelope: k.envelope,
            };
            Value::NumberSequence(v.keypoints.iter().map(key).collect())
        }
        Variant::ColorSequence(v) => {
            let key = |k: &rt::ColorSequenceKeypoint| ColorKey {
                time: k.time,
                color: color3(k.color),
            };
            Value::ColorSequence(v.keypoints.iter().map(key).collect())
        }
        Variant::Enum(v) => Value::Enum(enum_by_value(enum_type?, v.to_u32())?),
        Variant::EnumItem(v) => Value::Enum(enum_by_value(&v.ty, v.value)?),
        // `Value` has no Rect and Font; this text form is also used by `script` and `gui`.
        Variant::Rect(r) => Value::String(format!(
            "{}, {}, {}, {}",
            r.min.x, r.min.y, r.max.x, r.max.y
        )),
        Variant::Font(f) => {
            let italic = if f.style == rt::FontStyle::Italic {
                ", Italic"
            } else {
                ""
            };
            Value::String(format!("{}, {:?}{italic}", f.family, f.weight))
        }
        _ => return None,
    })
}

/// An attribute value. The library reads text attributes as `BinaryString`.
pub fn from_attribute(v: &Variant) -> Option<Value> {
    match v {
        Variant::BinaryString(b) => {
            let bytes: &[u8] = b.as_ref();
            Some(Value::String(String::from_utf8_lossy(bytes).into_owned()))
        }
        _ => from_variant(v, None),
    }
}

/// The natural form of a value, and also the only form attributes accept.
pub fn to_attribute(v: &Value) -> Option<Variant> {
    Some(match v {
        Value::Nil | Value::Ref(_) => return None,
        Value::Bool(v) => Variant::Bool(*v),
        Value::Number(v) => Variant::Float64(*v),
        Value::String(v) => Variant::String(v.clone()),
        Value::Vector2(v) => Variant::Vector2(rt::Vector2::new(v.x, v.y)),
        Value::Vector3(v) => Variant::Vector3(vector3(*v)),
        Value::CFrame(v) => Variant::CFrame(cframe(v)),
        Value::Color3(v) => Variant::Color3(to_color3(*v)),
        Value::UDim(v) => Variant::UDim(to_udim(v)),
        Value::UDim2(v) => Variant::UDim2(rt::UDim2::new(to_udim(&v.x), to_udim(&v.y))),
        Value::NumberRange(a, b) => Variant::NumberRange(rt::NumberRange::new(*a, *b)),
        Value::NumberSequence(keys) => {
            let key = |k: &NumberKey| rt::NumberSequenceKeypoint::new(k.time, k.value, k.envelope);
            Variant::NumberSequence(rt::NumberSequence {
                keypoints: keys.iter().map(key).collect(),
            })
        }
        Value::ColorSequence(keys) => {
            let key = |k: &ColorKey| rt::ColorSequenceKeypoint::new(k.time, to_color3(k.color));
            Variant::ColorSequence(rt::ColorSequence {
                keypoints: keys.iter().map(key).collect(),
            })
        }
        Value::Enum(v) => Variant::EnumItem(rt::EnumItem {
            ty: v.ty.clone(),
            value: v.value,
        }),
    })
}

/// The value for a property Roblox stores; `None` when the property or its type cannot be saved.
pub fn to_property(
    class: &str,
    p: &'static Property,
    v: &Value,
    refer: impl Fn(Id) -> rt::Ref,
) -> Option<Variant> {
    use VariantType as T;
    let PropertyKind::Canonical { serialization } = &p.kind else {
        return None;
    };
    let ty = match serialization {
        PropertySerialization::Serializes | PropertySerialization::Migrate(_) => p.data_type.ty(),
        PropertySerialization::SerializesAs(name) => owners(class)
            .find_map(|c| c.properties.get(name))
            .map_or(p.data_type.ty(), |s| s.data_type.ty()),
        _ => return None,
    };
    Some(match (v, ty) {
        (Value::Number(n), T::Float32) => Variant::Float32(*n as f32),
        (Value::Number(n), T::Float64) => Variant::Float64(*n),
        (Value::Number(n), T::Int32) => Variant::Int32(n.round() as i32),
        (Value::Number(n), T::Int64) => Variant::Int64(n.round() as i64),
        (Value::String(s), T::ContentId) => Variant::ContentId(s.as_str().into()),
        (Value::String(s), T::Content) if s.is_empty() => Variant::Content(rt::Content::none()),
        (Value::String(s), T::Content) => Variant::Content(s.as_str().into()),
        (Value::Color3(c), T::Color3uint8) => {
            Variant::Color3uint8(rt::Color3uint8::from(to_color3(*c)))
        }
        (Value::Color3(c), T::BrickColor) => Variant::BrickColor(nearest_brick(*c)),
        (Value::String(s), T::Rect) => {
            let n: Vec<f32> = s.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            let [a, b, c, d] = n[..] else { return None };
            Variant::Rect(rt::Rect::new(
                rt::Vector2::new(a, b),
                rt::Vector2::new(c, d),
            ))
        }
        (Value::String(s), T::Font) => Variant::Font(font(s)),
        (Value::CFrame(c), T::OptionalCFrame) => Variant::OptionalCFrame(Some(cframe(c))),
        (Value::Ref(id), T::Ref) => Variant::Ref(id.map_or(rt::Ref::none(), refer)),
        (Value::Enum(e), T::Enum) => {
            // An enum of the wrong kind would silently change meaning because the file stores only
            // its number.
            if !matches!(p.data_type, DataType::Enum(ty) if ty == e.ty) {
                return None;
            }
            Variant::Enum(rt::Enum::from_u32(e.value))
        }
        _ => to_attribute(v).filter(|v| v.ty() == ty)?,
    })
}

/// The text "family, weight, Italic".
fn font(text: &str) -> rt::Font {
    let mut parts = text.split(',').map(str::trim);
    let family = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    let weight = (1..=9)
        .filter_map(|n| rt::FontWeight::from_u16(n * 100))
        .find(|w| rest.contains(&format!("{w:?}").as_str()));
    let style = if rest.contains(&"Italic") {
        rt::FontStyle::Italic
    } else {
        rt::FontStyle::Normal
    };
    rt::Font::new(family, weight.unwrap_or_default(), style)
}

fn nearest_brick(c: Color3) -> rt::BrickColor {
    let far = |b: &rt::BrickColor| {
        let o = color3(b.to_color3uint8().into());
        let d = Vec3::new(o.r - c.r, o.g - c.g, o.b - c.b);
        d.length_squared()
    };
    (1..=1032)
        .filter_map(rt::BrickColor::from_number)
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(rt::BrickColor::MediumStoneGrey)
}
