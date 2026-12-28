# What does not exist yet, and what to use instead

Read this before planning a scene. Most entries in the table give a warning or an error in `check`. Lamp shadows are only
warned about by `shot` and `record`, and reflections are not warned about at all.

| Not available yet | Instead |
|---|---|
| `rbxassetid://`, downloads of any kind | Save the file in the project folder |
| Automatic rigging, built-in characters | A rigged GLB, or your own Motor6D/Bone |
| `UnionOperation`, `Terrain` | `Mesh:Boolean`, `Mesh.Plane` + `Displace` |
| Shadows from point lights and spotlights | The sun (`Lighting`) for the main shadow |
| Mirror reflections, cubemaps, ambient occlusion | `Metalness` reflects only the sky |
| Skybox images, clouds, sun rays | Gradient sky, `Atmosphere`, particles, a large `Unlit` mesh |
| Hinges, springs, ropes, `BodyMover` | `Timeline`, Motor6D, `AssemblyLinearVelocity` |
| `Raycast`, `Touched`, `GetPartsInPart` | Compute it from `CFrame` and `Size` |
| Clothing (`Shirt`, `Pants`), `Explosion`, `Clouds`, adornments | Your own textures, particles |
| `SurfaceGui`, `ViewportFrame`, `VideoFrame` | `Decal`, `Texture`, `BillboardGui` |
| 3D sound and `SoundEffect` | Set `Volume` yourself; `Reverb` in `Synth` |
| Morph targets / FaceControls | Face bones, or swapping meshes |
| `Players`, input, networking, `DataStore` | Not applicable to video |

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

Sensible sizes: tens of thousands of particles and several million triangles per frame will be slow on a laptop GPU.
Transparent objects are sorted per object, so two see-through objects that pass through each other can look wrongly ordered.
The largest resolution is 7680x4320, `msaa` 1 or 4.
