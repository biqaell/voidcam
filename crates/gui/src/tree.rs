//! Layout: from `Dom` to a tree of boxes in pixels, not drawn yet. The box of each node is
//! unrotated; `turn` moves it to the screen.

use crate::Warnings;
use crate::canvas::Rect;
use crate::fonts::{Fonts, Request, enum_font, text_font};
use crate::text::{self, Style, Truncate};
use panggung_core::glam::{Affine2, BVec2, Vec2};
use panggung_core::{Color3, Dom, Id, UDim, UDim2, Value};

pub struct Ctx<'a> {
    pub dom: &'a Dom,
    pub fonts: &'a mut Fonts,
    pub warn: &'a mut Warnings,
    /// Depth of the measurement in progress.
    pub depth: u32,
}

const MAX_DEPTH: u32 = 100;
/// Pixels; stops absurd numbers before they become infinite.
const MOST: Vec2 = Vec2::splat(1e6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Frame,
    Group,
    Scroll,
    Text,
    Image,
}

#[derive(Debug)]
pub struct Node {
    pub id: Id,
    pub kind: Kind,
    pub rect: Rect,
    /// The content after `UIPadding`, for text.
    pub inner: Rect,
    /// The product of all `UIScale`s.
    pub scale: f32,
    pub angle: f32,
    pub turn: Affine2,
    pub z: i32,
    pub clips: bool,
    /// Rectangles of the vertical and horizontal scroll bars.
    pub bars: Vec<Rect>,
    pub children: Vec<Node>,
}

/// The space children inherit.
#[derive(Clone, Copy)]
struct Space {
    area: Rect,
    scale: f32,
    angle: f32,
    turn: Affine2,
}

pub fn kind(class: &str) -> Option<Kind> {
    Some(match class {
        "Frame" => Kind::Frame,
        "CanvasGroup" => Kind::Group,
        "ScrollingFrame" => Kind::Scroll,
        "TextLabel" | "TextButton" | "TextBox" => Kind::Text,
        "ImageLabel" | "ImageButton" => Kind::Image,
        _ => return None,
    })
}

pub fn vec2(dom: &Dom, id: Id, name: &str, default: Vec2) -> Vec2 {
    match dom.prop(id, name) {
        Some(Value::Vector2(v)) if !v.is_nan() => *v,
        _ => default,
    }
}

pub fn udim(dom: &Dom, id: Id, name: &str) -> Option<UDim> {
    match dom.prop(id, name) {
        Some(Value::UDim(v)) if v.scale.is_finite() && v.offset.is_finite() => Some(*v),
        _ => None,
    }
}

pub fn udim2(dom: &Dom, id: Id, name: &str, default: UDim2) -> UDim2 {
    match dom.prop(id, name) {
        Some(Value::UDim2(v))
            if [v.x.scale, v.x.offset, v.y.scale, v.y.offset]
                .iter()
                .all(|n| n.is_finite()) =>
        {
            *v
        }
        _ => default,
    }
}

pub fn along(u: UDim, space: f32, scale: f32) -> f32 {
    u.scale * space + u.offset * scale
}

pub fn resolve(u: UDim2, space: Vec2, scale: f32) -> Vec2 {
    Vec2::new(along(u.x, space.x, scale), along(u.y, space.y, scale))
}

pub fn finite(dom: &Dom, id: Id, name: &str, default: f32) -> f32 {
    let v = dom.number(id, name, default);
    if v.is_finite() { v } else { default }
}

fn pixels(x: f32, y: f32) -> UDim2 {
    let u = |offset| UDim { scale: 0.0, offset };
    UDim2 { x: u(x), y: u(y) }
}

fn axes(name: &str) -> BVec2 {
    BVec2::new(matches!(name, "X" | "XY"), matches!(name, "Y" | "XY"))
}

/// 0 start, 0.5 center, 1 end.
fn align(name: &str, default: f32) -> f32 {
    match name {
        "Left" | "Top" | "Start" => 0.0,
        "Center" => 0.5,
        "Right" | "Bottom" | "End" => 1.0,
        _ => default,
    }
}

/// Visible GUI objects under `id`; Folder and Model are treated as mere containers.
fn members(cx: &mut Ctx, id: Id) -> Vec<Id> {
    let dom = cx.dom;
    let mut out = vec![];
    let mut stack: Vec<Id> = dom.get(id).children.iter().rev().copied().collect();
    while let Some(child) = stack.pop() {
        let item = dom.get(child);
        if kind(&item.class).is_some() {
            if dom.bool(child, "Visible", true) {
                out.push(child);
            }
            continue;
        }
        match item.class.as_str() {
            "Folder" | "Model" | "Configuration" => stack.extend(item.children.iter().rev()),
            class @ ("ViewportFrame" | "VideoFrame" | "UIPageLayout" | "UITableLayout"
            | "UIShadow" | "UIBlur") => cx.warn.once(format!(
                "{class} is not supported yet and is not drawn ({})",
                dom.full_name(child)
            )),
            _ => {}
        }
    }
    out
}

fn component(dom: &Dom, id: Id, class: &str) -> Option<Id> {
    dom.child_of_class(id, class)
}

/// (top left, bottom right)
fn padding(dom: &Dom, id: Id, size: Vec2, scale: f32) -> (Vec2, Vec2) {
    let Some(p) = component(dom, id, "UIPadding") else {
        return (Vec2::ZERO, Vec2::ZERO);
    };
    let get = |name, space| udim(dom, p, name).map_or(0.0, |u| along(u, space, scale));
    (
        Vec2::new(get("PaddingLeft", size.x), get("PaddingTop", size.y)),
        Vec2::new(get("PaddingRight", size.x), get("PaddingBottom", size.y)),
    )
}

fn inset(rect: Rect, pad: (Vec2, Vec2)) -> Rect {
    let min = rect.min + pad.0;
    Rect {
        min,
        max: (rect.max - pad.1).max(min),
    }
}

/// The size of an object and the scale for its contents. `space` = the parent's content.
fn measure(cx: &mut Ctx, id: Id, space: Vec2, scale: f32) -> (Vec2, f32) {
    let dom = cx.dom;
    let own = component(dom, id, "UIScale")
        .map_or(1.0, |s| finite(dom, s, "Scale", 1.0))
        .clamp(0.0, 1000.0);
    let inside = scale * own;
    let base = match dom.enum_name(id, "SizeConstraint") {
        "RelativeXX" => Vec2::splat(space.x),
        "RelativeYY" => Vec2::splat(space.y),
        _ => space,
    };
    let size = resolve(udim2(dom, id, "Size", UDim2::default()), base, scale) * own;
    let size = size.clamp(Vec2::ZERO, MOST);
    let auto = axes(dom.enum_name(id, "AutomaticSize"));
    let limits = component(dom, id, "UISizeConstraint").map(|c| {
        let low = vec2(dom, c, "MinSize", Vec2::ZERO).max(Vec2::ZERO) * inside;
        let high = vec2(dom, c, "MaxSize", Vec2::INFINITY) * inside;
        (low, high.max(low))
    });
    (constrain(cx, id, size, auto, limits, inside), inside)
}

fn constrain(
    cx: &mut Ctx,
    id: Id,
    mut size: Vec2,
    auto: BVec2,
    limits: Option<(Vec2, Vec2)>,
    scale: f32,
) -> Vec2 {
    let dom = cx.dom;
    if auto.any() {
        let most = limits.map_or(Vec2::INFINITY, |l| l.1);
        let need = content(cx, id, size, auto, most, scale);
        size = Vec2::select(auto, size.max(need), size);
    }
    if let Some((low, high)) = limits {
        size = size.clamp(low, high);
    }
    if let Some(c) = component(dom, id, "UIAspectRatioConstraint") {
        let ratio = finite(dom, c, "AspectRatio", 1.0);
        if ratio > 0.0 {
            let by_height = Vec2::new(size.y * ratio, size.y);
            let by_width = Vec2::new(size.x, size.x / ratio);
            size = if dom.enum_name(c, "AspectType") == "ScaleWithParentSize" {
                if dom.enum_name(c, "DominantAxis") == "Height" {
                    by_height
                } else {
                    by_width
                }
            } else if by_height.x <= size.x {
                by_height
            } else {
                by_width
            };
        }
    }
    size.clamp(Vec2::ZERO, MOST)
}

/// The space the contents (children and text) need, including padding, for AutomaticSize.
fn content(cx: &mut Ctx, id: Id, size: Vec2, auto: BVec2, most: Vec2, scale: f32) -> Vec2 {
    let pad = padding(cx.dom, id, size, scale);
    let both = pad.0 + pad.1;
    let inner = (size - both).max(Vec2::ZERO);
    let mut need = Vec2::ZERO;
    if cx.depth < MAX_DEPTH {
        cx.depth += 1;
        need = arrange(cx, id, inner, scale).1;
        cx.depth -= 1;
    }
    if kind(&cx.dom.get(id).class) == Some(Kind::Text) {
        let width = if auto.x { most.x - both.x } else { inner.x };
        if let Some(block) = text_block(cx, id, width, None, scale) {
            // Rounded up so that wrapping while drawing is exactly the same.
            need = need.max((block.size - 0.01).ceil());
        }
    }
    need + both
}

/// Read the text properties of an object. `scaled` = the box for TextScaled.
pub fn text_block(
    cx: &mut Ctx,
    id: Id,
    width: f32,
    scaled: Option<Vec2>,
    scale: f32,
) -> Option<text::Block> {
    let dom = cx.dom;
    let (words, hint) = words(dom, id);
    if words.is_empty() {
        return None;
    }
    let color = if hint {
        dom.color(id, "PlaceholderColor3", Color3::new(0.5, 0.5, 0.5))
    } else {
        dom.color(id, "TextColor3", Color3::new(0.106, 0.165, 0.208))
    };
    let base = Style {
        font: font(dom, id),
        size: finite(dom, id, "TextSize", 8.0).clamp(1.0, 1000.0) * scale,
        color,
        alpha: 1.0,
        underline: false,
        strike: false,
        stroke: None,
    };
    let wrapped = dom.bool(id, "TextWrapped", false) || scaled.is_some();
    let limit = component(dom, id, "UITextSizeConstraint");
    let bound = |name, default| {
        limit
            .map_or(default, |l| finite(dom, l, name, default))
            .clamp(1.0, 1000.0)
            * scale
    };
    let spec = text::Spec {
        text: &words,
        rich: dom.bool(id, "RichText", false) && !hint,
        base,
        wrap: wrapped.then_some(width),
        line_height: finite(dom, id, "LineHeight", 1.0).clamp(0.1, 10.0),
        scaled: scaled.map(|area| (area, bound("MinTextSize", 1.0), bound("MaxTextSize", 100.0))),
    };
    text::layout(&spec, cx.fonts, cx.warn)
}

/// The text shown, and whether it is the PlaceholderText.
fn words(dom: &Dom, id: Id) -> (String, bool) {
    let text = match dom.prop(id, "Text") {
        Some(Value::String(t)) => t.as_str(),
        _ => match dom.get(id).class.as_str() {
            "TextButton" => "Button",
            "TextBox" => "TextBox",
            _ => "Label",
        },
    };
    if text.is_empty() && dom.get(id).class == "TextBox" {
        return (dom.text(id, "PlaceholderText").into(), true);
    }
    (text.into(), false)
}

fn font(dom: &Dom, id: Id) -> Request {
    let mut out = match dom.enum_name(id, "Font") {
        "" | "Unknown" => match dom.text(id, "FontFace") {
            "" => enum_font("Arial"),
            face => text_font(face),
        },
        name => enum_font(name),
    };
    if let Some(Value::String(file)) = dom.get(id).attributes.get("FontFile") {
        out.family = file.clone();
    }
    out
}

pub fn truncate(dom: &Dom, id: Id) -> Truncate {
    match dom.enum_name(id, "TextTruncate") {
        "AtEnd" => Truncate::AtEnd,
        "SplitWord" => Truncate::SplitWord,
        _ => Truncate::None,
    }
}

struct Item {
    id: Id,
    /// Relative to the parent's content.
    at: Vec2,
    size: Vec2,
    scale: f32,
}

/// Place the children inside `space`; second value = the space used.
fn arrange(cx: &mut Ctx, id: Id, space: Vec2, scale: f32) -> (Vec<Item>, Vec2) {
    let dom = cx.dom;
    let mut ids = members(cx, id);
    let list = component(dom, id, "UIListLayout");
    let grid = component(dom, id, "UIGridLayout");
    if let Some(l) = list.or(grid) {
        if dom.enum_name(l, "SortOrder") == "LayoutOrder" {
            ids.sort_by_key(|i| finite(dom, *i, "LayoutOrder", 0.0) as i64);
        } else {
            ids.sort_by(|a, b| dom.get(*a).name.cmp(&dom.get(*b).name));
        }
    }
    if let Some(l) = list {
        return list_layout(cx, l, &ids, space, scale);
    }
    if let Some(l) = grid {
        return grid_layout(cx, l, &ids, space, scale);
    }
    let mut need = Vec2::ZERO;
    let mut items = vec![];
    for id in ids {
        let (size, inside) = measure(cx, id, space, scale);
        let anchor = vec2(dom, id, "AnchorPoint", Vec2::ZERO);
        let position = resolve(udim2(dom, id, "Position", UDim2::default()), space, scale);
        let at = (position - anchor * size).clamp(-MOST, MOST);
        need = need.max(at + size);
        items.push(Item {
            id,
            at,
            size,
            scale: inside,
        });
    }
    (items, need)
}

/// (grow, shrink) from UIFlexItem.
fn flex(dom: &Dom, id: Id, fill: bool) -> (f32, f32) {
    let whole = if fill { (1.0, 1.0) } else { (0.0, 0.0) };
    let Some(f) = component(dom, id, "UIFlexItem") else {
        return whole;
    };
    match dom.enum_name(f, "FlexMode") {
        "Grow" => (1.0, 0.0),
        "Shrink" => (0.0, 1.0),
        "Fill" => (1.0, 1.0),
        "Custom" => (
            finite(dom, f, "GrowRatio", 0.0).max(0.0),
            finite(dom, f, "ShrinkRatio", 0.0).max(0.0),
        ),
        _ => whole,
    }
}

fn list_layout(cx: &mut Ctx, l: Id, ids: &[Id], space: Vec2, scale: f32) -> (Vec<Item>, Vec2) {
    let dom = cx.dom;
    let across = dom.enum_name(l, "FillDirection") == "Horizontal";
    // The main axis is always x below; swapped back at the end.
    let swap = |v: Vec2| if across { v } else { Vec2::new(v.y, v.x) };
    let room = swap(space);
    let gap = along(udim(dom, l, "Padding").unwrap_or_default(), room.x, scale);
    let (h, v) = (
        align(dom.enum_name(l, "HorizontalAlignment"), 0.0),
        align(dom.enum_name(l, "VerticalAlignment"), 0.0),
    );
    let (h_flex, v_flex) = (
        dom.enum_name(l, "HorizontalFlex"),
        dom.enum_name(l, "VerticalFlex"),
    );
    let (main_align, cross_align) = if across { (h, v) } else { (v, h) };
    let (main_flex, cross_flex) = if across {
        (h_flex, v_flex)
    } else {
        (v_flex, h_flex)
    };
    let mut items: Vec<Item> = vec![];
    for id in ids {
        let (size, scale) = measure(cx, *id, space, scale);
        items.push(Item {
            id: *id,
            at: Vec2::ZERO,
            size: swap(size),
            scale,
        });
    }
    if items.is_empty() {
        return (items, Vec2::ZERO);
    }
    let mut rows = vec![];
    let (mut from, mut x) = (0, 0.0);
    for (i, item) in items.iter().enumerate() {
        if i > from && dom.bool(l, "Wraps", false) && x + item.size.x > room.x + 0.01 {
            rows.push(from..i);
            (from, x) = (i, 0.0);
        }
        x += item.size.x + gap;
    }
    rows.push(from..items.len());

    let single = rows.len() == 1;
    let mut need = Vec2::new(0.0, gap * (rows.len() - 1) as f32);
    let mut heights = vec![];
    for row in &rows {
        let row = &items[row.clone()];
        let used = row.iter().map(|i| i.size.x).sum::<f32>() + gap * (row.len() - 1) as f32;
        let tall = row.iter().map(|i| i.size.y).fold(0.0, f32::max);
        need.x = need.x.max(used);
        need.y += tall;
        heights.push(tall);
    }
    let mut y = (room.y - need.y) * cross_align;
    if cross_flex == "Fill" && room.y > need.y {
        let extra = (room.y - need.y) / rows.len() as f32;
        heights.iter_mut().for_each(|h| *h += extra);
        y = 0.0;
    }
    for (row, tall) in rows.into_iter().zip(heights) {
        let row = &mut items[row];
        let n = row.len() as f32;
        let used = |row: &[Item]| row.iter().map(|i| i.size.x).sum::<f32>() + gap * (n - 1.0);
        let free = room.x - used(row);
        let ratios: Vec<_> = row
            .iter()
            .map(|i| flex(dom, i.id, main_flex == "Fill"))
            .collect();
        let weight = |(i, r): (&Item, &(f32, f32))| if free > 0.0 { r.0 } else { r.1 * i.size.x };
        let total: f32 = row.iter().zip(&ratios).map(weight).sum();
        if total > 0.0 {
            for (item, r) in row.iter_mut().zip(&ratios) {
                let w = weight((item, r));
                item.size.x = (item.size.x + free * w / total).max(0.0);
            }
        }
        let free = room.x - used(row);
        let (start, extra) = match main_flex {
            "SpaceBetween" if n > 1.0 && free > 0.0 => (0.0, free / (n - 1.0)),
            "SpaceAround" if free > 0.0 => (free / n / 2.0, free / n),
            "SpaceEvenly" if free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
            _ => (free * main_align, 0.0),
        };
        let mut x = start;
        for item in row {
            let line = component(dom, item.id, "UIFlexItem")
                .map(|f| dom.enum_name(f, "ItemLineAlignment"))
                .filter(|a| !matches!(*a, "" | "Automatic"))
                .unwrap_or(dom.enum_name(l, "ItemLineAlignment"));
            if line == "Stretch" || (cross_flex == "Fill" && matches!(line, "" | "Automatic")) {
                item.size.y = tall;
            }
            let inside = align(line, if single { cross_align } else { 0.0 });
            item.at = Vec2::new(x, y + (tall - item.size.y) * inside);
            x += item.size.x + gap + extra;
        }
        y += tall + gap;
    }
    if matches!(cross_flex, "SpaceAround" | "SpaceBetween" | "SpaceEvenly") && !single {
        cx.warn.once(format!(
            "{cross_flex} between UIListLayout lines is not supported yet ({}); the lines are packed together",
            dom.full_name(l)
        ));
    }
    for i in &mut items {
        (i.at, i.size) = (swap(i.at), swap(i.size));
    }
    (items, swap(need))
}

fn grid_layout(cx: &mut Ctx, l: Id, ids: &[Id], space: Vec2, scale: f32) -> (Vec<Item>, Vec2) {
    let dom = cx.dom;
    if ids.is_empty() {
        return (vec![], Vec2::ZERO);
    }
    let read = |name, n| resolve(udim2(dom, l, name, pixels(n, n)), space, scale);
    let mut cell = read("CellSize", 100.0).max(Vec2::ZERO);
    if component(dom, l, "UIAspectRatioConstraint").is_some() {
        cell = constrain(cx, l, cell, BVec2::FALSE, None, scale);
    }
    let gap = read("CellPadding", 5.0);
    let down = dom.enum_name(l, "FillDirection") == "Vertical";
    let swap = |v: Vec2| if down { Vec2::new(v.y, v.x) } else { v };
    let step = swap(cell + gap);
    let fit = (swap(space + gap).x + 0.01) / step.x.max(0.001);
    let most = finite(dom, l, "FillDirectionMaxCells", 0.0);
    let most = if most >= 1.0 { most } else { f32::INFINITY };
    let columns = fit.floor().min(most).clamp(1.0, 1e6) as usize;
    let rows = ids.len().div_ceil(columns);
    let count = swap(Vec2::new(columns.min(ids.len()) as f32, rows as f32));
    let need = count * (cell + gap) - gap;
    let place = Vec2::new(
        align(dom.enum_name(l, "HorizontalAlignment"), 0.0),
        align(dom.enum_name(l, "VerticalAlignment"), 0.0),
    );
    let origin = (space - need) * place;
    let corner = dom.enum_name(l, "StartCorner");
    let mut items = vec![];
    for (i, id) in ids.iter().enumerate() {
        let mut at = swap(Vec2::new((i % columns) as f32, (i / columns) as f32));
        if corner.ends_with("Right") {
            at.x = count.x - 1.0 - at.x;
        }
        if corner.starts_with("Bottom") {
            at.y = count.y - 1.0 - at.y;
        }
        let own = component(dom, *id, "UIScale")
            .map_or(1.0, |s| finite(dom, s, "Scale", 1.0))
            .clamp(0.0, 1000.0);
        let size = cell * own;
        items.push(Item {
            id: *id,
            // A cell's own scale grows it from the center of its cell.
            at: origin + at * (cell + gap) + (cell - size) * 0.5,
            size,
            scale: scale * own,
        });
    }
    (items, need)
}

/// All children of a ScreenGui or BillboardGui.
pub fn build(cx: &mut Ctx, gui: Id, area: Rect) -> Vec<Node> {
    let dom = cx.dom;
    let own = component(dom, gui, "UIScale")
        .map_or(1.0, |s| finite(dom, s, "Scale", 1.0))
        .clamp(0.0, 1000.0);
    let space = Space {
        area: inset(area, padding(dom, gui, area.size(), own)),
        scale: own,
        angle: 0.0,
        turn: Affine2::IDENTITY,
    };
    children(cx, gui, space, 0)
}

fn children(cx: &mut Ctx, id: Id, space: Space, depth: u32) -> Vec<Node> {
    if depth > MAX_DEPTH {
        cx.warn.once(format!(
            "GUI nested more than {MAX_DEPTH} levels deep in {}; the rest is not drawn",
            cx.dom.full_name(id)
        ));
        return vec![];
    }
    let (items, _) = arrange(cx, id, space.area.size(), space.scale);
    items
        .into_iter()
        .map(|item| node(cx, item, space, depth))
        .collect()
}

fn node(cx: &mut Ctx, item: Item, space: Space, depth: u32) -> Node {
    let dom = cx.dom;
    let Item { id, scale, .. } = item;
    let kind = kind(&dom.get(id).class).expect("members only yields GUI objects");
    let rect = Rect::new(space.area.min + item.at, item.size);
    let spin = finite(dom, id, "Rotation", 0.0)
        .rem_euclid(360.0)
        .to_radians();
    let mut turn = space.turn;
    if spin != 0.0 {
        let c = rect.center();
        turn = turn
            * Affine2::from_translation(c)
            * Affine2::from_angle(spin)
            * Affine2::from_translation(-c);
    }
    let inner = inset(rect, padding(dom, id, rect.size(), scale));
    let mut out = Node {
        id,
        kind,
        rect,
        inner,
        scale,
        angle: space.angle + spin,
        turn,
        z: finite(dom, id, "ZIndex", 1.0) as i32,
        clips: match kind {
            Kind::Group => true,
            Kind::Scroll => dom.bool(id, "ClipsDescendants", true),
            _ => dom.bool(id, "ClipsDescendants", false),
        },
        bars: vec![],
        children: vec![],
    };
    let mut area = inner;
    if kind == Kind::Scroll {
        area = scroll(cx, &mut out, space.area.size());
    }
    let inside = Space {
        area,
        scale,
        angle: out.angle,
        turn,
    };
    out.children = children(cx, id, inside, depth + 1);
    out
}

/// The canvas rectangle of a ScrollingFrame after scrolling, minus padding. Fills `bars`.
fn scroll(cx: &mut Ctx, node: &mut Node, parent: Vec2) -> Rect {
    let dom = cx.dom;
    let (id, scale) = (node.id, node.scale);
    let thick = finite(dom, id, "ScrollBarThickness", 12.0).max(0.0) * scale;
    let mut window = node.rect.size();
    let given = UDim2 {
        x: UDim::default(),
        y: UDim {
            scale: 2.0,
            offset: 0.0,
        },
    };
    let mut canvas = resolve(udim2(dom, id, "CanvasSize", given), parent, scale);
    let auto = axes(dom.enum_name(id, "AutomaticCanvasSize"));
    if auto.any() {
        let need = content(cx, id, window, auto, Vec2::INFINITY, scale);
        canvas = Vec2::select(auto, canvas.max(need), canvas);
    }
    let way = dom.enum_name(id, "ScrollingDirection");
    let moves = BVec2::new(way != "Y", way != "X");
    let over = canvas.cmpgt(window + 0.5) & moves;
    let shrink = |name, over| match dom.enum_name(id, name) {
        "Always" => thick,
        "ScrollBar" if over => thick,
        _ => 0.0,
    };
    window.x -= shrink("VerticalScrollBarInset", over.y);
    window.y -= shrink("HorizontalScrollBarInset", over.x);
    let window = window.max(Vec2::ZERO);
    let canvas = canvas.max(window);
    let most = canvas - window;
    let at = (vec2(dom, id, "CanvasPosition", Vec2::ZERO) * scale).clamp(Vec2::ZERO, most);
    if thick > 0.0 && dom.bool(id, "ScrollingEnabled", true) {
        let r = node.rect;
        let long = |axis: usize| (window[axis] * window[axis] / canvas[axis]).max(thick);
        let from =
            |axis: usize| at[axis] / most[axis].max(0.001) * (window[axis] - long(axis)).max(0.0);
        if over.y {
            let x = if dom.enum_name(id, "VerticalScrollBarPosition") == "Left" {
                r.min.x
            } else {
                r.max.x - thick
            };
            node.bars.push(Rect::new(
                Vec2::new(x, r.min.y + from(1)),
                Vec2::new(thick, long(1)),
            ));
        }
        if over.x {
            node.bars.push(Rect::new(
                Vec2::new(r.min.x + from(0), r.max.y - thick),
                Vec2::new(long(0), thick),
            ));
        }
    }
    let whole = Rect::new(node.rect.min - at, canvas);
    inset(whole, padding(dom, id, canvas, scale))
}
