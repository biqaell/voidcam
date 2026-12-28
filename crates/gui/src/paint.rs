//! Box tree -> `UiQuad`.

use crate::Warnings;
use crate::atlas::Atlas;
use crate::canvas::{Bake, Edge, Gradient, Pixels, Rect, Shape, Spread, bounds};
use crate::fonts::Fonts;
use crate::tree::{Kind, Node, along, finite, udim, vec2};
use panggung_core::glam::{Affine2, Vec2, Vec3, Vec4};
use panggung_core::{AssetKey, Assets, Color3, Dom, Id, ImageData, UDim, UiQuad, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// The longest side of a baked image.
const MAX_BAKE: f32 = 4096.0;
const WHOLE: Vec4 = Vec4::new(0.0, 0.0, 1.0, 1.0);

/// Computed images, reused as long as their content is the same.
#[derive(Default)]
pub struct Baked {
    known: HashMap<String, (AssetKey, u64)>,
    clock: u64,
    next: u64,
}

impl Baked {
    fn get(
        &mut self,
        assets: &mut Assets,
        name: String,
        make: impl FnOnce(&Assets) -> ImageData,
    ) -> AssetKey {
        if let Some((key, used)) = self.known.get_mut(&name) {
            *used = self.clock;
            return key.clone();
        }
        let key: AssetKey = format!("gui:baked:{}", self.next).into();
        self.next += 1;
        let image = Arc::new(make(assets));
        assets.images.insert(key.clone(), image);
        self.known.insert(name, (key.clone(), self.clock));
        key
    }

    /// Drop those not used in this frame.
    pub fn sweep(&mut self, assets: &mut Assets) {
        let clock = self.clock;
        self.known.retain(|_, (key, used)| {
            let keep = *used == clock;
            if !keep {
                assets.images.remove(key);
            }
            keep
        });
        self.clock += 1;
    }
}

pub struct Painter<'a> {
    pub dom: &'a Dom,
    pub assets: &'a mut Assets,
    pub fonts: &'a mut Fonts,
    pub atlas: &'a mut Atlas,
    pub baked: &'a mut Baked,
    pub warn: &'a mut Warnings,
    pub screen: Rect,
    /// ZIndexBehavior.Global.
    pub global: bool,
    /// Position and size of text in the previous and the current frame: still text is aligned to
    /// pixels.
    pub before: &'a HashMap<Id, Vec3>,
    pub now: &'a mut HashMap<Id, Vec3>,
    /// The rotation of the CanvasGroup being baked, undone for its contents.
    pub undo: (Affine2, f32),
}

/// How a local quad ends up on screen.
#[derive(Clone, Copy)]
pub struct Place {
    pub turn: Affine2,
    pub angle: f32,
    pub clip: Rect,
}

type Layers = Vec<(i32, Vec<UiQuad>)>;

pub fn solid(rect: Rect, color: Vec4, radius: f32) -> UiQuad {
    UiQuad {
        position: rect.min,
        size: rect.size(),
        rotation: 0.0,
        color,
        corner_radius: radius,
        texture: None,
        uv: WHOLE,
    }
}

pub fn tint(c: Color3, alpha: f32) -> Vec4 {
    let c = Color3::new(
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
    );
    c.linear().extend(alpha.clamp(0.0, 1.0))
}

impl Painter<'_> {
    fn place(&self, node: &Node, clip: Rect) -> Place {
        let angle = node.angle + self.undo.1;
        // An undone rotation must be exactly zero, not a rounding remainder.
        if angle == 0.0 {
            return Place {
                turn: Affine2::IDENTITY,
                angle,
                clip,
            };
        }
        Place {
            turn: self.undo.0 * node.turn,
            angle,
            clip,
        }
    }

    /// Draw all `nodes` in order by ZIndex.
    pub fn all(&mut self, nodes: &[Node], clip: Rect) -> Vec<UiQuad> {
        let mut layers = vec![];
        self.siblings(nodes, clip, &mut layers);
        if self.global {
            layers.sort_by_key(|(z, _)| *z);
        }
        layers.into_iter().flat_map(|(_, quads)| quads).collect()
    }

    fn siblings(&mut self, nodes: &[Node], clip: Rect, out: &mut Layers) {
        let mut order: Vec<&Node> = nodes.iter().collect();
        if !self.global {
            order.sort_by_key(|n| n.z);
        }
        for node in order {
            self.node(node, clip, out);
        }
    }

    fn node(&mut self, node: &Node, clip: Rect, out: &mut Layers) {
        let place = self.place(node, clip);
        if node.kind == Kind::Group && self.needs_group(node, place.angle) {
            let quads = self.group(node, place);
            out.push((node.z, quads));
            return;
        }
        let own = self.element(node, place);
        out.push((node.z, own));
        // Like Roblox: a rotated object does not clip its contents.
        let inside = if node.clips && place.angle == 0.0 {
            clip.intersect(&node.rect)
        } else {
            clip
        };
        if !inside.is_empty() {
            self.siblings(&node.children, inside, out);
        }
        if !node.bars.is_empty() {
            let bars = self.bars(node, place);
            out.push((node.z, bars));
        }
    }

    fn component(&self, id: Id, class: &str) -> Option<Id> {
        self.dom
            .get(id)
            .children
            .iter()
            .copied()
            .find(|c| self.dom.get(*c).class == class && self.dom.bool(*c, "Enabled", true))
    }

    pub fn fade(&self, id: Id, name: &str, default: f32) -> f32 {
        (1.0 - finite(self.dom, id, name, default)).clamp(0.0, 1.0)
    }

    fn needs_group(&self, node: &Node, angle: f32) -> bool {
        let dom = self.dom;
        self.fade(node.id, "GroupTransparency", 0.0) < 1.0
            || dom.color(node.id, "GroupColor3", Color3::WHITE) != Color3::WHITE
            || (angle != 0.0 && !node.children.is_empty())
            || self.gradient(node.id).is_some()
            || self.radii(node).is_some()
    }

    /// CanvasGroup: all its contents are baked into one image, then faded together.
    fn group(&mut self, node: &Node, place: Place) -> Vec<UiQuad> {
        let alpha = self.fade(node.id, "GroupTransparency", 0.0);
        if alpha <= 0.0 || node.rect.is_empty() {
            return vec![];
        }
        let old = self.undo;
        self.undo = (node.turn.inverse(), -node.angle);
        let local = self.place(node, node.rect);
        let mut layers = vec![];
        let base = self.background(node, None, local);
        layers.push((i32::MIN, base));
        self.siblings(&node.children, node.rect, &mut layers);
        if self.global {
            layers.sort_by_key(|(z, _)| *z);
        }
        self.undo = old;
        let quads = layers.into_iter().flat_map(|(_, q)| q).collect();
        let radii = self.radii(node);
        let bake = Bake {
            quads,
            region: Rect::EMPTY,
            gradient: self.gradient(node.id).map(|g| (g, node.rect)),
            shape: radii.map(|radii| Shape {
                rect: node.rect,
                radii,
            }),
            hole: None,
        };
        let color = self.dom.color(node.id, "GroupColor3", Color3::WHITE);
        let mut out = vec![];
        if let Some(q) = self.bake(bake, node.rect, tint(color, alpha), place) {
            self.emit([q], place, &mut out);
        }
        self.strokes(node, alpha, place, &mut out);
        out
    }

    fn element(&mut self, node: &Node, place: Place) -> Vec<UiQuad> {
        let mut out = self.background(node, self.gradient(node.id), place);
        self.strokes(node, 1.0, place, &mut out);
        match node.kind {
            Kind::Image => self.picture(node, place, &mut out),
            Kind::Text => self.text(node, place, &mut out),
            _ => {}
        }
        out
    }

    /// Corner radii in pixels, `None` without a UICorner or when all are zero.
    pub fn radii(&self, node: &Node) -> Option<[f32; 4]> {
        let corner = self.component(node.id, "UICorner")?;
        let side = node.rect.size().min_element();
        let get = |name| {
            udim(self.dom, corner, name).map(|u| along(u, side, node.scale).clamp(0.0, side * 0.5))
        };
        let eight = UDim {
            scale: 0.0,
            offset: 8.0,
        };
        let all = get("CornerRadius")
            .unwrap_or_else(|| along(eight, side, node.scale).clamp(0.0, side * 0.5));
        let radii = [
            "TopLeftRadius",
            "TopRightRadius",
            "BottomLeftRadius",
            "BottomRightRadius",
        ]
        .map(|n| get(n).unwrap_or(all));
        radii.iter().any(|r| *r > 0.0).then_some(radii)
    }

    pub fn gradient(&self, id: Id) -> Option<Gradient> {
        let g = self.component(id, "UIGradient")?;
        let dom = self.dom;
        Some(Gradient {
            color: match dom.prop(g, "Color") {
                Some(Value::ColorSequence(k)) => k.clone(),
                _ => vec![],
            },
            alpha: match dom.prop(g, "Transparency") {
                Some(Value::NumberSequence(k)) => k.clone(),
                _ => vec![],
            },
            angle: finite(dom, g, "Rotation", 0.0).to_radians(),
            offset: Some(vec2(dom, g, "Offset", Vec2::ZERO))
                .filter(|v| v.is_finite())
                .unwrap_or_default(),
            scale: finite(dom, g, "Scale", 1.0).abs().max(1e-3),
            spread: match dom.enum_name(g, "Type") {
                "Radial" => Spread::Radial,
                "Elliptical" => Spread::Elliptical,
                "Conical" => Spread::Conical,
                _ => Spread::Linear,
            },
            edge: match dom.enum_name(g, "TileMode") {
                "Repeat" => Edge::Repeat,
                "Mirror" => Edge::Mirror,
                _ => Edge::Clamp,
            },
        })
    }

    fn background(&mut self, node: &Node, gradient: Option<Gradient>, place: Place) -> Vec<UiQuad> {
        let (dom, id) = (self.dom, node.id);
        let alpha = self.fade(id, "BackgroundTransparency", 0.0);
        let mut out = vec![];
        if alpha <= 0.0 || node.rect.is_empty() {
            return out;
        }
        // The group's contents are clipped by the group's own corners while baking.
        let radii = self.radii(node).filter(|_| node.kind != Kind::Group);
        let gray = Color3::new(0.639, 0.635, 0.647);
        let color = tint(dom.color(id, "BackgroundColor3", gray), alpha);
        let border = finite(dom, id, "BorderSizePixel", 1.0).max(0.0) * node.scale;
        if border > 0.0 && self.component(id, "UICorner").is_none() && node.kind != Kind::Group {
            let line = Color3::new(0.106, 0.165, 0.208);
            let line = tint(dom.color(id, "BorderColor3", line), alpha);
            let outer = node.rect.grow(match dom.enum_name(id, "BorderMode") {
                "Inset" => 0.0,
                "Middle" => border * 0.5,
                _ => border,
            });
            let edges = frame(outer, border).map(|r| solid(r, line, 0.0));
            self.emit(edges, place, &mut out);
        }
        let uniform = radii.map_or(Some(0.0), |r| r.iter().all(|v| *v == r[0]).then_some(r[0]));
        let quad = match (uniform, gradient) {
            (Some(radius), None) => Some(solid(node.rect, color, radius)),
            (Some(radius), Some(g)) => Some(UiQuad {
                corner_radius: radius,
                ..self.ramp(&g, node.rect, color)
            }),
            (None, g) => {
                let bake = Bake {
                    quads: vec![solid(node.rect, Vec4::ONE, 0.0)],
                    region: Rect::EMPTY,
                    gradient: g.map(|g| (g, node.rect)),
                    shape: radii.map(|radii| Shape {
                        rect: node.rect,
                        radii,
                    }),
                    hole: None,
                };
                self.bake(bake, node.rect, color, place)
            }
        };
        self.emit(quad, place, &mut out);
        out
    }

    fn ramp(&mut self, g: &Gradient, rect: Rect, color: Vec4) -> UiQuad {
        let size = rect.size();
        // Vertical and horizontal gradients are the same for every rectangle size.
        let shape = if g.straight() {
            Vec2::ONE
        } else {
            size.round()
        };
        let name = format!("ramp{shape} {g:?}");
        let (mut from, mut span) = (Vec2::ZERO, Vec2::ONE);
        let key = self
            .baked
            .get(self.assets, name, |_| g.ramp(size.round().max(Vec2::ONE)).0);
        if let Some(i) = self.assets.images.get(&key) {
            from = 0.5 / Vec2::new(i.width as f32, i.height as f32);
            span = 1.0 - from * 2.0;
        }
        UiQuad {
            texture: Some(key),
            uv: from.extend(span.x).extend(span.y),
            ..solid(rect, color, 0.0)
        }
    }

    /// A UIStroke around a rectangle. `alpha` multiplies its transparency.
    fn strokes(&mut self, node: &Node, alpha: f32, place: Place, out: &mut Vec<UiQuad>) {
        for s in self.stroke_ids(node, false) {
            self.stroke(node, s, alpha, place, out);
        }
    }

    /// `text` = letter strokes, otherwise the stroke of the rectangle.
    pub fn stroke_ids(&self, node: &Node, text: bool) -> Vec<Id> {
        let dom = self.dom;
        let mut ids: Vec<Id> = dom
            .get(node.id)
            .children
            .iter()
            .copied()
            .filter(|c| dom.get(*c).class == "UIStroke" && dom.bool(*c, "Enabled", true))
            .filter(|c| {
                let letters =
                    node.kind == Kind::Text && dom.enum_name(*c, "ApplyStrokeMode") != "Border";
                letters == text
            })
            .collect();
        ids.sort_by_key(|c| finite(dom, *c, "ZIndex", 1.0) as i32);
        ids
    }

    pub fn thickness(&self, s: Id, side: f32, scale: f32) -> f32 {
        let t = finite(self.dom, s, "Thickness", 1.0).max(0.0);
        if self.dom.enum_name(s, "StrokeSizingMode") == "ScaledSize" {
            t * side
        } else {
            t * scale
        }
    }

    fn stroke(&mut self, node: &Node, s: Id, alpha: f32, place: Place, out: &mut Vec<UiQuad>) {
        let dom = self.dom;
        let alpha = alpha * self.fade(s, "Transparency", 0.0);
        let side = node.rect.size().min_element();
        let thick = self.thickness(s, side, node.scale);
        if alpha <= 0.0 || thick <= 0.0 || node.rect.is_empty() {
            return;
        }
        let color = tint(dom.color(s, "Color", Color3::new(0.0, 0.0, 0.0)), alpha);
        let offset = udim(dom, s, "BorderOffset").map_or(0.0, |u| along(u, side, node.scale));
        let outside = offset
            + match dom.enum_name(s, "BorderStrokePosition") {
                "Center" => thick * 0.5,
                "Inner" => 0.0,
                _ => thick,
            };
        let join = dom.enum_name(s, "LineJoinMode");
        if join == "Bevel" {
            self.warn.once(format!(
                "LineJoinMode.Bevel is drawn as Round ({})",
                dom.full_name(s)
            ));
        }
        let radii = self.radii(node).unwrap_or_default();
        let edge = |by: f32| {
            let rect = node.rect.grow(by);
            let most = rect.size().min_element().max(0.0) * 0.5;
            Shape {
                rect,
                radii: radii.map(|r| {
                    let r = if r > 0.0 || (join != "Miter" && by > 0.0) {
                        r + by
                    } else {
                        0.0
                    };
                    r.clamp(0.0, most)
                }),
            }
        };
        let (outer, inner) = (edge(outside), edge(outside - thick));
        if outer.rect.is_empty() {
            return;
        }
        let hole = (!inner.rect.is_empty()).then_some(inner);
        let gradient = self.gradient(s);
        let even = outer.radii.iter().all(|r| *r == outer.radii[0])
            && inner.radii.iter().all(|r| *r == inner.radii[0]);
        // The corners need to be baked only once for all sizes.
        let corner = (outer.radii[0].max(thick) + 1.0).ceil();
        let side = corner * 2.0 + 2.0;
        if even
            && gradient.is_none()
            && place.angle == 0.0
            && side < MAX_BAKE
            && outer.rect.size().min_element() > side
        {
            let whole = Rect::new(Vec2::ZERO, Vec2::splat(side));
            let bake = Bake {
                quads: vec![solid(whole, Vec4::ONE, 0.0)],
                region: whole.grow(1.0),
                gradient: None,
                shape: Some(Shape {
                    rect: whole,
                    radii: outer.radii,
                }),
                hole: Some(Shape {
                    rect: whole.grow(-thick),
                    radii: inner.radii,
                }),
            };
            let key = self.cook(&bake);
            let quads = ring(outer.rect.grow(1.0), corner + 1.0, side + 2.0)
                .into_iter()
                .map(|(r, uv)| UiQuad {
                    texture: Some(key.clone()),
                    uv,
                    ..solid(r, color, 0.0)
                });
            self.emit(quads, place, out);
            return;
        }
        let bake = Bake {
            quads: vec![solid(outer.rect.grow(1.0), Vec4::ONE, 0.0)],
            region: Rect::EMPTY,
            gradient: gradient.map(|g| (g, outer.rect)),
            shape: Some(outer),
            hole,
        };
        let quad = self.bake(bake, outer.rect, color, place);
        self.emit(quad, place, out);
    }

    fn bars(&mut self, node: &Node, place: Place) -> Vec<UiQuad> {
        let alpha = self.fade(node.id, "ScrollBarImageTransparency", 0.0);
        let color = self
            .dom
            .color(node.id, "ScrollBarImageColor3", Color3::WHITE);
        let quads: Vec<_> = node
            .bars
            .iter()
            .map(|r| solid(*r, tint(color, alpha), r.size().min_element() * 0.5))
            .collect();
        let mut out = vec![];
        self.emit(quads, place, &mut out);
        out
    }

    /// Bake `bake` for the region `area`; parts off screen are skipped when possible.
    pub fn bake(
        &mut self,
        mut bake: Bake,
        area: Rect,
        color: Vec4,
        place: Place,
    ) -> Option<UiQuad> {
        let mut region = area.grow(1.0).round_out();
        let large = region.size().cmpgt(self.screen.size() + 2.0).any();
        if place.angle == 0.0 && large {
            region = region.intersect(&place.clip.round_out());
        }
        if region.is_empty() || color.w <= 0.0 || bake.quads.is_empty() {
            return None;
        }
        if region.size().max_element() > MAX_BAKE {
            self.warn.once(format!(
                "A GUI element of {}x{} pixels is too large for a gradient, stroke, or CanvasGroup and is not drawn; make it smaller",
                region.size().x, region.size().y
            ));
            return None;
        }
        bake.region = region;
        let key = self.cook(&bake);
        Some(UiQuad {
            texture: Some(key),
            ..solid(region, color, 0.0)
        })
    }

    fn cook(&mut self, bake: &Bake) -> AssetKey {
        let atlas = &*self.atlas;
        self.baked.get(self.assets, bake.fingerprint(), |assets| {
            bake.run(|name| {
                atlas
                    .page(name)
                    .or_else(|| assets.images.get(name).map(|i| Pixels::Image(i)))
            })
        })
    }

    /// Rotate into place and cut with the clip.
    pub fn emit(
        &mut self,
        quads: impl IntoIterator<Item = UiQuad>,
        place: Place,
        out: &mut Vec<UiQuad>,
    ) {
        for mut q in quads {
            if !(q.color.w > 0.0 && q.size.x > 0.0 && q.size.y > 0.0) {
                continue;
            }
            if place.angle != 0.0 {
                let half = q.size * 0.5;
                q.position = place.turn.transform_point2(q.position + half) - half;
                q.rotation += place.angle;
            }
            let area = bounds(&q);
            let seen = area.intersect(&place.clip);
            if seen.is_empty() || !area.min.is_finite() || !area.max.is_finite() {
                continue;
            }
            // The screen itself already clips, so only clips inside it need work.
            if place.clip.contains(&self.screen) || place.clip.contains(&area) {
                out.push(q);
            } else if q.rotation == 0.0 && q.corner_radius == 0.0 {
                out.push(cut(&q, &seen));
            } else {
                let region = seen.round();
                if region.is_empty() || region.size().max_element() > MAX_BAKE {
                    continue;
                }
                let color = q.color;
                q.color = Vec4::ONE;
                let key = self.cook(&Bake {
                    quads: vec![q],
                    region,
                    gradient: None,
                    shape: None,
                    hole: None,
                });
                out.push(UiQuad {
                    texture: Some(key),
                    ..solid(region, color, 0.0)
                });
            }
        }
    }
}

/// Cut an axis-aligned rectangle together with its uv.
fn cut(q: &UiQuad, to: &Rect) -> UiQuad {
    let (from, span) = (Vec2::new(q.uv.x, q.uv.y), Vec2::new(q.uv.z, q.uv.w));
    let start = from + (to.min - q.position) / q.size * span;
    let size = to.size() / q.size * span;
    UiQuad {
        position: to.min,
        size: to.size(),
        uv: start.extend(size.x).extend(size.y),
        ..q.clone()
    }
}

/// The four sides of a frame of thickness `t` inside `r`, without overlap.
fn frame(r: Rect, t: f32) -> [Rect; 4] {
    let s = r.size();
    let t = t.min(s.min_element() * 0.5);
    let side = Vec2::new(t, s.y - 2.0 * t);
    [
        Rect::new(r.min, Vec2::new(s.x, t)),
        Rect::new(Vec2::new(r.min.x, r.max.y - t), Vec2::new(s.x, t)),
        Rect::new(r.min + Vec2::new(0.0, t), side),
        Rect::new(Vec2::new(r.max.x - t, r.min.y + t), side),
    ]
}

/// Four corners and four sides: (rectangle, uv) from a square image of side `side` with corner `k`.
fn ring(r: Rect, k: f32, side: f32) -> Vec<(Rect, Vec4)> {
    let size = r.size();
    // (start, length) on screen and in the image; the middle is stretched from one texel.
    let spans = |min: f32, len: f32| {
        [
            (min, k, 0.0, k),
            (min + k, len - 2.0 * k, side * 0.5 - 0.5, 1.0),
            (min + len - k, k, side - k, k),
        ]
    };
    let mut out = vec![];
    for (j, y) in spans(r.min.y, size.y).into_iter().enumerate() {
        for (i, x) in spans(r.min.x, size.x).into_iter().enumerate() {
            if i != 1 || j != 1 {
                out.push((
                    Rect::new(Vec2::new(x.0, y.0), Vec2::new(x.1, y.1)),
                    Vec4::new(x.2, y.2, x.3, y.3) / side,
                ));
            }
        }
    }
    out
}
