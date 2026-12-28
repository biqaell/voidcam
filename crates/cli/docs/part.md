# Part, Model, and basic shapes

- `Part` with `Shape`: `Block Ball Cylinder Wedge CornerWedge`. `WedgePart` and `CornerWedgePart` exist too.
- A `Cylinder` lies along the X axis: `Size.X` is its height. Turn it with `CFrame.Angles(0, 0, math.pi / 2)` to stand it up.
- A `Ball` uses the shortest side of `Size`; balls are always round.
- `MeshPart` uses a mesh from a GLB or from the `Mesh` tool (topic `model`). `MeshId` does not accept `rbxassetid://`.
- `SpecialMesh` (`Head Sphere Cylinder Brick Wedge CornerWedge Torso FileMesh`), `BlockMesh`, and `CylinderMesh` are supported.

Part properties: `CFrame Position Orientation Size Color BrickColor Material Transparency Reflectance Anchored CanCollide
CastShadow PivotOffset`, velocities (topic `physics`), and PBR materials (topic `material`).

**`Instance.new("Part")` is not anchored.** Set `Anchored = true` on everything that must not fall.

Other shapes without a GLB: `MeshPart.MeshId = "shape:Cone"`; the choices are `Block Ball Cylinder Wedge CornerWedge Cone Torus
Plane Capsule`. All of them fill a box the size of `Size`; a Torus looks round at the ratio 1 : 0.3 : 1, a Capsule at 1 : 2 : 1.

```luau
Stage.Duration = 1

local cone = Instance.new("MeshPart")
cone.MeshId = "shape:Cone"
cone.Size = Vector3.new(2, 3, 2)
cone.Position = Vector3.new(0, 1.5, 0)
cone.Anchored = true

local tree = Instance.new("Model")
tree.Name = "Tree"
cone.Parent = tree
tree.PrimaryPart = cone
tree.Parent = workspace

tree:PivotTo(CFrame.new(5, 0, 0) * CFrame.Angles(0, math.rad(30), 0))
tree:ScaleTo(1.5)
for i = 1, 5 do
	local copy = tree:Clone()
	copy:PivotTo(CFrame.new(i * 4, 1.5, -6))
	copy.Parent = workspace
end
```

Models: `:GetPivot :PivotTo :MoveTo :TranslateBy :ScaleTo :GetScale :GetBoundingBox :GetExtentsSize`, `PrimaryPart`,
`WorldPivot`. `ScaleTo` also scales joints, bones, and clips.

## Highlight
A `Highlight` inside an object or with an `Adornee`: `FillColor FillTransparency OutlineColor OutlineTransparency Enabled`.
Its outline is always visible through other objects (`DepthMode.Occluded` does not exist yet).

`UnionOperation` and `Terrain` cannot be drawn yet. Make cut shapes with `Mesh:Boolean`.
