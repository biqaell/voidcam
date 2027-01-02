# What does not exist yet, and what to use instead

Read this before planning a scene. Most entries in the table give a warning or an error in `check`. Lamps
that get no shadow because there are too many are only warned about by `shot` and `record`.

| Not available yet | Instead |
|---|---|
| `rbxassetid://`, downloads of any kind | Save the file in the project folder |
| Arbitrary automatic rigging and built-in characters | T-pose and open A-pose biped fitting helper, rigged GLB, or your own Motor6D/Bone |
| `UnionOperation` and bundle-only Terrain and custom Terrain material slots | `Mesh:Boolean`, local places with inline voxel data, authored Terrain fills or heightfield meshes |
| Shadows from `SurfaceLight` | `SpotLight` or `PointLight` with `Shadows = true` (topic `lighting`) |
| Cubemaps, reflections of things outside the picture | The `Reflections` attribute mirrors what is on screen (topic `lighting`); the rest shows the sky |
| Skybox images, clouds, sun rays | Gradient sky, `Atmosphere`, particles, a large `Unlit` mesh |
| Hinges, springs, ropes, `BodyMover` | `Timeline`, Motor6D, `AssemblyLinearVelocity` |
| `Touched` | Poll `workspace:GetPartsInPart` each step, or sweep fast probes using `Shapecast` |
| Clothing (`Shirt`, `Pants`), `Explosion`, `Clouds`, adornments | Your own textures, particles |
| `SurfaceGui`, `ViewportFrame`, `VideoFrame` | `Decal`, `Texture`, `BillboardGui` |
| Spatial occlusion, HRTF and `SoundEffect` | Camera-relative balance via `SpatialSound`; `Reverb` in `Synth` |
| FaceControls on Roblox heads without GLB targets | Map GLB target names to FaceControls or drive MeshPart morph attributes |
| Live device events inside the renderer, full Roblox multiplayer or `DataStore` | Capture keyboard, mouse or XInput through the loopback rehearsal tool. Replay virtual input and test-player remotes in one VM. |

Properties that are accepted but have no effect yet give a warning once, for example `Camera.ProjectionType`,
`MaterialVariant`, `Decal.NormalMap`, `ParticleEmitter.WarpEnabled`, `Sound.LoopRegion`, `Sky.SunAngularSize`, and the LUT in
`ColorCorrectionEffect`. Values that are not computed, for example `Sound.PlaybackLoudness` and `AssemblyCenterOfMass`, give
an error when read.

No effect, and no warning at all:
- Joint angle limits in IK, collision groups, `CustomPhysicalProperties`, `Massless`.
- `Atmosphere.Decay`, `ColorShift_Bottom`, `EnvironmentDiffuseScale`, `EnvironmentSpecularScale`, `ShadowSoftness`,
  `LightingStyle`, `AmbientOcclusionIntensity`.
- The name and health above a `Humanoid`'s head, the old part surface textures (`TopSurface` and its relatives).
- The order of `for` over a table keyed by Instance changes on every run (topic `language`).
- `BillboardGui.LightInfluence` and `Brightness`; `IgnoreGuiInset`; `Frame.Style`.
- Emoji are shown in a single color.

Lamp shadows, ambient occlusion, reflections, and beams (all off by default, topic `lighting`):
- 24 shadow maps per frame: a SpotLight uses 1, a PointLight or a SpotLight wider than 120 degrees uses 6. The strongest lamps
  near the camera win; the others give a warning. Particles are lit without lamp shadows, and glass below half opacity casts none.
- Ambient occlusion only sees what is on screen, reaches 1.4 studs, and darkens only ambient light, so it is weak where
  lamps are strong.
- Reflections contain only solid objects that are visible in the picture. Particles, glass, beams, the back of an object, and
  anything outside the frame are missing and fall back to the sky.
- Without a GPU, all four together make a frame take two to three times as long.

Sensible sizes: tens of thousands of particles and several million triangles per frame will be slow on a laptop GPU.
Transparent objects are sorted per object, so two see-through objects that pass through each other can look wrongly ordered.
The largest resolution is 7680x4320, `msaa` 1 or 4.
