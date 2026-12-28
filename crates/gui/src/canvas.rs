//! A small software canvas. `UiQuad` only knows color, texture, and a single corner radius;
//! everything else (gradients, strokes, CanvasGroup, slanted clips) is baked into images here. The
//! formulas follow `ui.wgsl` in the render crate: blending happens in gamma space.

use panggung_core::glam::{Vec2, Vec3};
use panggung_core::{ColorKey, ImageData, NumberKey, UiQuad, sample_colors, sample_numbers};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    pub const EMPTY: Self = Self {
        min: Vec2::ZERO,
        max: Vec2::ZERO,
    };
    pub fn new(min: Vec2, size: Vec2) -> Self {
        Self {
            min,
            max: min + size,
        }
    }
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }
    pub fn grow(&self, by: f32) -> Self {
        Self {
            min: self.min - by,
            max: self.max + by,
        }
    }
    pub fn intersect(&self, o: &Self) -> Self {
        let min = self.min.max(o.min);
        Self {
            min,
            max: self.max.min(o.max).max(min),
        }
    }
    pub fn union(&self, o: &Self) -> Self {
        Self {
            min: self.min.min(o.min),
            max: self.max.max(o.max),
        }
    }
    pub fn contains(&self, o: &Self) -> bool {
        self.min.cmple(o.min).all() && self.max.cmpge(o.max).all()
    }
    pub fn is_empty(&self) -> bool {
        !(self.max.x > self.min.x && self.max.y > self.min.y)
    }
    pub fn round_out(&self) -> Self {
        Self {
            min: self.min.floor(),
            max: self.max.ceil(),
        }
    }
    pub fn round(&self) -> Self {
        Self {
            min: self.min.round(),
            max: self.max.round(),
        }
    }
}

/// A rounded rectangle; radii in the order top left, top right, bottom left, bottom right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radii: [f32; 4],
}

impl Shape {
    fn cover(&self, p: Vec2) -> f32 {
        let c = self.rect.center();
        let half = self.rect.size() * 0.5;
        let r = self.radii[usize::from(p.x > c.x) + 2 * usize::from(p.y > c.y)];
        box_cover(p - c, half, r.clamp(0.0, half.min_element().max(0.0)))
    }
}

fn box_cover(local: Vec2, half: Vec2, radius: f32) -> f32 {
    let q = local.abs() - half + radius;
    let d = q.max(Vec2::ZERO).length() + q.max_element().min(0.0) - radius;
    (0.5 - d).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spread {
    Linear,
    Radial,
    Elliptical,
    Conical,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edge {
    Clamp,
    Repeat,
    Mirror,
}

/// A `UIGradient` on a rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub color: Vec<ColorKey>,
    pub alpha: Vec<NumberKey>,
    /// Radians, clockwise.
    pub angle: f32,
    /// A fraction of the rectangle size.
    pub offset: Vec2,
    pub scale: f32,
    pub spread: Spread,
    pub edge: Edge,
}

impl Gradient {
    /// The position on the gradient for point `p` inside the rectangle.
    pub fn at(&self, p: Vec2, rect: &Rect) -> f32 {
        let size = rect.size().max(Vec2::splat(1e-3));
        let v = p - rect.center() - self.offset * size;
        let (s, c) = self.angle.sin_cos();
        let turned = Vec2::new(v.x * c + v.y * s, v.y * c - v.x * s);
        let t = match self.spread {
            Spread::Linear => {
                turned.x / ((size.x * c).abs() + (size.y * s).abs()) / self.scale + 0.5
            }
            Spread::Radial => turned.length() / (size.min_element() * 0.5) / self.scale,
            Spread::Elliptical => (turned / (size * 0.5)).length() / self.scale,
            Spread::Conical => (turned.y.atan2(turned.x) / TAU).rem_euclid(1.0),
        };
        match self.edge {
            Edge::Clamp => t.clamp(0.0, 1.0),
            Edge::Repeat => t.rem_euclid(1.0),
            Edge::Mirror => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
        }
    }

    /// sRGB color and alpha.
    pub fn color(&self, t: f32) -> (Vec3, f32) {
        let c = sample_colors(&self.color, t);
        let a = 1.0 - sample_numbers(&self.alpha, t);
        (Vec3::new(c.r, c.g, c.b), a.clamp(0.0, 1.0))
    }

    /// Vertical or horizontal, so one row of texels is enough.
    pub fn straight(&self) -> bool {
        let quarter = self.angle / FRAC_PI_2;
        self.spread == Spread::Linear && (quarter - quarter.round()).abs() < 1e-4
    }

    /// A small image of this gradient to stretch over the rectangle: (image, uv). The result
    /// follows its rectangle, so rounded corners and rotation are still handled by the shader.
    pub fn ramp(&self, size: Vec2) -> (ImageData, Vec2, Vec2) {
        let even = (self.angle / FRAC_PI_2).round() as i64 % 2 == 0;
        let (w, h) = match (self.straight(), even) {
            (true, true) => (1024, 1),
            (true, false) => (1, 1024),
            _ => {
                let s = size.ceil().clamp(Vec2::splat(2.0), Vec2::splat(512.0));
                (s.x as u32, s.y as u32)
            }
        };
        let texels = Vec2::new(w as f32, h as f32);
        // The centers of the first and last texel lie exactly on the edges, so it does not wrap to
        // the opposite side.
        let last = (texels - 1.0).max(Vec2::ONE);
        let rect = Rect::new(Vec2::ZERO, size);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut k = Vec2::new(x as f32, y as f32) / last;
                if w == 1 {
                    k.x = 0.5;
                }
                if h == 1 {
                    k.y = 0.5;
                }
                let (c, a) = self.color(self.at(k * size, &rect));
                rgba.extend([byte(c.x), byte(c.y), byte(c.z), byte(a)]);
            }
        }
        let uv = Vec2::splat(0.5) / texels;
        (image(w, h, rgba), uv, 1.0 - uv * 2.0)
    }
}

pub fn image(width: u32, height: u32, rgba: Vec<u8>) -> ImageData {
    ImageData {
        width,
        height,
        rgba,
        srgb: true,
    }
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

pub fn encode(c: Vec3) -> Vec3 {
    c.to_array()
        .map(|c| {
            if c <= 0.0031308 {
                c.max(0.0) * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        })
        .into()
}

/// A pixel source for `UiQuad::texture`.
#[derive(Clone, Copy)]
pub enum Pixels<'a> {
    Image(&'a ImageData),
    /// A glyph atlas page: white, alpha only, square.
    Alpha(&'a [u8], u32),
}

impl Pixels<'_> {
    fn size(&self) -> Vec2 {
        match self {
            Self::Image(i) => Vec2::new(i.width as f32, i.height as f32),
            Self::Alpha(_, s) => Vec2::splat(*s as f32),
        }
    }
    fn texel(&self, x: i64, y: i64) -> [f32; 4] {
        match self {
            Self::Image(i) => {
                let at = |v: i64, n: u32| v.rem_euclid(n.max(1) as i64) as usize;
                let from = (at(y, i.height) * i.width as usize + at(x, i.width)) * 4;
                i.rgba.get(from..from + 4).map_or([0.0; 4], |p| {
                    [p[0], p[1], p[2], p[3]].map(|v| v as f32 / 255.0)
                })
            }
            Self::Alpha(a, s) => {
                let at = |v: i64| v.rem_euclid(*s as i64) as usize;
                let v = a[at(y) * *s as usize + at(x)] as f32 / 255.0;
                [1.0, 1.0, 1.0, v]
            }
        }
    }
    /// Bilinear with colors weighted by alpha, so edges do not darken.
    fn sample(&self, uv: Vec2) -> [f32; 4] {
        let p = uv * self.size() - 0.5;
        let base = p.floor();
        let k = p - base;
        let (x, y) = (base.x as i64, base.y as i64);
        let mut out = [0.0; 4];
        for (dx, dy, w) in [
            (0, 0, (1.0 - k.x) * (1.0 - k.y)),
            (1, 0, k.x * (1.0 - k.y)),
            (0, 1, (1.0 - k.x) * k.y),
            (1, 1, k.x * k.y),
        ] {
            if w > 0.0 {
                add(&mut out, self.texel(x + dx, y + dy), w);
            }
        }
        out
    }
}

/// Add a straight-alpha color to a premultiplied-alpha sum.
fn add(out: &mut [f32; 4], c: [f32; 4], w: f32) {
    for i in 0..3 {
        out[i] += c[i] * c[3] * w;
    }
    out[3] += c[3] * w;
}

#[derive(Debug, Clone)]
pub struct Bake {
    pub quads: Vec<UiQuad>,
    /// Integers.
    pub region: Rect,
    pub gradient: Option<(Gradient, Rect)>,
    pub shape: Option<Shape>,
    pub hole: Option<Shape>,
}

impl Bake {
    /// The same text for the same content wherever it is, so an element that only moves reuses its
    /// image.
    pub fn fingerprint(&self) -> String {
        use std::fmt::Write;
        let o = self.region.min;
        let mut out = String::new();
        let n = |v: f32| (v * 256.0).round() as i64;
        let rect = |out: &mut String, r: &Rect| {
            let (a, b) = (r.min - o, r.max - o);
            let _ = write!(out, "[{} {} {} {}]", n(a.x), n(a.y), n(b.x), n(b.y));
        };
        rect(&mut out, &self.region);
        for q in &self.quads {
            rect(&mut out, &Rect::new(q.position, q.size));
            let _ = write!(
                out,
                "{} {} {:?} {} {:?};",
                q.rotation, q.color, q.corner_radius, q.uv, q.texture
            );
        }
        if let Some((g, r)) = &self.gradient {
            rect(&mut out, r);
            let _ = write!(out, "{g:?}");
        }
        for s in [&self.shape, &self.hole] {
            out.push('|');
            if let Some(s) = s {
                rect(&mut out, &s.rect);
                let _ = write!(out, "{:?}", s.radii.map(n));
            }
        }
        out
    }

    pub fn run<'a>(&self, find: impl Fn(&str) -> Option<Pixels<'a>>) -> ImageData {
        let size = self.region.size();
        let (w, h) = (size.x.max(1.0) as usize, size.y.max(1.0) as usize);
        let mut px = vec![[0.0f32; 4]; w * h];
        for q in &self.quads {
            let texture = q.texture.as_deref().map(&find);
            if matches!(texture, Some(None)) {
                continue;
            }
            self.draw(&mut px, w, h, q, texture.flatten());
        }
        let mut rgba = vec![0u8; w * h * 4];
        for (i, (p, out)) in px.iter().zip(rgba.as_chunks_mut::<4>().0).enumerate() {
            if p[3] <= 0.0 {
                continue;
            }
            let at = self.region.min + Vec2::new((i % w) as f32, (i / w) as f32) + 0.5;
            let mut c = Vec3::new(p[0], p[1], p[2]) / p[3];
            let mut a = p[3];
            if let Some((g, rect)) = &self.gradient {
                let (tint, fade) = g.color(g.at(at, rect));
                c *= tint;
                a *= fade;
            }
            if let Some(s) = &self.shape {
                a *= s.cover(at);
            }
            if let Some(s) = &self.hole {
                a *= 1.0 - s.cover(at);
            }
            *out = [byte(c.x), byte(c.y), byte(c.z), byte(a)];
        }
        spread_color(&mut rgba, w, h);
        image(w as u32, h as u32, rgba)
    }

    fn draw(&self, px: &mut [[f32; 4]], w: usize, h: usize, q: &UiQuad, tex: Option<Pixels>) {
        let half = q.size * 0.5;
        let center = q.position + half - self.region.min;
        let (s, c) = q.rotation.sin_cos();
        let smooth = q.rotation != 0.0 || q.corner_radius > 0.0;
        let bounds = bounds(q);
        let lo = (bounds.min - self.region.min).floor().max(Vec2::ZERO);
        let hi = (bounds.max - self.region.min)
            .ceil()
            .min(Vec2::new(w as f32, h as f32));
        let tint = encode(q.color.truncate());
        let radius = q.corner_radius.clamp(0.0, half.min_element().max(0.0));
        let (uv0, uvs) = (Vec2::new(q.uv.x, q.uv.y), Vec2::new(q.uv.z, q.uv.w));
        let (ua, ub) = (uv0.min(uv0 + uvs), uv0.max(uv0 + uvs));
        // Texels per pixel; a downscaled image is averaged so it does not flicker.
        let step = tex.map_or(Vec2::ZERO, |t| {
            uvs.abs() * t.size() / q.size.max(Vec2::splat(1e-3))
        });
        let taps = |v: f32| (v - 0.25).ceil().clamp(1.0, 8.0) as i32;
        let (nx, ny) = (taps(step.x), taps(step.y));
        for y in lo.y as usize..hi.y.max(0.0) as usize {
            for x in lo.x as usize..hi.x.max(0.0) as usize {
                let d = Vec2::new(x as f32, y as f32) + 0.5 - center;
                let local = Vec2::new(d.x * c + d.y * s, d.y * c - d.x * s);
                let cover = if smooth {
                    box_cover(local, half, radius)
                } else {
                    let inside = local.cmpge(-half).all() && local.cmplt(half).all();
                    f32::from(u8::from(inside))
                };
                if cover <= 0.0 {
                    continue;
                }
                let mut texel = [1.0; 4];
                if let Some(t) = tex {
                    texel = [0.0; 4];
                    for i in 0..nx * ny {
                        let sub = Vec2::new((i % nx) as f32 + 0.5, (i / nx) as f32 + 0.5)
                            / Vec2::new(nx as f32, ny as f32)
                            - 0.5;
                        let k = (local + sub) / q.size + 0.5;
                        let one = t.sample((uv0 + k * uvs).clamp(ua, ub));
                        for j in 0..4 {
                            texel[j] += one[j] / (nx * ny) as f32;
                        }
                    }
                }
                let fade = q.color.w.clamp(0.0, 1.0) * cover;
                let a = texel[3] * fade;
                let p = &mut px[y * w + x];
                for i in 0..3 {
                    p[i] = texel[i] * tint[i].min(1.0) * fade + p[i] * (1.0 - a);
                }
                p[3] = a + p[3] * (1.0 - a);
            }
        }
    }
}

/// The smallest axis-aligned rectangle that holds a quad and its smooth edges.
pub fn bounds(q: &UiQuad) -> Rect {
    let half = q.size * 0.5;
    let center = q.position + half;
    if q.rotation == 0.0 {
        return Rect::new(q.position, q.size);
    }
    let (s, c) = (q.rotation.sin().abs(), q.rotation.cos().abs());
    let r = Vec2::new(half.x * c + half.y * s, half.x * s + half.y * c) + 1.0;
    Rect {
        min: center - r,
        max: center + r,
    }
}

/// Give empty pixels the color of their neighbors; without this a rotated image gets dark edges.
fn spread_color(rgba: &mut [u8], w: usize, h: usize) {
    let source = rgba.to_vec();
    for (i, out) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if out[3] != 0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let (mut sum, mut n) = ([0u32; 3], 0);
        for yy in y.saturating_sub(1)..(y + 2).min(h) {
            for xx in x.saturating_sub(1)..(x + 2).min(w) {
                let p = &source[(yy * w + xx) * 4..][..4];
                if p[3] != 0 {
                    n += 1;
                    for (s, c) in sum.iter_mut().zip(p) {
                        *s += *c as u32;
                    }
                }
            }
        }
        for (o, s) in out.iter_mut().zip(sum) {
            *o = s.checked_div(n).unwrap_or(0) as u8;
        }
    }
}
