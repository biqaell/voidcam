//! Glyphs in atlas pages. During one `layout` a page is referred to by a fixed name; at the end,
//! pages that grew are published under a new key because the content behind a key must never
//! change.

use crate::canvas::{Pixels, image};
use crate::fonts::{Face, Fonts};
use panggung_core::glam::Vec2;
use panggung_core::{AssetKey, Assets, UiQuad};
use std::collections::HashMap;
use std::sync::Arc;

const PAGE: u32 = 512;
/// The largest em size that is rasterized; above it glyphs are scaled up.
const MAX_EM: f32 = 400.0;
/// Pages unused for this long are dropped.
const KEEP: u64 = 300;
const SLANT: f32 = 0.2;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    face: Face,
    index: u16,
    /// Em size in tenths of a pixel.
    em: u16,
    /// Stroke thickness in quarter pixels.
    stroke: u16,
}

#[derive(Clone)]
struct Glyph {
    page: AssetKey,
    /// In page pixels.
    at: Vec2,
    size: Vec2,
    /// Top-left corner relative to the pen position on the baseline.
    offset: Vec2,
    side: f32,
}

struct Page {
    side: u32,
    alpha: Vec<u8>,
    cursor: (u32, u32),
    row: u32,
    published: Option<AssetKey>,
    dirty: bool,
    used: u64,
}

#[derive(Default)]
pub struct Atlas {
    glyphs: HashMap<Key, Option<Glyph>>,
    pages: HashMap<AssetKey, Page>,
    open: Option<AssetKey>,
    clock: u64,
    next: u64,
}

impl Atlas {
    pub fn page(&self, name: &str) -> Option<Pixels<'_>> {
        self.pages
            .get(name)
            .map(|p| Pixels::Alpha(&p.alpha, p.side))
    }

    /// The rectangle for one glyph with the pen at `pen`; the caller fills in its color. `None` for
    /// a space. `sharp` rasterizes at exactly its size; without it the nearest rounded size is
    /// scaled, so that slowly growing text does not fill a new atlas in every frame.
    pub fn quad(
        &mut self,
        fonts: &Fonts,
        letter: &crate::text::Glyph,
        stroke: f32,
        pen: Vec2,
        sharp: bool,
    ) -> Option<UiQuad> {
        let em = letter.em;
        let steps = if sharp { 8.0 } else { 1.0 };
        let raster = ((em * steps).round() / steps).clamp(1.0, MAX_EM);
        let scale = if sharp && (1.0..=MAX_EM).contains(&em) {
            1.0
        } else {
            em / raster
        };
        let key = Key {
            face: letter.face,
            index: letter.index,
            em: (raster * 8.0) as u16,
            stroke: (stroke / scale * 4.0).round().clamp(0.0, 400.0) as u16,
        };
        if !self.glyphs.contains_key(&key) {
            let glyph = self.add(fonts, key);
            self.glyphs.insert(key, glyph);
        }
        let g = self.glyphs[&key].clone()?;
        if let Some(page) = self.pages.get_mut(&g.page) {
            page.used = self.clock;
        }
        let (at, size) = (g.at / g.side, g.size / g.side);
        Some(UiQuad {
            position: pen + g.offset * scale,
            size: g.size * scale,
            rotation: 0.0,
            color: panggung_core::glam::Vec4::ONE,
            corner_radius: 0.0,
            texture: Some(g.page),
            uv: at.extend(size.x).extend(size.y),
        })
    }

    fn add(&mut self, fonts: &Fonts, key: Key) -> Option<Glyph> {
        let font = fonts.get(key.face.font);
        let em = key.em as f32 / 8.0;
        let (m, mut bits) = font.rasterize_indexed(key.index, em);
        if m.width == 0 || m.height == 0 {
            return None;
        }
        let (mut w, h) = (m.width, m.height);
        let mut left = m.xmin as f32;
        if key.face.slant {
            let (wide, slanted) = slant(&bits, w, h);
            (w, bits) = (wide, slanted);
            left += SLANT * m.ymin as f32;
        }
        let bold = if key.face.bold { em / 30.0 } else { 0.0 };
        let radius = key.stroke as f32 / 4.0 + bold;
        // One empty pixel all around so edges stay smooth when shifted or rotated.
        let pad = radius.ceil() as usize + 1;
        let (gw, gh) = (w + pad * 2, h + pad * 2);
        let mut padded = vec![0u8; gw * gh];
        for (y, row) in bits.chunks_exact(w).enumerate() {
            padded[(y + pad) * gw + pad..][..w].copy_from_slice(row);
        }
        if radius > 0.0 {
            padded = thicken(&padded, gw, gh, radius);
        }
        let (page, at) = self.place(gw as u32, gh as u32);
        let p = self.pages.get_mut(&page)?;
        for (y, row) in padded.chunks_exact(gw).enumerate() {
            let from = (at.1 as usize + y) * p.side as usize + at.0 as usize;
            p.alpha[from..from + gw].copy_from_slice(row);
        }
        p.dirty = true;
        Some(Glyph {
            side: p.side as f32,
            page,
            at: Vec2::new(at.0 as f32, at.1 as f32),
            size: Vec2::new(gw as f32, gh as f32),
            offset: Vec2::new(left, -(m.ymin as f32) - h as f32) - pad as f32,
        })
    }

    /// Make room; a giant glyph gets a page of its own.
    fn place(&mut self, w: u32, h: u32) -> (AssetKey, (u32, u32)) {
        if let Some(name) = &self.open
            && let Some(p) = self.pages.get_mut(name)
        {
            if p.cursor.0 + w > p.side {
                p.cursor = (0, p.cursor.1 + p.row + 1);
                p.row = 0;
            }
            if p.cursor.0 + w <= p.side && p.cursor.1 + h <= p.side {
                let at = p.cursor;
                p.cursor.0 += w + 1;
                p.row = p.row.max(h);
                return (name.clone(), at);
            }
        }
        let side = w.max(h).next_power_of_two().max(PAGE);
        let name: AssetKey = format!("gui:atlas:{}", self.next).into();
        self.next += 1;
        let page = Page {
            side,
            alpha: vec![0; (side * side) as usize],
            cursor: (w + 1, 0),
            row: h,
            published: None,
            dirty: true,
            used: self.clock,
        };
        self.pages.insert(name.clone(), page);
        self.open = Some(name.clone());
        (name, (0, 0))
    }

    /// Publish the pages that changed, drop the old ones, and replace the fixed names in `quads`
    /// with their keys.
    pub fn publish(&mut self, assets: &mut Assets, quads: &mut [UiQuad]) {
        self.clock += 1;
        let clock = self.clock;
        self.pages.retain(|_, p| {
            let keep = p.used + KEEP >= clock;
            if !keep && let Some(old) = &p.published {
                assets.images.remove(old);
            }
            keep
        });
        let pages = &self.pages;
        self.glyphs
            .retain(|_, g| g.as_ref().is_none_or(|g| pages.contains_key(&g.page)));
        for (name, p) in &mut self.pages {
            if !std::mem::take(&mut p.dirty) {
                continue;
            }
            if let Some(old) = p.published.take() {
                assets.images.remove(&old);
            }
            let key: AssetKey = format!("{name}:v{clock}").into();
            let rgba = p.alpha.iter().flat_map(|a| [255, 255, 255, *a]).collect();
            assets
                .images
                .insert(key.clone(), Arc::new(image(p.side, p.side, rgba)));
            p.published = Some(key);
        }
        for q in quads {
            if let Some(t) = &mut q.texture
                && let Some(p) = self.pages.get(t)
                && let Some(key) = &p.published
            {
                *t = key.clone();
            }
        }
    }
}

/// Slant to the right; the bottom row stays in place.
fn slant(bits: &[u8], w: usize, h: usize) -> (usize, Vec<u8>) {
    let wide = w + (SLANT * h as f32).ceil() as usize + 1;
    let mut out = vec![0u8; wide * h];
    for (y, row) in bits.chunks_exact(w).enumerate() {
        let shift = SLANT * (h - 1 - y) as f32;
        let (whole, part) = (shift as usize, shift.fract());
        for (x, v) in row.iter().enumerate() {
            let at = y * wide + x + whole;
            out[at] = out[at].saturating_add((*v as f32 * (1.0 - part)) as u8);
            out[at + 1] = out[at + 1].saturating_add((*v as f32 * part) as u8);
        }
    }
    (wide, out)
}

/// Thicken the shape by `radius` pixels in every direction (Felzenszwalb distance transform).
fn thicken(bits: &[u8], w: usize, h: usize, radius: f32) -> Vec<u8> {
    let mut grid: Vec<f32> = bits
        .iter()
        .map(|v| match *v as f32 / 255.0 {
            a if a <= 0.0 => 1e12,
            a => (0.5 - a).max(0.0).powi(2),
        })
        .collect();
    let mut line = vec![0.0; w.max(h)];
    for x in 0..w {
        for y in 0..h {
            line[y] = grid[y * w + x];
        }
        for (y, d) in distance(&line[..h]).into_iter().enumerate() {
            grid[y * w + x] = d;
        }
    }
    for row in grid.chunks_exact_mut(w) {
        let d = distance(row);
        row.copy_from_slice(&d);
    }
    grid.iter()
        .zip(bits)
        .map(|(d, own)| {
            let a = (radius - d.sqrt() + 0.5).clamp(0.0, 1.0);
            ((a * 255.0 + 0.5) as u8).max(*own)
        })
        .collect()
}

/// Lower envelope of parabolas: one-dimensional squared distance.
fn distance(f: &[f32]) -> Vec<f32> {
    let n = f.len();
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f64; n + 1];
    let mut k = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    let cross = |q: usize, p: usize| {
        let (a, b) = (f[q] as f64 + (q * q) as f64, f[p] as f64 + (p * p) as f64);
        (a - b) / (2.0 * (q as f64 - p as f64))
    };
    for q in 1..n {
        let mut s = cross(q, v[k]);
        while s <= z[k] {
            k -= 1;
            s = cross(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    (0..n)
        .map(|q| {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            let d = q as f32 - v[k] as f32;
            d * d + f[v[k]]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thicken_grows_a_dot_into_a_disc() {
        let (w, h) = (21, 21);
        let mut bits = vec![0u8; w * h];
        bits[10 * w + 10] = 255;
        let out = thicken(&bits, w, h, 5.0);
        let at = |x: usize, y: usize| out[y * w + x];
        assert_eq!((at(10, 10), at(14, 10), at(10, 6)), (255, 255, 255));
        assert_eq!((at(17, 10), at(15, 15), at(0, 0)), (0, 0, 0));
        let area = out.iter().map(|v| *v as f32 / 255.0).sum::<f32>();
        assert!((area - std::f32::consts::PI * 25.0).abs() < 8.0, "{area}");
    }

    #[test]
    fn slant_keeps_ink_and_bottom_row() {
        let bits = vec![200u8; 4 * 10];
        let (w, out) = slant(&bits, 4, 10);
        assert_eq!(&out[9 * w..9 * w + 4], &[200; 4]);
        assert_eq!(out[0], 0);
        let sum = |v: &[u8]| v.iter().map(|v| *v as i32).sum::<i32>();
        assert!((sum(&out) - sum(&bits)).abs() < 100);
    }

    #[test]
    fn places_do_not_overlap_and_open_new_pages() {
        let mut a = Atlas::default();
        let mut seen: Vec<(AssetKey, u32, u32, u32, u32)> = vec![];
        for i in 0..200u32 {
            let (w, h) = (20 + i % 37, 30 + i % 23);
            let (page, (x, y)) = a.place(w, h);
            assert!(x + w <= a.pages[&page].side && y + h <= a.pages[&page].side);
            for (p, x2, y2, w2, h2) in &seen {
                let apart = x + w <= *x2 || x2 + w2 <= x || y + h <= *y2 || y2 + h2 <= y;
                assert!(*p != page || apart);
            }
            seen.push((page, x, y, w, h));
        }
        assert!(a.pages.len() > 1);
        let (page, _) = a.place(900, 10);
        assert_eq!(a.pages[&page].side, 1024);
    }
}
