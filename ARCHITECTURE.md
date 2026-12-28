# Architecture

`voidcam` is a headless 3D camera: it plays Roblox-style scenes and records them to MP4. Its users are AI agents.
The goal: as easy as Roblox Studio, as complete as Blender, lightweight, with results on par with professional work.

## Binding decisions
- Empty like a freshly installed Blender: **no style presets, sample scenes, or bundled assets**.
- Automatic rigging is not done yet. Bones from a GLB, Motor6D, and Bones made by scripts are supported.
- Headless: needs no screen and no Roblox Studio, does not contact the internet while running.
- An unsupported feature must give a clear message, never be silently ignored.
- License MIT OR Apache-2.0. Do not copy GPL code.
- Scene time is virtual: `t = frame_number / fps`. No crate reads the system clock for scene content.
- The result must be the same on every run: all randomness uses a fixed seed.

## The flow of one frame
`script.step(t, dt)` -> `sim.step(&mut dom, ..)` -> `sim.extract(..)` + `gui.layout(..)` -> `render` -> `video`

All of it is tied together in `cli/src/scene.rs` (`Player`). With motion blur N, that sequence repeats N times per frame over a 180 degree
shutter; the last sample is always exactly at `frame / fps`. `record` runs the scene and GPU on one thread and ffmpeg on another, with a
queue of 3 frames. Ctrl+C, closing the terminal window, and MCP cancellation (`cli/src/cancel.rs`) are checked at every sample, and then
`Recorder` is dropped so that its temporary files are removed. `Recorder` also polls that flag itself while waiting for ffmpeg and mixing
sound.

## Crates and public API (do not change signatures without a strong reason)
| Crate | Content |
|---|---|
| `core` | `Value`, `Dom`, `FrameScene`, `Assets`, `Error`. Shared by all; add what is needed, do not change what exists |
| `io` | Reading and writing files |
| `model` | Basic shapes and modeling tools |
| `sim` | Joints, bones, clips, particles, trails, beams, lights -> `FrameScene` |
| `gui` | ScreenGui and text -> `UiQuad` |
| `script` | Luau and the Roblox-style API |
| `render` | Headless wgpu |
| `video` | Encoder and sound mixing through ffmpeg |
| `cli` | The `voidcam` command, MCP server, documentation for AI (`docs/`), scene checks |

```rust
// core
Dom, Instance, Value, Assets, FrameScene, SoundCue, Error, Result // `Draw.id` = source part; `Dom::iter()` = all instances, also without a parent

// io
pub fn load(path: &Path, dom: &mut Dom, assets: &mut Assets) -> Result<Loaded>; // .rbxlx .rbxl .rbxm .rbxmx .glb .gltf
pub struct Loaded { pub roots: Vec<Id>, pub warnings: Vec<String> }  // roots have no parent yet; the services of a place are merged into Dom, so usually empty
pub fn save(path: &Path, dom: &Dom, roots: &[Id]) -> Result<Vec<String>>; // .rbxlx .rbxl .rbxm .rbxmx; roots may be `dom.root()`; returns warnings
pub fn load_image(path: &Path, srgb: bool, assets: &mut Assets) -> Result<AssetKey>; // png jpg webp

// model (full list at the start of crates/model/src/lib.rs)
pub fn shape(name: &str) -> Option<MeshData>; pub fn shape_names() -> &'static [&'static str]; // asset key "shape:<name>"
pub struct EditMesh; // from_mesh, build, and all modeling tools
pub fn bezier / catmull_rom / resample

// sim
pub struct Simulator; impl Simulator {
  pub fn new() -> Self;
  pub fn step(&mut self, dom: &mut Dom, assets: &Assets, time: f64, dt: f64); // only `dt` is used; 0 for the first frame
  pub fn extract(&mut self, dom: &Dom, assets: &mut Assets) -> FrameScene; // field `ui` is empty
  pub fn warnings(&mut self) -> Vec<String>; } // each message only once

// gui
pub struct Gui; impl Gui {
  pub fn new() -> Self;
  pub fn set_folder(&mut self, folder: impl Into<PathBuf>); // where the FontFile attribute is looked up
  pub fn layout(&mut self, dom: &Dom, assets: &mut Assets, size: (u32, u32)) -> Vec<UiQuad>; // draw before the next `layout`
  pub fn warnings(&mut self) -> Vec<String>; }

// script
pub struct Shared { pub dom: Dom, pub assets: Assets, pub sounds: Vec<SoundCue>, pub folder: PathBuf }
pub struct Options { pub fps: u32, pub size: (u32, u32) }
pub struct Runtime; impl Runtime {
  pub fn new(shared: Rc<RefCell<Shared>>, options: Options) -> Result<Self>; // load a place BEFORE this so that its camera is used
  pub fn run(&mut self, name: &str, source: &str) -> Result<()>;       // run a script up to its first yield
  pub fn run_dom_scripts(&mut self) -> Result<()>;                       // active Scripts and `Playing` Sounds of a loaded place
  pub fn step(&mut self, time: f64, dt: f64) -> Result<bool>;            // false = finished; Err = errors in this frame, the scene may continue
  pub fn duration(&self) -> Option<f64>;                                 // Stage.Duration
  pub fn motion_blur(&self) -> Option<u32>;                             // Stage.MotionBlur, read before each frame
  pub fn take_output(&mut self) -> Vec<String>; }                        // print; warnings are prefixed with "[warning] "

// render
pub struct Samples { pub msaa: u32 /* 1 or 4 */ }
pub enum Pixels { Nv12 /* BT.709 limited */, Rgba }
pub struct Renderer; impl Renderer {
  pub fn new(width: u32, height: u32, samples: Samples) -> Result<Self>; // fallback: WARP / lavapipe
  pub fn adapter(&self) -> String;
  pub fn draw(&mut self, scene: &FrameScene, assets: &Assets, weight: f32) -> Result<()>; // once per blur sample, weights sum to 1
  pub fn finish(&mut self, format: Pixels) -> Result<&[u8]>;                // synchronous
  pub fn finish_queued(&mut self, format: Pixels) -> Result<Option<&[u8]>>; // the frame from two steps earlier; used by `record`
  pub fn flush(&mut self, format: Pixels) -> Result<Option<&[u8]>>;         // after the last frame, until None
  pub fn warnings(&mut self) -> Vec<String>; }

// video
pub enum Quality { Draft, High, Max }
pub fn probe(size: (u32, u32), fps: u32, quality: Quality) -> Result<(String, &'static str)>; // ffmpeg version, encoder
pub struct Recorder; impl Recorder {
  pub fn new(out: &Path, size: (u32, u32), fps: u32, quality: Quality, cancelled: fn() -> bool) -> Result<Self>;
  pub fn encoder(&self) -> &str;
  pub fn frame(&mut self, nv12: &[u8]) -> Result<()>;
  pub fn finish(self, sounds: &[SoundCue]) -> Result<Report>; }          // use Report.path and show Report.warnings
pub mod synth;                                                            // sound effects; used by the Luau global `Synth`
```

## Data conventions in `Dom`
- Property names use the public Roblox spelling: `Size` `CFrame` `Color` `Transparency` `Material` `Shape` `Anchored`. `io` translates internal names (`size`, `Color3uint8`, `shape`).
- `MeshPart.MeshId`, `*.TextureID`, `Decal.Texture`, `Animation.AnimationId`, `ParticleEmitter.Texture`: a String holding an `AssetKey` or file path. `rbxassetid://` is not downloaded: warn once and draw a box the size of `Size`.
- Meshes are in their original space; `Draw.transform` scales the mesh's bounding box to `Size`, centered on `CFrame`. Skinned meshes are not scaled per part.
- PBR materials go through a `SurfaceAppearance` child (`ColorMap`, `NormalMap`, `MetalnessMap`, `RoughnessMap`) and the additional properties `Roughness`, `Metalness`, `Emissive` (Color3), `EmissiveStrength`, `SurfaceMap` (glTF layout), `EmissiveMap`, `DoubleSided`, `AlphaCutoff`, `Unlit`. `EmissiveStrength` = 1 on a `SurfaceAppearance` is Studio's default and on its own does not mean emitting.
- The same image can be used as color and as data: its data version is registered as `<text>#data`. Look images up through `Assets::image_for(property, text)`.
- Joints: `Motor6D`/`Weld`: `Part1.CFrame = Part0.CFrame * C0 * Transform * C1^-1`. `WeldConstraint` locks the offset when it first becomes active, and locks it again when the number `_Lock` changes (raised by `Model:ScaleTo`). `AnimationConstraint` uses Attachment0/1.
- `Bone`: `CFrame` = rest position relative to its parent, `Transform` = animation. The inverse bind is stored in the attribute `InverseBind` (CFrame) and the mesh's bone order in the attribute `Joints` on the MeshPart (a String of names separated by newlines).
- `Animator:LoadAnimation()` creates an `AnimationTrack` instance under the Animator. `script` advances `TimePosition` and `WeightCurrent`; `sim` reads `AnimationId`, `TimePosition`, `WeightCurrent`, `Priority`, `IsPlaying` and fills in `Transform`.
- `ParticleEmitter:Emit(n)` adds to the Number property `_Emit`; `:Clear()` sets `_Clear = true`. `sim` empties both after use. The same goes for `Trail:Clear()`.
- `IKControl` is computed by `sim` after animation clips.
- Active camera: `Workspace.CurrentCamera` (`CFrame`, `FieldOfView` vertical, in degrees).

### Values without a type of their own
- `Rect` (`SliceCenter`) is stored as the String `"x0, y0, x1, y1"`, `FontFace` as `"family, Bold, Italic"`. `Font` (Enum) wins over `FontFace`.
- Tags: the String property `Tags`, one tag per line. `_name` = a one-time command or internal state, not copied by `Clone`.

### Clips and asset keys
- `clip:` (from scripts) = `Transform` values. Other prefixes, for example `glb:`, = the full position relative to the parent. The suffix `@x<scale>` = a copy for a scaled model.
- `shape:` is filled in by `cli` before a scene is loaded. `sim:` belongs to `sim`, `gui:` to `gui`, `edit:` are meshes made by scripts. `script` drops old `edit:` meshes
  that no instance refers to on `UpdatePart`; `render` releases GPU contents whose key is gone from `Assets`.
- `script` triggers a Luau GC after every 64 MB of new meshes, because the contents of `EditMesh` and `Assets` are invisible to the GC.
- `glb:<path>#mesh0.1`, `#image2`, `#anim0`. In a Roblox file the path is relative to that file and the GLB is loaded again.

### Shapes and axes
- `shape:Cylinder` lies along X, `Wedge` is tall at +Z, the peak of `CornerWedge` is at (+X, +Y, -Z). `EditMesh::cylinder` and its relatives stand along Y.
- GLB: 1 meter = 1 stud (or `StudsPerMeter` in `extras`), its front +Z is turned to -Z. Still nodes = `Anchored` parts; those with bones or animation = `Bone`s
  under `RootPart`.

### Decals and Textures
- The mesh `sim:decal:<mesh>:<face>` has UV 0..1; its tiling, offset, and rotation are in `Material.uv`, so no meshes are added.
- On a mesh with its own UVs, a decal uses the mesh and transform of its body with `Material.layer = true`, directly after its body in
  `FrameScene.draws` and sorted by `ZIndex`. The renderer draws it after the body.

### Physics
- Parts that are not `Anchored` and have no Motor6D/Humanoid are rigid bodies. A `CFrame` set by a script every frame beats gravity.
- A part that is anchored while moving loses its remaining velocity; a velocity set afterwards makes it a conveyor belt.
- There are two density tables and they must match: `density` in `script/src/virtuals.rs` and `substance` in `sim/src/physics/mod.rs`.

### Light and color in `FrameScene`
- All colors are linear, alpha is not premultiplied. `sun_color` is divided by pi in the shader (3 = roughly full white); `Light.color` and `ambient` are not.
- `rotation` is in radians, positive clockwise. `uv` = top left corner + size. `Sprite.stretch` is a direction only. Normal maps are OpenGL style.
- Lamp shadows, ambient occlusion, reflections, and beams are off by default and must then leave every pixel unchanged: `render`
  compiles them into a separate shader variant (`Extra`) and creates their textures on first use. Lamp maps and the half-size
  depth use reversed depth; the sun's shadow maps do not.
- NaN in the camera, objects, lights, particles, ribbons, or UI is an error in `draw`.

### Sound and files
- `SoundCue.path` has already been limited to the project folder by `script`. Its times count from the start of the scene; `record --from` shifts them.
- `Synth` only writes to `<project>/synth/` and overwrites its contents.
- ffmpeg is looked up in `VOIDCAM_FFMPEG`, next to the exe, then in PATH. A GPU encoder that works is remembered in the user's cache folder (`voidcam/encoder.txt`);
  a CPU choice is valid for only one hour.
- ffmpeg decodes sounds to PCM and `video/src/mix.rs` adds them up in blocks of 10 seconds. A tweened volume produces one cue per frame, so the
  cost must not depend on the number of cues.

### Known limits
The list for users is in `crates/cli/docs/limits.md` and must be kept up to date. Those that matter only to developers:
- The visual constants (sun, ambient, fog, bloom, Neon, material patterns, Fire/Smoke/Sparkles) were made without looking at images and need tuning.
- The direction of `ShapeInOut`/`ShapePartial`, the orientation of a Beam without `FaceCamera`, the direction of a Decal on Top/Bottom, and the friction table have not been compared with Roblox.
- `ScaleTo` every frame on an animated model stores one copy of the clip per scale.
- `rbx_binary` can allocate up to 4 GB of memory for a deliberately corrupted `.rbxm`.
- If the process is killed while recording, or a single frame takes longer than 5 seconds while the terminal window is closed,
  `.voidcam-<pid>-<n>.*` is left in the output folder.
- The order of Luau tables keyed by Instance depends on memory addresses (`hashpointer` in the VM), so it differs per process. It cannot be fixed
  without changing the VM; it is documented for users in `docs/language.md`.

## Code style
Rust edition 2024, no `unsafe` unless a library or the system forces it (`cancel.rs`). Small and direct code, comments only for reasons the code cannot show.
Comments and user messages are in English. `cargo clippy --workspace --all-targets` must be clean.
The ```` ```luau ```` samples in `crates/cli/docs` are run by a test and must not give errors or warnings.
