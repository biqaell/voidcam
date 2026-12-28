use super::*;
use panggung_core::glam::{Affine3A, Vec4};
use panggung_core::{Color3, ColorKey, EnumItem, ImageData, NumberKey, UDim, UDim2, Value};
use std::sync::Arc;

struct Stage {
    dom: Dom,
    assets: Assets,
    gui: Gui,
    screen: Id,
}

fn number(v: f64) -> Value {
    Value::Number(v)
}
fn item(name: &str) -> Value {
    Value::Enum(EnumItem {
        ty: String::new(),
        name: name.into(),
        value: 0,
    })
}
fn dims(xs: f32, xo: f32, ys: f32, yo: f32) -> Value {
    Value::UDim2(UDim2 {
        x: UDim {
            scale: xs,
            offset: xo,
        },
        y: UDim {
            scale: ys,
            offset: yo,
        },
    })
}
fn px(v: f32) -> Value {
    Value::UDim(UDim {
        scale: 0.0,
        offset: v,
    })
}
fn text(t: &str) -> Value {
    Value::String(t.into())
}

impl Stage {
    fn new() -> Self {
        let mut dom = Dom::default();
        let holder = dom.service("StarterGui");
        let screen = dom.create("ScreenGui");
        dom.set_parent(screen, Some(holder)).unwrap();
        Self {
            dom,
            assets: Assets::default(),
            gui: Gui::new(),
            screen,
        }
    }
    fn add(&mut self, class: &str, parent: Id, props: &[(&str, Value)]) -> Id {
        let id = self.dom.create(class);
        if tree::kind(class).is_some() {
            self.dom.set(id, "BorderSizePixel", number(0.0));
        }
        for (k, v) in props {
            self.dom.set(id, k, v.clone());
        }
        self.dom.set_parent(id, Some(parent)).unwrap();
        id
    }
    fn draw(&mut self) -> Vec<UiQuad> {
        let quads = self.gui.layout(&self.dom, &mut self.assets, (800, 600));
        for q in &quads {
            assert!(q.position.is_finite() && q.size.is_finite() && q.uv.is_finite());
            if let Some(t) = &q.texture {
                let i = self
                    .assets
                    .images
                    .get(t)
                    .expect("the texture must be published");
                assert_eq!(i.rgba.len(), (i.width * i.height * 4) as usize);
            }
        }
        quads
    }
    fn rects(&mut self) -> Vec<[f32; 4]> {
        self.draw().iter().map(rect).collect()
    }
    fn has_font(&mut self) -> bool {
        let want = fonts::enum_font("Arial");
        self.gui.fonts.face(&want, &mut self.gui.warnings).is_some()
    }
}

fn rect(q: &UiQuad) -> [f32; 4] {
    [q.position.x, q.position.y, q.size.x, q.size.y].map(|v| (v * 100.0).round() / 100.0)
}

fn pixel(i: &ImageData, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * i.width + x) * 4) as usize;
    i.rgba[at..at + 4].try_into().unwrap()
}

#[test]
fn sizes_anchor_padding_and_scale() {
    let mut s = Stage::new();
    let f = s.add(
        "Frame",
        s.screen,
        &[
            ("Size", dims(0.5, 0.0, 0.0, 100.0)),
            ("Position", dims(0.5, 0.0, 0.5, 10.0)),
            ("AnchorPoint", Value::Vector2(Vec2::splat(0.5))),
        ],
    );
    s.add(
        "UIPadding",
        f,
        &[("PaddingLeft", px(20.0)), ("PaddingTop", px(5.0))],
    );
    s.add("Frame", f, &[("Size", dims(1.0, 0.0, 1.0, 0.0))]);
    assert_eq!(
        s.rects(),
        [[200.0, 260.0, 400.0, 100.0], [220.0, 265.0, 380.0, 95.0]]
    );
    s.add("UIScale", f, &[("Scale", number(2.0))]);
    // The anchor point stays at (400, 310); the padding grows too.
    assert_eq!(
        s.rects(),
        [[0.0, 210.0, 800.0, 200.0], [40.0, 220.0, 760.0, 190.0]]
    );
}

#[test]
fn list_layout_orders_aligns_and_flexes() {
    let mut s = Stage::new();
    let f = s.add("Frame", s.screen, &[("Size", dims(0.0, 300.0, 0.0, 100.0))]);
    let l = s.add(
        "UIListLayout",
        f,
        &[
            ("FillDirection", item("Horizontal")),
            ("Padding", px(10.0)),
            ("SortOrder", item("LayoutOrder")),
            ("HorizontalAlignment", item("Center")),
            ("VerticalAlignment", item("Bottom")),
        ],
    );
    for (order, w) in [(2.0, 40.0), (1.0, 60.0)] {
        s.add(
            "Frame",
            f,
            &[
                ("Size", dims(0.0, w, 0.0, 20.0)),
                ("LayoutOrder", number(order)),
            ],
        );
    }
    let hidden = s.add("Frame", f, &[("Size", dims(1.0, 0.0, 1.0, 0.0))]);
    s.dom.set(hidden, "Visible", Value::Bool(false));
    assert_eq!(
        s.rects()[1..],
        [[95.0, 80.0, 60.0, 20.0], [165.0, 80.0, 40.0, 20.0]]
    );
    s.dom.set(l, "HorizontalFlex", item("Fill"));
    assert_eq!(
        s.rects()[1..],
        [[0.0, 80.0, 155.0, 20.0], [165.0, 80.0, 135.0, 20.0]]
    );
    s.dom.set(l, "HorizontalFlex", item("SpaceBetween"));
    assert_eq!(
        s.rects()[1..],
        [[0.0, 80.0, 60.0, 20.0], [260.0, 80.0, 40.0, 20.0]]
    );
}

#[test]
fn wrapping_list_and_grid() {
    let mut s = Stage::new();
    let f = s.add("Frame", s.screen, &[("Size", dims(0.0, 100.0, 0.0, 100.0))]);
    let l = s.add(
        "UIListLayout",
        f,
        &[
            ("FillDirection", item("Horizontal")),
            ("Wraps", Value::Bool(true)),
        ],
    );
    for _ in 0..3 {
        s.add("Frame", f, &[("Size", dims(0.0, 40.0, 0.0, 30.0))]);
    }
    assert_eq!(
        s.rects()[1..],
        [
            [0.0, 0.0, 40.0, 30.0],
            [40.0, 0.0, 40.0, 30.0],
            [0.0, 30.0, 40.0, 30.0]
        ]
    );
    s.dom.destroy(l);
    s.add(
        "UIGridLayout",
        f,
        &[
            ("CellSize", dims(0.0, 30.0, 0.0, 20.0)),
            ("CellPadding", dims(0.0, 5.0, 0.0, 5.0)),
            ("FillDirectionMaxCells", number(2.0)),
            ("StartCorner", item("TopRight")),
        ],
    );
    assert_eq!(
        s.rects()[1..],
        [
            [35.0, 0.0, 30.0, 20.0],
            [0.0, 0.0, 30.0, 20.0],
            [35.0, 25.0, 30.0, 20.0]
        ]
    );
}

#[test]
fn constraints_and_automatic_size() {
    let mut s = Stage::new();
    let f = s.add(
        "Frame",
        s.screen,
        &[
            ("Size", dims(0.0, 50.0, 0.0, 0.0)),
            ("AutomaticSize", item("Y")),
        ],
    );
    s.add("UIPadding", f, &[("PaddingBottom", px(7.0))]);
    s.add("UIListLayout", f, &[("Padding", px(3.0))]);
    for _ in 0..2 {
        s.add("Frame", f, &[("Size", dims(1.0, 0.0, 0.0, 20.0))]);
    }
    assert_eq!(s.rects()[0], [0.0, 0.0, 50.0, 50.0]);
    s.add(
        "UISizeConstraint",
        f,
        &[("MaxSize", Value::Vector2(Vec2::new(f32::INFINITY, 30.0)))],
    );
    assert_eq!(s.rects()[0], [0.0, 0.0, 50.0, 30.0]);

    let mut s = Stage::new();
    let f = s.add("Frame", s.screen, &[("Size", dims(1.0, 0.0, 1.0, 0.0))]);
    s.add(
        "UIAspectRatioConstraint",
        f,
        &[("AspectRatio", number(1.0))],
    );
    assert_eq!(s.rects()[0], [0.0, 0.0, 600.0, 600.0]);
}

#[test]
fn scrolling_clips_and_draws_bar() {
    let mut s = Stage::new();
    let f = s.add(
        "ScrollingFrame",
        s.screen,
        &[
            ("Size", dims(0.0, 100.0, 0.0, 100.0)),
            ("CanvasSize", dims(0.0, 0.0, 0.0, 0.0)),
            ("AutomaticCanvasSize", item("Y")),
            ("CanvasPosition", Value::Vector2(Vec2::new(0.0, 1000.0))),
        ],
    );
    for y in [0.0, 180.0] {
        s.add(
            "Frame",
            f,
            &[
                ("Size", dims(1.0, 0.0, 0.0, 20.0)),
                ("Position", dims(0.0, 0.0, 0.0, y)),
            ],
        );
    }
    // Scrolled to the end: only the second child is visible, the bar is in the lower half.
    assert_eq!(
        s.rects(),
        [
            [0.0, 0.0, 100.0, 100.0],
            [0.0, 80.0, 100.0, 20.0],
            [88.0, 50.0, 12.0, 50.0]
        ]
    );
    s.dom
        .set(f, "CanvasPosition", Value::Vector2(Vec2::new(0.0, 90.0)));
    assert_eq!(s.rects()[1], [0.0, 90.0, 100.0, 10.0]);
}

#[test]
fn rotation_turns_children_around_parent() {
    let mut s = Stage::new();
    let f = s.add(
        "Frame",
        s.screen,
        &[
            ("Size", dims(0.0, 100.0, 0.0, 100.0)),
            ("Rotation", number(90.0)),
            ("ClipsDescendants", Value::Bool(true)),
        ],
    );
    s.add("Frame", f, &[("Size", dims(0.0, 20.0, 0.0, 20.0))]);
    let q = s.draw();
    assert_eq!(rect(&q[1]), [80.0, 0.0, 20.0, 20.0]);
    assert!((q[1].rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
}

#[test]
fn z_order_and_display_order() {
    let mut s = Stage::new();
    let size = |w| ("Size", dims(0.0, w, 0.0, 1.0));
    let a = s.add("Frame", s.screen, &[size(1.0), ("ZIndex", number(2.0))]);
    s.add("Frame", a, &[size(2.0), ("ZIndex", number(1.0))]);
    s.add("Frame", s.screen, &[size(3.0), ("ZIndex", number(1.0))]);
    let widths = |s: &mut Stage| s.draw().iter().map(|q| q.size.x).collect::<Vec<_>>();
    assert_eq!(widths(&mut s), [2.0, 3.0, 1.0]);
    s.dom.set(s.screen, "ZIndexBehavior", item("Sibling"));
    assert_eq!(widths(&mut s), [3.0, 1.0, 2.0]);

    let folder = s.dom.service("Workspace");
    let low = s.add("ScreenGui", folder, &[("DisplayOrder", number(-1.0))]);
    s.add("Frame", low, &[size(4.0)]);
    assert_eq!(widths(&mut s), [4.0, 3.0, 1.0, 2.0]);
    s.dom.set(low, "Enabled", Value::Bool(false));
    assert_eq!(widths(&mut s).len(), 3);
}

#[test]
fn borders_corners_and_strokes() {
    let mut s = Stage::new();
    let f = s.add(
        "Frame",
        s.screen,
        &[
            ("Size", dims(0.0, 100.0, 0.0, 50.0)),
            ("Position", dims(0.0, 10.0, 0.0, 10.0)),
            ("BorderSizePixel", number(2.0)),
        ],
    );
    let r = s.rects();
    assert_eq!(r[0], [8.0, 8.0, 104.0, 2.0]);
    assert_eq!(r.len(), 5);
    let corner = s.add(
        "UICorner",
        f,
        &[(
            "CornerRadius",
            Value::UDim(UDim {
                scale: 1.0,
                offset: 0.0,
            }),
        )],
    );
    let q = s.draw();
    assert_eq!((q.len(), q[0].corner_radius), (1, 25.0));
    s.dom.set(corner, "CornerRadius", px(8.0));
    s.add("UIStroke", f, &[("Thickness", number(3.0))]);
    let q = s.draw();
    assert_eq!(q.len(), 9);
    let key = q[1].texture.clone().unwrap();
    let ring = &s.assets.images[&key];
    let half = ring.width / 2;
    // One empty pixel, three stroke pixels, then the hole.
    let alphas = [0, 1, 3, 4, half].map(|x| pixel(ring, x, half)[3]);
    assert_eq!(alphas, [0, 255, 255, 0, 0]);
    // Shifted: its stroke image is reused.
    s.dom.set(f, "Position", dims(0.0, 33.0, 0.0, 40.0));
    assert_eq!(s.draw()[1].texture, Some(key));
    // Different radii per corner are baked.
    s.dom.set(corner, "TopLeftRadius", px(0.0));
    let q = s.draw();
    let shape = &s.assets.images[q[0].texture.as_ref().unwrap()];
    assert_eq!((pixel(shape, 1, 1)[3], pixel(shape, 100, 1)[3]), (255, 0));
}

fn keys(a: Color3, b: Color3) -> Value {
    Value::ColorSequence(vec![
        ColorKey {
            time: 0.0,
            color: a,
        },
        ColorKey {
            time: 1.0,
            color: b,
        },
    ])
}

#[test]
fn gradient_ramp_direction() {
    let mut s = Stage::new();
    let f = s.add("Frame", s.screen, &[("Size", dims(0.0, 100.0, 0.0, 50.0))]);
    let red = Color3::new(1.0, 0.0, 0.0);
    let g = s.add(
        "UIGradient",
        f,
        &[
            ("Color", keys(red, Color3::WHITE)),
            (
                "Transparency",
                Value::NumberSequence(vec![
                    NumberKey {
                        time: 0.0,
                        value: 0.0,
                        envelope: 0.0,
                    },
                    NumberKey {
                        time: 1.0,
                        value: 1.0,
                        envelope: 0.0,
                    },
                ]),
            ),
        ],
    );
    let q = s.draw();
    let i = &s.assets.images[q[0].texture.as_ref().unwrap()];
    assert_eq!((i.width, i.height), (1024, 1));
    assert_eq!(pixel(i, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(i, 1023, 0), [255, 255, 255, 0]);
    s.dom.set(g, "Rotation", number(90.0));
    let q = s.draw();
    let i = &s.assets.images[q[0].texture.as_ref().unwrap()];
    assert_eq!(
        (i.width, i.height, pixel(i, 0, 0)),
        (1, 1024, [255, 0, 0, 255])
    );
    s.dom.set(g, "Rotation", number(45.0));
    let q = s.draw();
    let i = &s.assets.images[q[0].texture.as_ref().unwrap()];
    assert_eq!(pixel(i, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(i, i.width - 1, i.height - 1)[3], 0);
    // The old image has been dropped.
    assert_eq!(s.assets.images.len(), 1);
}

#[test]
fn canvas_group_blends_as_one() {
    let mut s = Stage::new();
    let c = s.add(
        "CanvasGroup",
        s.screen,
        &[
            ("Size", dims(0.0, 40.0, 0.0, 40.0)),
            (
                "BackgroundColor3",
                Value::Color3(Color3::new(0.0, 0.0, 1.0)),
            ),
        ],
    );
    s.add(
        "Frame",
        c,
        &[
            ("Size", dims(0.0, 100.0, 0.0, 20.0)),
            (
                "BackgroundColor3",
                Value::Color3(Color3::new(1.0, 0.0, 0.0)),
            ),
        ],
    );
    // Without a group effect: drawn directly, children clipped.
    let q = s.draw();
    assert_eq!((q.len(), rect(&q[1])), (2, [0.0, 0.0, 40.0, 20.0]));
    s.dom.set(c, "GroupTransparency", number(0.25));
    let q = s.draw();
    assert_eq!((q.len(), q[0].color.w), (1, 0.75));
    let key = q[0].texture.clone().unwrap();
    let i = &s.assets.images[&key];
    let at = |x: i32, y: i32| {
        pixel(
            i,
            (x - q[0].position.x as i32) as u32,
            (y - q[0].position.y as i32) as u32,
        )
    };
    assert_eq!((at(5, 5), at(5, 30)), ([255, 0, 0, 255], [0, 0, 255, 255]));
    s.dom.set(c, "GroupTransparency", number(0.5));
    assert_eq!(s.draw()[0].texture, Some(key));
    s.dom.set(c, "Rotation", number(30.0));
    let q = s.draw();
    assert_eq!(q.len(), 1);
    assert!((q[0].rotation - 30f32.to_radians()).abs() < 1e-5);
}

#[test]
fn rounded_child_is_clipped_by_parent() {
    let mut s = Stage::new();
    let f = s.add(
        "Frame",
        s.screen,
        &[
            ("Size", dims(0.0, 50.0, 0.0, 50.0)),
            ("BackgroundTransparency", number(1.0)),
            ("ClipsDescendants", Value::Bool(true)),
        ],
    );
    let c = s.add("Frame", f, &[("Size", dims(0.0, 100.0, 0.0, 50.0))]);
    s.add("UICorner", c, &[]);
    let q = s.draw();
    assert_eq!((q.len(), rect(&q[0])), (1, [0.0, 0.0, 50.0, 50.0]));
    let i = &s.assets.images[q[0].texture.as_ref().unwrap()];
    assert_eq!((pixel(i, 0, 0)[3], pixel(i, 49, 0)[3]), (0, 255));
}

fn with_image(s: &mut Stage) -> Id {
    let image = ImageData {
        width: 20,
        height: 10,
        rgba: vec![255; 800],
        srgb: true,
    };
    s.assets.images.insert("g.png".into(), Arc::new(image));
    s.add(
        "ImageLabel",
        s.screen,
        &[
            ("Size", dims(0.0, 100.0, 0.0, 100.0)),
            ("Image", text("g.png")),
            ("BackgroundTransparency", number(1.0)),
        ],
    )
}

#[test]
fn image_scale_types() {
    let mut s = Stage::new();
    let i = with_image(&mut s);
    s.dom.set(i, "ScaleType", item("Fit"));
    assert_eq!(s.rects(), [[0.0, 25.0, 100.0, 50.0]]);
    s.dom.set(i, "ScaleType", item("Crop"));
    let q = s.draw();
    assert_eq!(rect(&q[0]), [0.0, 0.0, 100.0, 100.0]);
    // A 10x10 piece in the middle, minus half a texel on each side.
    assert!((q[0].uv - Vec4::new(5.5 / 20.0, 0.05, 9.0 / 20.0, 0.9)).length() < 1e-5);
    s.dom.set(i, "ScaleType", item("Tile"));
    s.dom.set(i, "TileSize", dims(0.0, 40.0, 0.5, 0.0));
    assert_eq!(s.draw()[0].uv, Vec4::new(0.0, 0.0, 2.5, 2.0));
    s.dom
        .set(i, "ImageRectSize", Value::Vector2(Vec2::splat(5.0)));
    assert_eq!(s.draw().len(), 6);
    s.dom.set(i, "ImageRectSize", Value::Vector2(Vec2::ZERO));
    s.dom.set(i, "ScaleType", item("Slice"));
    s.dom
        .get_mut(i)
        .unwrap()
        .attributes
        .insert("SliceCenter".into(), text("4,3,16,7"));
    let r = s.rects();
    assert_eq!(r.len(), 9);
    assert_eq!(
        (r[0], r[4], r[8]),
        (
            [0.0, 0.0, 4.0, 3.0],
            [4.0, 3.0, 92.0, 94.0],
            [96.0, 97.0, 4.0, 3.0]
        )
    );
    s.dom.set(i, "Image", text("rbxassetid://1"));
    assert!(s.draw().is_empty());
    s.draw();
    assert_eq!(s.gui.warnings().len(), 1);
}

#[test]
fn text_layout_and_typing() {
    let mut s = Stage::new();
    if !s.has_font() {
        return;
    }
    let l = s.add(
        "TextLabel",
        s.screen,
        &[
            ("Size", dims(0.0, 200.0, 0.0, 100.0)),
            ("BackgroundTransparency", number(1.0)),
            ("Text", text("Halo earth")),
            ("TextSize", number(20.0)),
        ],
    );
    let q = s.draw();
    assert_eq!(q.len(), 9);
    let ink = q
        .iter()
        .map(canvas::bounds)
        .reduce(|a, b| a.union(&b))
        .unwrap();
    assert!(
        (ink.center() - Vec2::new(100.0, 50.0)).abs().max_element() < 6.0,
        "{ink:?}"
    );
    let key = q[0].texture.clone();
    s.dom.set(l, "MaxVisibleGraphemes", number(5.0));
    let q = s.draw();
    // "Halo " = four drawn letters, and the atlas need not be published again.
    assert_eq!((q.len(), q[0].texture.clone()), (4, key));
    s.dom.set(l, "MaxVisibleGraphemes", number(-1.0));
    s.dom.set(l, "TextXAlignment", item("Right"));
    s.dom.set(l, "TextYAlignment", item("Bottom"));
    let q = s.draw();
    let last = canvas::bounds(q.last().unwrap());
    assert!(last.max.x > 194.0 && last.max.x < 203.0 && last.max.y > 90.0 && last.max.y < 101.0);
    // Faded with a stroke: one image for the stroke.
    s.add(
        "UIStroke",
        l,
        &[("Thickness", number(2.0)), ("Transparency", number(0.5))],
    );
    assert_eq!(s.draw().len(), 10);
}

#[test]
fn text_scaled_wrapped_truncated_and_automatic() {
    let mut s = Stage::new();
    if !s.has_font() {
        return;
    }
    let l = s.add(
        "TextLabel",
        s.screen,
        &[
            ("Size", dims(0.0, 300.0, 0.0, 40.0)),
            ("BackgroundTransparency", number(1.0)),
            ("Text", text("Big")),
            ("TextScaled", Value::Bool(true)),
        ],
    );
    let height = |q: &[UiQuad]| q.iter().map(|q| q.size.y).fold(0.0, f32::max);
    let big = height(&s.draw());
    assert!(big > 24.0 && big < 42.0, "{big}");
    s.add("UITextSizeConstraint", l, &[("MaxTextSize", number(10.0))]);
    assert!(height(&s.draw()) < 12.0);

    s.dom.set(l, "TextScaled", Value::Bool(false));
    s.dom.set(l, "TextSize", number(20.0));
    s.dom.set(
        l,
        "Text",
        text("one two three four five six seven eight nine ten"),
    );
    s.dom.set(l, "TextWrapped", Value::Bool(true));
    s.dom.set(l, "Size", dims(0.0, 100.0, 0.0, 40.0));
    let q = s.draw();
    // Only two lines fit.
    let area = q
        .iter()
        .map(canvas::bounds)
        .reduce(|a, b| a.union(&b))
        .unwrap();
    assert!(area.max.y <= 42.0 && area.max.x <= 102.0, "{area:?}");
    let whole = q.len();
    s.dom.set(l, "TextTruncate", item("AtEnd"));
    assert!(s.draw().len() <= whole + 1);

    s.dom.set(l, "TextTruncate", item("None"));
    s.dom.set(l, "BackgroundTransparency", number(0.0));
    s.dom.set(l, "Size", dims(0.0, 100.0, 0.0, 0.0));
    s.dom.set(l, "AutomaticSize", item("Y"));
    let tall = s.rects()[0][3];
    assert!(tall >= 100.0 && (tall % 20.0).abs() < 1.1, "{tall}");
    s.dom.set(l, "TextWrapped", Value::Bool(false));
    s.dom.set(l, "AutomaticSize", item("XY"));
    s.dom.set(l, "Size", dims(0.0, 0.0, 0.0, 0.0));
    let r = s.rects()[0];
    assert!(r[2] > 300.0 && (r[3] - 20.0).abs() < 1.1, "{r:?}");
}

#[test]
fn moving_text_is_not_snapped() {
    let mut s = Stage::new();
    if !s.has_font() {
        return;
    }
    let l = s.add(
        "TextLabel",
        s.screen,
        &[
            ("Size", dims(0.0, 200.0, 0.0, 50.0)),
            ("BackgroundTransparency", number(1.0)),
            ("Text", text("A")),
            ("TextXAlignment", item("Left")),
        ],
    );
    let x = |s: &mut Stage| s.draw()[0].position.x.fract();
    assert_eq!(x(&mut s), 0.0);
    s.dom.set(l, "Position", dims(0.0, 10.4, 0.0, 0.0));
    assert_ne!(x(&mut s), 0.0);
    assert_eq!(x(&mut s), 0.0);
}

#[test]
fn rich_text_colors_and_gradient_text() {
    let mut s = Stage::new();
    if !s.has_font() {
        return;
    }
    let l = s.add(
        "TextLabel",
        s.screen,
        &[
            ("Size", dims(0.0, 200.0, 0.0, 50.0)),
            ("BackgroundTransparency", number(1.0)),
            ("RichText", Value::Bool(true)),
            ("TextSize", number(24.0)),
            ("Text", text("A<font color='#FF0000'>B</font><u>C</u>")),
        ],
    );
    let q = s.draw();
    assert_eq!(q.len(), 4);
    assert_eq!(q[1].color, Vec4::new(1.0, 0.0, 0.0, 1.0));
    s.add(
        "UIGradient",
        l,
        &[("Color", keys(Color3::WHITE, Color3::new(0.0, 0.0, 1.0)))],
    );
    assert_eq!(s.draw().len(), 1);
    s.dom.set(l, "Text", text("<b>broken"));
    assert_eq!(s.draw().len(), 1);
    assert!(s.gui.warnings().iter().any(|w| w.contains("RichText")));
}

#[test]
fn billboard_follows_camera() {
    let mut s = Stage::new();
    let ws = s.dom.service("Workspace");
    let cam = s.add("Camera", ws, &[("FieldOfView", number(90.0))]);
    s.dom.set(ws, "CurrentCamera", Value::Ref(Some(cam)));
    let place = |x, y, z| Value::CFrame(Affine3A::from_translation(Vec3::new(x, y, z)));
    let part = s.add("Part", ws, &[("CFrame", place(0.0, 0.0, -10.0))]);
    let b = s.add(
        "BillboardGui",
        part,
        &[
            ("Size", dims(2.0, 0.0, 0.0, 30.0)),
            ("StudsOffset", Value::Vector3(Vec3::Y)),
            ("AlwaysOnTop", Value::Bool(true)),
        ],
    );
    s.add("Frame", b, &[("Size", dims(1.0, 0.0, 1.0, 0.0))]);
    // At a distance of 10 studs and fov 90: 30 pixels per stud.
    assert_eq!(s.rects(), [[370.0, 255.0, 60.0, 30.0]]);
    s.dom.set(b, "MaxDistance", number(5.0));
    assert!(s.draw().is_empty());
    s.dom.set(b, "MaxDistance", number(100.0));
    s.dom.set(part, "CFrame", place(0.0, 0.0, 10.0));
    assert!(s.draw().is_empty());
}

#[test]
fn strange_input_does_not_panic() {
    let mut s = Stage::new();
    let nan = f32::NAN;
    for class in [
        "Frame",
        "TextLabel",
        "ImageLabel",
        "CanvasGroup",
        "ScrollingFrame",
    ] {
        let id = s.add(
            class,
            s.screen,
            &[
                ("Size", dims(1e30, nan, -5.0, 1e30)),
                ("Position", dims(nan, 0.0, 1e38, 0.0)),
                ("Rotation", number(f64::NAN)),
                ("TextSize", number(f64::INFINITY)),
                ("GroupTransparency", number(0.5)),
                ("CanvasSize", dims(1e30, 0.0, 1e30, 0.0)),
            ],
        );
        s.add("UICorner", id, &[("CornerRadius", px(f32::INFINITY))]);
        s.add("UIStroke", id, &[("Thickness", number(1e9))]);
        s.add("UIScale", id, &[("Scale", number(-3.0))]);
        let g = s.add(
            "UIGradient",
            id,
            &[("Rotation", number(1e20)), ("Scale", number(0.0))],
        );
        s.dom.set(g, "Color", Value::ColorSequence(vec![]));
        let list = s.add("UIListLayout", id, &[("Padding", px(-1e9))]);
        s.dom.set(list, "HorizontalFlex", item("Fill"));
        s.add("Frame", id, &[("Size", dims(1.0, 0.0, 1.0, 0.0))]);
    }
    s.draw();
    for id in s.dom.descendants(s.screen) {
        s.dom.set(id, "Size", dims(0.0, 5000.0, 0.0, 9000.0));
        s.dom.set(id, "Scale", number(1.3));
    }
    s.draw();

    // Very deep nesting must not exhaust the stack.
    let mut s = Stage::new();
    let mut at = s.screen;
    for _ in 0..3000 {
        at = s.add(
            "Frame",
            at,
            &[
                ("Size", dims(1.0, 0.0, 1.0, 0.0)),
                ("AutomaticSize", item("XY")),
            ],
        );
    }
    s.draw();
    assert!(!s.gui.warnings().is_empty());
}
