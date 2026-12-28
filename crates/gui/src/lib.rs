//! ScreenGui, BillboardGui, and text -> `UiQuad`.
//!
//! What is drawn: every `ScreenGui` under StarterGui, Players, or Workspace, and every
//! `BillboardGui` there. There is no Roblox top bar, so `IgnoreGuiInset` has no effect: (0, 0) is
//! always the top left of the video.
//!
//! Additions beyond Roblox:
//! - the `FontFile` attribute (String) on text objects: a .ttf/.otf path relative to `set_folder`;
//! - `FontFace` may be a String "GothamSSm, Bold, Italic";
//! - the `SliceCenter` attribute (String "x0,y0,x1,y1") because `Value` has no Rect.

mod atlas;
mod billboard;
mod canvas;
mod fonts;
mod letters;
mod paint;
mod picture;
#[cfg(test)]
mod tests;
mod text;
mod tree;

use canvas::Rect;
use panggung_core::glam::{Affine2, Vec2, Vec3};
use panggung_core::{Assets, Dom, Id, UiQuad};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Each message is delivered only once.
#[derive(Default)]
struct Warnings {
    seen: HashSet<String>,
    fresh: Vec<String>,
}

impl Warnings {
    fn once(&mut self, message: String) {
        if !self.seen.contains(&message) {
            self.seen.insert(message.clone());
            self.fresh.push(message);
        }
    }
}

/// Keeps fonts, the letter atlas, and computed images between frames.
#[derive(Default)]
pub struct Gui {
    fonts: fonts::Fonts,
    atlas: atlas::Atlas,
    baked: paint::Baked,
    warnings: Warnings,
    places: HashMap<Id, Vec3>,
}

impl Gui {
    pub fn new() -> Self {
        Self::default()
    }

    /// The project folder, where the `FontFile` attribute is looked up. Without it the working
    /// folder is used.
    pub fn set_folder(&mut self, folder: impl Into<PathBuf>) {
        self.fonts.folder = folder.into();
    }

    /// New warnings since the last call; each message appears only once.
    pub fn warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings.fresh)
    }

    /// All GUI in the current state of `dom`, ordered from the back. The images it needs (letter
    /// atlas, gradients, CanvasGroup) are put into `assets` and dropped again automatically when
    /// unused, so the result must be drawn before the next `layout`.
    pub fn layout(&mut self, dom: &Dom, assets: &mut Assets, size: (u32, u32)) -> Vec<UiQuad> {
        let screen = Rect::new(Vec2::ZERO, Vec2::new(size.0 as f32, size.1 as f32));
        let mut now = HashMap::new();
        let mut out = vec![];
        for (gui, area) in self.roots(dom, screen) {
            let mut cx = tree::Ctx {
                dom,
                fonts: &mut self.fonts,
                warn: &mut self.warnings,
                depth: 0,
            };
            let nodes = tree::build(&mut cx, gui, area);
            let mut painter = paint::Painter {
                dom,
                assets,
                fonts: &mut self.fonts,
                atlas: &mut self.atlas,
                baked: &mut self.baked,
                warn: &mut self.warnings,
                screen,
                global: dom.enum_name(gui, "ZIndexBehavior") != "Sibling",
                before: &self.places,
                now: &mut now,
                undo: (Affine2::IDENTITY, 0.0),
            };
            let clips =
                dom.get(gui).class == "BillboardGui" && dom.bool(gui, "ClipsDescendants", false);
            let clip = if clips {
                screen.intersect(&area)
            } else {
                screen
            };
            out.extend(painter.all(&nodes, clip));
        }
        self.places = now;
        self.baked.sweep(assets);
        self.atlas.publish(assets, &mut out);
        out
    }

    /// Active GUIs with their rectangles: billboards from the farthest, then ScreenGuis by
    /// DisplayOrder.
    fn roots(&mut self, dom: &Dom, screen: Rect) -> Vec<(Id, Rect)> {
        let mut screens = vec![];
        let mut boards = vec![];
        let camera = billboard::camera(dom);
        let holders = dom.get(dom.root()).children.iter().filter(|c| {
            matches!(
                dom.get(**c).class.as_str(),
                "StarterGui" | "Players" | "Workspace"
            )
        });
        for id in holders.flat_map(|h| dom.descendants(*h)) {
            let class = dom.get(id).class.as_str();
            if !matches!(class, "ScreenGui" | "BillboardGui" | "SurfaceGui")
                || !dom.bool(id, "Enabled", true)
            {
                continue;
            }
            match class {
                "ScreenGui" => {
                    screens.push((tree::finite(dom, id, "DisplayOrder", 0.0) as i64, id));
                }
                "BillboardGui" => {
                    if !dom.bool(id, "AlwaysOnTop", false) {
                        self.warnings.once(format!(
                            "BillboardGui {} is drawn on top of the scene even though AlwaysOnTop = false; objects in front do not cover it",
                            dom.full_name(id)
                        ));
                    }
                    if let Some((area, depth)) = billboard::project(dom, id, &camera, screen.size())
                    {
                        boards.push((depth, id, area));
                    }
                }
                _ => self.warnings.once(format!(
                    "SurfaceGui is not supported yet ({}); use Decal, Texture, or BillboardGui",
                    dom.full_name(id)
                )),
            }
        }
        boards.sort_by(|a, b| b.0.total_cmp(&a.0));
        screens.sort_by_key(|(order, _)| *order);
        boards
            .into_iter()
            .map(|(_, id, area)| (id, area))
            .chain(screens.into_iter().map(|(_, id)| (id, screen)))
            .collect()
    }
}
