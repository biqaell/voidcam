//! ImageLabel and ImageButton: ScaleType, sprite regions, rounded corners, and gradients.

use crate::canvas::{Bake, Rect, Shape};
use crate::paint::{Painter, Place, solid, tint};
use crate::tree::{Node, finite, resolve, udim2, vec2};
use panggung_core::glam::{Vec2, Vec4};
use panggung_core::{Color3, Dom, Id, UDim, UDim2, UiQuad, Value};

impl Painter<'_> {
    pub(crate) fn picture(&mut self, node: &Node, place: Place, out: &mut Vec<UiQuad>) {
        let (dom, id) = (self.dom, node.id);
        let alpha = self.fade(id, "ImageTransparency", 0.0);
        let name = dom.text(id, "Image");
        if alpha <= 0.0 || name.is_empty() || node.rect.is_empty() {
            return;
        }
        let Some((key, data)) = self.assets.images.get_key_value(name) else {
            let place = dom.full_name(id);
            self.warn.once(if name.contains("://") {
                format!("Image \"{name}\" is not downloaded ({place}). Save the image and set Image to its file path")
            } else {
                format!("Image \"{name}\" is not in the assets ({place}, property Image)")
            });
            return;
        };
        let texels = Vec2::new(data.width as f32, data.height as f32);
        let key = key.clone();
        if texels.min_element() <= 0.0 {
            return;
        }
        if dom.enum_name(id, "ResampleMode") == "Pixelated" {
            self.warn.once(format!(
                "ResampleMode.Pixelated is not supported yet ({}); the image is smoothed",
                dom.full_name(id)
            ));
        }
        let color = tint(dom.color(id, "ImageColor3", Color3::WHITE), alpha);
        let corner = vec2(dom, id, "ImageRectOffset", Vec2::ZERO);
        let size = vec2(dom, id, "ImageRectSize", Vec2::ZERO);
        let all = Rect::new(Vec2::ZERO, texels);
        let mut source = all;
        if size.cmpgt(Vec2::ZERO).all() {
            source = Rect::new(corner, size).intersect(&all);
            if source.is_empty() {
                return;
            }
        }
        let parts = self.pieces(node, source, texels);
        let quads: Vec<UiQuad> = parts
            .into_iter()
            .filter(|(r, _)| !r.is_empty())
            .map(|(r, from)| UiQuad {
                texture: Some(key.clone()),
                uv: uv(from, texels, r.size()),
                ..solid(r, Vec4::ONE, 0.0)
            })
            .collect();
        let radii = self.radii(node);
        let gradient = self.gradient(id);
        let even = radii.is_none_or(|r| r.iter().all(|v| *v == r[0]));
        if let [one] = quads.as_slice()
            && gradient.is_none()
            && (radii.is_none()
                || (even && one.position == node.rect.min && one.size == node.rect.size()))
        {
            let quad = UiQuad {
                color,
                corner_radius: radii.map_or(0.0, |r| r[0]),
                ..one.clone()
            };
            self.emit([quad], place, out);
            return;
        }
        // Rotated pieces would show gaps at the seams, so they are merged first.
        if gradient.is_none() && radii.is_none() && place.angle == 0.0 {
            self.emit(quads.into_iter().map(|q| UiQuad { color, ..q }), place, out);
            return;
        }
        let bake = Bake {
            quads,
            region: Rect::EMPTY,
            gradient: gradient.map(|g| (g, node.rect)),
            shape: radii.map(|radii| Shape {
                rect: node.rect,
                radii,
            }),
            hole: None,
        };
        let quad = self.bake(bake, node.rect, color, place);
        self.emit(quad, place, out);
    }

    /// Pairs of (rectangle on screen, rectangle in the image) by ScaleType.
    fn pieces(&mut self, node: &Node, source: Rect, texels: Vec2) -> Vec<(Rect, Rect)> {
        let (dom, id, rect) = (self.dom, node.id, node.rect);
        let (size, from) = (rect.size(), source.size());
        match dom.enum_name(id, "ScaleType") {
            "Fit" => {
                let shown = from * (size / from).min_element();
                vec![(Rect::new(rect.min + (size - shown) * 0.5, shown), source)]
            }
            "Crop" => {
                let part = size / (size / from).max_element();
                let min = source.min + (from - part) * 0.5;
                vec![(rect, Rect::new(min, part))]
            }
            "Tile" => {
                let one = UDim {
                    scale: 1.0,
                    offset: 0.0,
                };
                let tile = udim2(dom, id, "TileSize", UDim2 { x: one, y: one });
                let tile = resolve(tile, size, node.scale);
                if tile.min_element() <= 0.0 {
                    return vec![];
                }
                let count = size / tile;
                if from == texels {
                    // The whole image: the renderer's sampler already repeats by itself.
                    return vec![(rect, Rect::new(Vec2::ZERO, count * from))];
                }
                let n = count.ceil();
                if n.x * n.y > 10_000.0 {
                    self.warn.once(format!(
                        "TileSize is too small in {}; the image is not tiled",
                        dom.full_name(id)
                    ));
                    return vec![(rect, source)];
                }
                let mut out = vec![];
                for i in 0..(n.x * n.y) as u32 {
                    let at = Vec2::new((i % n.x as u32) as f32, (i / n.x as u32) as f32);
                    let shown = Rect::new(rect.min + at * tile, tile).intersect(&rect);
                    let part = shown.size() / tile * from;
                    out.push((shown, Rect::new(source.min, part)));
                }
                out
            }
            "Slice" => match slice_center(dom, id) {
                Some(c) => {
                    let k = finite(dom, id, "SliceScale", 1.0).max(0.0) * node.scale;
                    nine(rect, source, c, k)
                }
                None => {
                    self.warn.once(format!(
                        "ScaleType.Slice in {} needs a SliceCenter attribute containing \"x0,y0,x1,y1\"; the image is stretched normally",
                        dom.full_name(id)
                    ));
                    vec![(rect, source)]
                }
            },
            _ => vec![(rect, source)],
        }
    }
}

/// The nine pieces of ScaleType.Slice; `center` in source image pixels.
fn nine(rect: Rect, source: Rect, center: Rect, k: f32) -> Vec<(Rect, Rect)> {
    let (size, from) = (rect.size(), source.size());
    let low = center.min.clamp(Vec2::ZERO, from);
    let high = center.max.clamp(low, from);
    let (a, b) = (low * k, (from - high) * k);
    // A box smaller than its two corners: the corners shrink too.
    let shrink = (size / (a + b).max(Vec2::splat(1e-6))).min(Vec2::ONE);
    let (a, b) = (a * shrink, b * shrink);
    let xs = [0.0, a.x, size.x - b.x, size.x];
    let ys = [0.0, a.y, size.y - b.y, size.y];
    let us = [0.0, low.x, high.x, from.x];
    let vs = [0.0, low.y, high.y, from.y];
    let corners = |p: [f32; 4], q: [f32; 4], i: usize, j: usize, o: Vec2| Rect {
        min: o + Vec2::new(p[i], q[j]),
        max: o + Vec2::new(p[i + 1], q[j + 1]),
    };
    (0..9)
        .map(|n| (n % 3, n / 3))
        .map(|(i, j)| {
            (
                corners(xs, ys, i, j, rect.min),
                corners(us, vs, i, j, source.min),
            )
        })
        .filter(|(r, _)| !r.is_empty())
        .collect()
}

/// `Value` has no Rect, so SliceCenter is written as text "x0,y0,x1,y1".
fn slice_center(dom: &Dom, id: Id) -> Option<Rect> {
    let value = dom
        .get(id)
        .attributes
        .get("SliceCenter")
        .or(dom.prop(id, "SliceCenter"))?;
    let Value::String(text) = value else {
        return None;
    };
    let n: Vec<f32> = text
        .split(',')
        .map(|v| v.trim().parse().ok().filter(|v: &f32| v.is_finite()))
        .collect::<Option<_>>()?;
    let [x0, y0, x1, y1] = n[..] else { return None };
    Some(Rect {
        min: Vec2::new(x0, y0),
        max: Vec2::new(x1, y1),
    })
}

/// uv from a pixel rectangle. When magnified, half a texel at the edges is skipped so the repeating
/// sampler does not blend in the opposite side.
fn uv(from: Rect, texels: Vec2, shown: Vec2) -> Vec4 {
    let size = from.size();
    let repeats = size.cmpgt(texels + 0.01);
    let edge = Vec2::select(
        shown.cmpgt(size) & !repeats,
        (size * 0.5).min(Vec2::splat(0.5)),
        Vec2::ZERO,
    );
    let (min, size) = ((from.min + edge) / texels, (size - edge * 2.0) / texels);
    min.extend(size.x).extend(size.y)
}
