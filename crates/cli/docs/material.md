# Materials, textures, and PBR surfaces

`Part.Material` gives a procedural pattern and reflective behavior, without texture files: `SmoothPlastic Plastic Wood
WoodPlanks Slate Granite Marble Concrete Brick Metal DiamondPlate Foil CorrodedMetal Grass Sand Fabric Ice Snow Glass Rubber
Neon ForceField CrackedLava` and their relatives. `Neon` emits light and triggers bloom (needs a `BloomEffect`, topic
`lighting`).

## Additional properties
These do not exist in Roblox; they work on any part and on `SurfaceAppearance` (which wins):

| Property | Meaning |
|---|---|
| `Roughness`, `Metalness` | 0..1; override the values from Material |
| `Emissive` (Color3), `EmissiveStrength` | Emitted light; strength 2..10 for glowing objects |
| `EmissiveMap`, `SurfaceMap` | Textures; `SurfaceMap` uses the glTF layout (green = rough, blue = metal) |
| `AlphaCutoff` | Discard texture pixels with alpha below this value (leaves, fences) |
| `DoubleSided` | Draw both sides of a surface |
| `Unlit` | The plain color, unaffected by light |

`Roughness` below 0.35 mirrors the scene when `Lighting` has the `Reflections` attribute (topic `lighting`); without it, only the
sky. A puddle: a thin dark part with `Roughness = 0.05`.

`EmissiveStrength` without `Emissive` emits the surface's own color. On `SurfaceAppearance`, the official Roblox properties are
read too: `EmissiveMaskContent` (an image; only its bright areas emit) and `EmissiveTint` (multiplied with the surface color).
The defaults from Studio (strength 1, white tint, no mask) do not emit.

Emissive objects do not light other objects. Add a `PointLight` for that.

## Textures
File paths are relative to the project folder: `.png .jpg .webp`. `rbxassetid://` is not downloaded.
- `MeshPart.TextureID`, or a `SurfaceAppearance` inside a MeshPart: `ColorMap NormalMap RoughnessMap MetalnessMap Color
  AlphaMode`. Normal maps are OpenGL style (green points up).
- `Decal` and `Texture` on a part: `Texture Face Color3 Transparency ZIndex Rotation UVScale UVOffset`; `Texture` also has
  `StudsPerTileU/V OffsetStudsU/V`. `Unlit` on the part or on the decal shows the image as it is.
- On a MeshPart, decals follow the mesh's UVs, so `Face` does not apply; the rest is the same. The size of `StudsPerTile` is
  computed from the average UV stretch of that mesh.
- Normal maps and the like on a Decal are not drawn yet; use `SurfaceAppearance`.
- `AlphaMode.Overlay` (the default) shows `Part.Color` in the transparent areas of a texture. For see-through areas use
  `AlphaMode.Transparency` or `AlphaCutoff`.

```luau
Stage.Duration = 1

local function ball(x, fill)
	local p = Instance.new("Part")
	p.Shape, p.Size = Enum.PartType.Ball, Vector3.one * 3
	p.Position, p.Anchored = Vector3.new(x, 1.5, 0), true
	fill(p)
	p.Parent = workspace
end

ball(-4, function(p) -- gold
	p.Color, p.Metalness, p.Roughness = Color3.fromRGB(255, 190, 80), 1, 0.25
end)
ball(0, function(p) -- glass
	p.Material, p.Transparency = Enum.Material.Glass, 0.6
end)
ball(4, function(p) -- light bulb
	p.Color = Color3.fromRGB(255, 220, 160)
	p.Emissive, p.EmissiveStrength = Color3.fromRGB(255, 180, 90), 6
end)
```
