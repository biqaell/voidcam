//! Laid out text -> letters, strokes, and underlines.

use crate::canvas::{Bake, Gradient, Rect, bounds};
use crate::paint::{Painter, Place, solid, tint};
use crate::text::{Block, Line, Style};
use crate::tree::{Ctx, Node, finite, text_block, truncate};
use panggung_core::glam::{Vec2, Vec4};
use panggung_core::{Color3, UiQuad};

impl Painter<'_> {
    pub(crate) fn text(&mut self, node: &Node, place: Place, out: &mut Vec<UiQuad>) {
        let (dom, id) = (self.dom, node.id);
        let area = node.inner;
        let size = area.size();
        let wrapped = dom.bool(id, "TextWrapped", false);
        let scaled = dom.bool(id, "TextScaled", false).then_some(size);
        let mut cx = Ctx {
            dom,
            fonts: self.fonts,
            warn: self.warn,
            depth: 0,
        };
        let Some(mut block) = text_block(&mut cx, id, size.x, scaled, node.scale) else {
            return;
        };
        let how = truncate(dom, id);
        block.fit(size, wrapped, how, self.fonts, self.warn);

        let across = match dom.enum_name(id, "TextXAlignment") {
            "Left" => 0.0,
            "Right" => 1.0,
            _ => 0.5,
        };
        let down = match dom.enum_name(id, "TextYAlignment") {
            "Top" => 0.0,
            "Bottom" => 1.0,
            _ => 0.5,
        };
        let top = area.min.y + (size.y - block.size.y) * down;
        let mut origins: Vec<Vec2> = block
            .lines
            .iter()
            .map(|l| Vec2::new(area.min.x + (size.x - l.width) * across, top))
            .collect();
        // Moving text is left between pixels so it is smooth; still text is aligned so it is sharp.
        let em = block.styles.first().map_or(0.0, |s| s.size);
        let mark = origins.first().copied().unwrap_or_default().extend(em);
        self.now.insert(id, mark);
        let still = self
            .before
            .get(&id)
            .is_none_or(|b| b.distance_squared(mark) < 1e-6);
        let snap = still && place.angle == 0.0;
        if snap {
            for (o, l) in origins.iter_mut().zip(&block.lines) {
                let base = l.glyphs.first().map_or(0.0, |g| g.pen.y);
                *o = Vec2::new(o.x.round(), (o.y + base).round() - base);
            }
        }
        let most = finite(dom, id, "MaxVisibleGraphemes", -1.0);
        if most >= 0.0 {
            for l in &mut block.lines {
                l.glyphs.retain(|g| (g.grapheme as f32) < most);
            }
        }

        let alpha = self.fade(id, "TextTransparency", 0.0);
        let mut outlines = vec![];
        let legacy = self.fade(id, "TextStrokeTransparency", 1.0) * alpha;
        if legacy > 0.0 {
            let c = dom.color(id, "TextStrokeColor3", Color3::new(0.0, 0.0, 0.0));
            outlines.push((node.scale, tint(c, legacy), None));
        }
        for s in self.stroke_ids(node, true) {
            let c = dom.color(s, "Color", Color3::new(0.0, 0.0, 0.0));
            let fade = self.fade(s, "Transparency", 0.0);
            outlines.push((
                self.thickness(s, em, node.scale),
                tint(c, fade),
                self.gradient(s),
            ));
        }
        for (thick, color, gradient) in outlines {
            if thick <= 0.0 || color.w <= 0.0 {
                continue;
            }
            let quads = self.letters(&block, &origins, still, |_| Some((thick, Vec4::ONE)));
            self.finish(node, quads, gradient, color, place, out);
        }
        for (i, style) in block.styles.iter().enumerate() {
            if let Some((c, thick, fade)) = style.stroke
                && thick > 0.0
                && fade > 0.0
            {
                let thick = thick * node.scale;
                let quads = self.letters(&block, &origins, still, |s| {
                    (s == i).then_some((thick, Vec4::ONE))
                });
                self.finish(node, quads, None, tint(c, fade * alpha), place, out);
            }
        }
        if alpha <= 0.0 {
            return;
        }
        let gradient = self.gradient(id);
        let ink = |s: &Style| tint(s.color, s.alpha);
        let mut quads = self.letters(&block, &origins, still, |s| {
            Some((0.0, ink(&block.styles[s])))
        });
        for (line, origin) in block.lines.iter().zip(&origins) {
            self.rules(line, *origin, &block.styles, &mut quads);
        }
        if gradient.is_some() {
            self.finish(
                node,
                quads,
                gradient,
                Vec4::new(1.0, 1.0, 1.0, alpha),
                place,
                out,
            );
        } else {
            for q in &mut quads {
                q.color.w *= alpha;
            }
            self.emit(quads, place, out);
        }
    }

    /// Send a layer of letters in a flat color. Letter strokes overlap, so transparent ones are
    /// merged first to avoid darkening where they meet.
    fn finish(
        &mut self,
        node: &Node,
        mut quads: Vec<UiQuad>,
        gradient: Option<Gradient>,
        color: Vec4,
        place: Place,
        out: &mut Vec<UiQuad>,
    ) {
        if gradient.is_none() && color.w >= 1.0 {
            for q in &mut quads {
                q.color *= color;
            }
            self.emit(quads, place, out);
            return;
        }
        let Some(area) = quads.iter().map(bounds).reduce(|a, b| a.union(&b)) else {
            return;
        };
        let bake = Bake {
            quads,
            region: Rect::EMPTY,
            gradient: gradient.map(|g| (g, node.rect)),
            shape: None,
            hole: None,
        };
        let quad = self.bake(bake, area, color, place);
        self.emit(quad, place, out);
    }

    /// Rectangles for all letters; `ink` gives (stroke thickness, color) per style.
    fn letters(
        &mut self,
        block: &Block,
        origins: &[Vec2],
        still: bool,
        ink: impl Fn(usize) -> Option<(f32, Vec4)>,
    ) -> Vec<UiQuad> {
        let mut out = vec![];
        for (line, origin) in block.lines.iter().zip(origins) {
            // Only the offset between letters is rounded, so all letters move together.
            for g in &line.glyphs {
                let Some((stroke, color)) = ink(g.style) else {
                    continue;
                };
                let pen = *origin + Vec2::new(g.pen.x.round(), g.pen.y);
                if let Some(q) = self.atlas.quad(self.fonts, g, stroke, pen, still) {
                    out.push(UiQuad { color, ..q });
                }
            }
        }
        out
    }

    /// Underline and strikethrough.
    fn rules(&self, line: &Line, origin: Vec2, styles: &[Style], out: &mut Vec<UiQuad>) {
        for g in &line.glyphs {
            let s = &styles[g.style];
            for (on, height) in [(s.underline, 0.12), (s.strike, -0.28)] {
                if on {
                    let thick = (g.em * 0.07).round().max(1.0);
                    let y = (origin.y + g.pen.y + g.em * height).round();
                    let x = origin.x + g.pen.x.round();
                    let end = origin.x + (g.pen.x + g.advance).round();
                    let r = Rect::new(Vec2::new(x, y), Vec2::new(end - x, thick));
                    out.push(solid(r, tint(s.color, s.alpha), 0.0));
                }
            }
        }
    }
}
