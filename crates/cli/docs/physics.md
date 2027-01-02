# Physics for falling, stacking, and bouncing objects

Parts without `Anchored` that are not connected by a `Motor6D` and are not characters are simulated as rigid bodies: they fall,
collide, stack, roll, and bounce. Parts joined by a `Weld` or `WeldConstraint` move as one object.

- Mass, friction, and bounce follow `Material` and size: `Metal` is heavy, `Ice` is slippery, `Rubber` bounces.
- `AssemblyLinearVelocity` and `AssemblyAngularVelocity` can be read and set. `:ApplyImpulse(v)`, `:ApplyAngularImpulse(v)`,
  `.Mass`, `:GetMass()`. Mass is computed per part and does not include parts welded to it.
- `workspace.Gravity` defaults to 196.2.
- A velocity on an `Anchored` part works like a conveyor belt.
- `CanCollide = false` passes through. Parts whose `CFrame` is set every frame (tween, Timeline) are not pulled by gravity, but
  still push other objects.
- A `MeshPart` collides as a box the size of `Size`. For hollow shapes, combine several invisible parts.

Not available yet: hinges, springs, ropes, `AlignPosition`, `LinearVelocity`, `BodyVelocity` and their relatives (they give a
warning), `Touched`, collision groups, `CustomPhysicalProperties`.

```luau
Stage.Duration = 1.5

local floor = Instance.new("Part")
floor.Anchored, floor.Size = true, Vector3.new(40, 1, 40)
floor.Position = Vector3.new(0, -0.5, 0)
floor.Parent = workspace

for i = 1, 5 do
	local box = Instance.new("Part")
	box.Size, box.Material = Vector3.one * 2, Enum.Material.Wood
	box.Position = Vector3.new(0, 2 * i - 1, 0) -- start exactly touching, not overlapping
	box.Parent = workspace
end

local ball = Instance.new("Part")
ball.Shape, ball.Size = Enum.PartType.Ball, Vector3.one * 3
ball.Material, ball.Position = Enum.Material.Metal, Vector3.new(-14, 4, 0)
ball.Parent = workspace
ball.AssemblyLinearVelocity = Vector3.new(45, 8, 0)
```

Objects that must land in an exact place are easier to control with `Timeline` than with physics.

## Finding a surface

```luau
local params = RaycastParams.new()
params.FilterType = Enum.RaycastFilterType.Exclude
params.FilterDescendantsInstances = { actor }
local hit = workspace:Raycast(actor:GetPivot().Position, Vector3.new(0, -50, 0), params)
if hit then
    print(hit.Instance, hit.Material, hit.Position, hit.Normal, hit.Distance)
end
```

The direction vector sets the maximum distance in studs. The nearest entrance returns a
`RaycastResult`. A miss or zero direction returns `nil`. The default bounds query skips parts containing the origin.
By default, each call checks current workspace BaseParts using oriented boxes from `CFrame` and `Size`,
including for balls, cylinders, wedges and meshes. Terrain and collision groups are unsupported.

The optional `RaycastParams.new()` defaults to excluding an empty list. `Include` keeps only
listed instances and their descendants. `:AddToFilter(instanceOrList)` appends to the list.
Queries use `CanQuery` by default. Set `RespectCanCollide = true` to use `CanCollide` instead.
`IgnoreWater` is accepted and has no effect because terrain water is absent.

## Volume queries

Use workspace:GetPartBoundsInBox(cf, size, options), GetPartBoundsInRadius(center, radius, options)
or GetPartsInPart(part, options) for current overlaps. OverlapParams.new() shares the ray filter
fields except IgnoreWater. MaxParts defaults to zero (unlimited). Part queries skip the probe itself.

Blockcast(cf, size, direction, params), Spherecast(center, radius, direction, params) and
Shapecast(part, direction, params) sweep without rotation. Use RaycastParams and check for nil.
The default uses oriented bounding boxes. Use overlap queries to detect objects
already intersecting the probe.


For a precise MeshPart ray, opt in with `RaycastParams.ExactMeshes = true`. It tests
the fitted triangles on both sides and returns the normal facing the ray origin.
A ray that starts within the bounds can still hit a triangle ahead of it.
Skinned GLB meshes use the live bone matrices shared with the renderer.
The CPU pass uses the pose currently available in the scene. Scripts querying a bone
before the Animator or IK step see the earlier pose. Missing assets keep their bounds
approximation. `Blockcast`, `Spherecast` and `Shapecast` use the same opt-in for target
triangles. They sweep without rotation. Shapecast uses its existing box or sphere
probe. Overlap queries continue to use bounds. Use an include filter for dense meshes because triangle tests have
a linear cost within each candidate. The production marker fixture tests a solid hit
and a ray through an empty corner inside the bounds. The separate
`examples/production/skin_probe.luau` moves part of a two-bone mesh beyond its rest
bounds and checks both the previous and current hit positions.

For authored contact cues, `examples/production/contact.luau` includes an overlap
watcher that reports enter and exit once per observed pair. Use the sweep helper
when a collider can cross a target between two frames.


For authored ground, `examples/production/heightfield.luau` builds adjacent mesh
patches from a height function. `heightSample` casts against their triangles to get
both surface height and normal for planted feet and effects. The patches are
queryable visual meshes. They do not implement Roblox voxel Terrain or physical
collision on every triangle. The terrain probe verifies the shared boundary.


The `examples/production/voxel_field.luau` helper supports local chunk edits with
`fill(minimum, maximum, solid)` and `rebuild()`. It generates visible surfaces
and vertical collision columns. It reuses unchanged chunks and leaves imported
Roblox Terrain handling separate. The voxel probe checks a rigid body before and
after excavation and verifies the new surface with exact queries.


### Local Terrain

Use `workspace.Terrain:FillBlock(cf, size, material)`, `:FillBall(center, radius, material)`
or `:Clear()`. Fills sample four-stud voxel centres, accept rotated block frames and use
Air to carve. `ReadVoxels(region, 4)` and `WriteVoxels(region, 4, materials, occupancy)`
exchange nested arrays in X, Y, Z axis order. `ReadVoxelChannels` and
`WriteVoxelChannels` expose standard material indices and independent solid and
liquid occupancies. `FillRegion` fills an aligned region. Use `Region3:ExpandToGrid(4)` as needed.
Writes check each array before editing. Each operation is limited to 32,768 cells.
Occupancy remains fractional in the arrays. Preview surfaces and collisions use a
0.5 threshold. Standalone water is queryable, non-solid, and skipped by
`RaycastParams.IgnoreWater`. A cast against native Terrain returns the Terrain instance.

Legacy SmoothGrid and inline Expanded Terrain VXFG v2 in local `.rbxl` and `.rbxlx`
places open into the same editable store before scene scripts start. Import is limited
to 131,072 non-air cells. Expanded level-3 chunks provide voxel data. Coarser copies are
skipped. Bundle references and custom material slots require an external workflow.
The preview uses four-stud geometry. Roblox's smooth surface reconstruction and
round-trip saving into Studio are outside this
implementation.

Use `python tools/import_smoothgrid.py saved-place.rbxlx terrain_fill.luau` for a
standalone module that can be placed under another scene. This older standalone
converter makes solid meshes from a configurable occupancy threshold, skips water,
and accepts a raw legacy payload. See the
[legacy SmoothGrid specification](https://github.com/checkraisefold/rbx-dom/blob/terrain/docs/smooth-grid.md).
