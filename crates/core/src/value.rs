use glam::{Affine3A, Vec2, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color3 {
    /// sRGB 0..1, like Color3 in Roblox. Convert to linear only when filling `FrameScene`.
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Color3 {
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0);
    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }
    pub fn linear(self) -> Vec3 {
        let f = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        Vec3::new(f(self.r), f(self.g), f(self.b))
    }
    pub fn lerp(self, to: Self, k: f32) -> Self {
        Self::new(
            self.r + (to.r - self.r) * k,
            self.g + (to.g - self.g) * k,
            self.b + (to.b - self.b) * k,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UDim {
    pub scale: f32,
    pub offset: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UDim2 {
    pub x: UDim,
    pub y: UDim,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumItem {
    pub ty: String,
    pub name: String,
    pub value: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberKey {
    pub time: f32,
    pub value: f32,
    pub envelope: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorKey {
    pub time: f32,
    pub color: Color3,
}

/// A property value. `Vector3` and `CFrame` are based on glam so they can be computed with
/// directly.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Number(f64),
    String(String),
    Vector2(Vec2),
    Vector3(Vec3),
    CFrame(Affine3A),
    Color3(Color3),
    UDim(UDim),
    UDim2(UDim2),
    NumberRange(f32, f32),
    NumberSequence(Vec<NumberKey>),
    ColorSequence(Vec<ColorKey>),
    Enum(EnumItem),
    /// A reference to another instance, for example `Part0` or `Attachment1`.
    Ref(Option<Id>),
}

pub fn sample_numbers(keys: &[NumberKey], t: f32) -> f32 {
    sample(
        keys,
        t,
        |k| k.time,
        |a, b, k| a.value + (b.value - a.value) * k,
    )
    .unwrap_or(0.0)
}

pub fn sample_colors(keys: &[ColorKey], t: f32) -> Color3 {
    sample(keys, t, |k| k.time, |a, b, k| a.color.lerp(b.color, k)).unwrap_or(Color3::WHITE)
}

fn sample<K, V>(
    keys: &[K],
    t: f32,
    time: impl Fn(&K) -> f32,
    mix: impl Fn(&K, &K, f32) -> V,
) -> Option<V> {
    let (first, last) = (keys.first()?, keys.last()?);
    if t <= time(first) {
        return Some(mix(first, first, 0.0));
    }
    for pair in keys.windows(2) {
        let (a, b) = (time(&pair[0]), time(&pair[1]));
        if t < b {
            return Some(mix(&pair[0], &pair[1], (t - a) / (b - a).max(1e-6)));
        }
    }
    Some(mix(last, last, 0.0))
}
