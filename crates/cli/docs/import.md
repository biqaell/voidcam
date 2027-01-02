# Loading GLB files, Roblox files, images, and sounds

```text
local chair = Stage:Import("assets/chair.glb")
chair:PivotTo(CFrame.new(0, 0, -5))
chair.Parent = workspace
```

`Stage:Import` returns a single Model without a Parent. All files must be inside the project folder. Online assets
(`rbxassetid://`, `https://`) are never downloaded: save the files first.

## GLB and glTF
- 1 meter = 1 stud. If it is too small, use `model:ScaleTo(3)`, or set `StudsPerMeter` in the scene's `extras`.
- The front of the model (+Z in glTF) becomes -Z, so `LookVector` is right.
- Still objects: a `Model` with `MeshPart`s that are already `Anchored`.
- With bones or animation: an invisible `RootPart` that contains `Bone`s; move the model or the Bones, not its MeshParts.
- Clips are in `model.AnimationController`:
```text
local animator = robot.AnimationController.Animator
local walk = animator:LoadAnimation(robot.AnimationController.Walk)   -- the clip name from the file
walk.Looped = true
walk:Play()
```
- See the names of nodes, bones, and clips with `voidcam tree assets/robot.glb`.
- Supported: PBR materials, png/jpg textures, normal maps, emissive, alpha, unlit, vertex colors, skins, clips.
- Not available yet (with a warning or error): cameras and lights from the file, Draco/meshopt compression, KTX2
  textures, occlusion maps, more than 4 bones per vertex. Export from Blender without compression.

## Shape keys driven by Luau

Morph targets with position or normal deltas are loaded on MeshParts. Set attributes
`Morph1`, `Morph2`, and so on to drive targets in glTF order. `MorphCount` identifies
the available channels and mesh- or node-level default weights are loaded. Animate those attributes from
Luau or load a glTF weight animation with Animator. STEP, LINEAR and CUBICSPLINE
samplers participate in track priority and blend against the underlying pose.
Position deltas are applied before skinning.
When the mesh exports `extras.targetNames`, Voidcam creates FaceControls on the
MeshPart and maps properties with matching names (for example `JawDrop`).
These controls add to clip weights. Names beyond Roblox's property list still work
with the numeric morph attributes.
Precise mesh rays follow the same resulting surface. The example maps named jaw
and brow controls through `face_controls.luau` so speech and expression can coexist.

Keep expressive meshes small for previews. The current implementation evaluates
changed weights on the CPU and replaces the vertex buffer for that MeshPart.
See `examples/production/morph_probe.luau` for a morph and bone pose on the same mesh.

## Roblox files
- `.rbxm` and `.rbxmx` through `Stage:Import`; `.rbxl` and `.rbxlx` are opened directly as scenes.
- Active Scripts and LocalScripts inside a model start when the model enters `workspace`, as in Roblox. Those in
  `ReplicatedStorage` or `ServerStorage` wait until they are copied out. Remove game scripts you do not need.
- Meshes, textures, and animations with `rbxassetid://` are not included; their parts become boxes with a warning.
- `voidcam convert model.glb model.rbxmx` changes the format (experimental). The result points to the original GLB rather than
  copying it: keep the GLB in the same folder. Meshes and clips made by scripts are not saved. Results from a GLB do not show
  their meshes in Roblox Studio yet.

## Images, sounds, and fonts
Set the property to a path relative to the project folder, for example `decal.Texture = "assets/poster.png"`,
`sound.SoundId = "assets/door.wav"`, or the attribute `FontFile = "assets/title.ttf"` on a TextLabel.
