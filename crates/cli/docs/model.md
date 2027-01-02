# Mesh: modeling objects from code

The `Mesh` global creates polygon meshes, changes them, and turns them into MeshParts. Sizes are in studs, angles in
**degrees**, and face and point indices start at **0**.

```luau
Stage.Duration = 1

-- A cup: a hollow cylinder, a rounded rim, an attached handle.
local cup = Mesh.Cylinder(1, 2, 48)
local inside = Mesh.Cylinder(0.85, 2, 48)
inside:Transform(Vector3.new(0, 0.2, 0))
cup:Boolean(inside, "Difference")
cup:Bevel({ Sharper = 60, Min = Vector3.new(-2, 0.9, -2) }, 0.04, 3)

local handle = Mesh.Torus(0.55, 0.12, 32, 12)
handle:Transform(CFrame.new(1.05, 0, 0) * CFrame.Angles(math.pi / 2, 0, 0))
cup:Join(handle)
cup:Shade(40)

local part = cup:ToPart()
part.Color, part.Roughness = Color3.fromRGB(230, 225, 215), 0.3
part.Anchored = true
part.Position = Vector3.new(0, 1, 0)
part.Parent = workspace
```

## Creating (`Mesh.<name>`), centered on the origin
```text
Block(size, segments?)  Wedge(size)  CornerWedge(size)  Plane(Vector2, segments?)   segments = number or Vector3/Vector2
Ball(r, segments=32, rings=16)  Icosphere(r, levels=3)
Cylinder(r, height, segments=32)  Cone(rBottom, rTop, height, segments=32)  Tube(rOuter, rInner, height, segments=32)   upright in Y
Torus(rRing, rTube, segments=48, sides=16)  Capsule(r, totalHeight, segments=32, rings=8)
Polygon({Vector3})  Prism({Vector2}, height, holes?)          outline in the XZ plane, thickened along Y
Lathe({Vector2 (radius, height)}, segments=32, degrees=360, closed=false)
Sweep({Vector2 profile}, {Vector3 path}, {ClosedProfile=true, ClosedPath=false, Caps=true, Scale={}, Twist=0})
Loft({ {Vector3} section, ... }, {ClosedSections=true, Closed=false, Caps=true, Segments=1})
FromPolygons({Vector3}, { {indices} })  Shape("Cone")  fromPart(part)
Bezier({Vector3}, segments=16)  CatmullRom({Vector3}, closed=false, segments=8)  Resample({Vector3}, closed, count)   returns points
```

## Selecting
The arguments `faces`, `edges`, and `points` below accept: a list of indices (edges = `{ {a, b}, ... }`), a tag name, or a table of
conditions `{ Normal=, Angle=30, Min=, Max=, Tag=, Indices=, Sharper=, Boundary=, Invert= }`. Every condition must hold.
`faces?` may be `nil` = all of them. An empty selection is an error.

Indices can change after every operation. Use return values, tags, or conditions; do not keep old indices.
```text
:Faces(conditions?) :Points(conditions?) :Edges(conditions?)   :TagFaces(name, faces) :TagPoints(name, points) :Untag(name)
:EdgeLoop({a,b}) :EdgeRing({a,b}) :FacePoints(faces) :FaceEdges(faces) :Grow(faces) :Islands() :BoundaryLoops()
:Point(i) :Face(i) -> {Points, Center, Normal, Area}   :Bounds() -> min, max
.FaceCount .PointCount .TriangleCount .Area .Volume .IsClosed .Euler
```

## Changing
```text
:Extrude(faces, distance) :ExtrudeBy(faces, Vector3) :ExtrudeFaces(faces, distance)          returns the new faces
:ExtrudeAlong(faces, {Vector3}, scale=1, twist=0) :Spin(faces, center, axis, degrees, segments=16)
:Inset(faces, distance, depth=0) :InsetFaces(faces, distance, depth=0) :Poke(faces, height=0)
:Bevel(edges, width, segments=1) :BevelPoints(points, width, segments=1) :LoopCut({a,b}, count=1, slide=0)
:Bridge(faceA, faceB, segments=1) :BridgeLoops({points}, {points}, segments=1) :FillHoles(maxSides=0) :Solidify(thickness)
:Subdivide(faces?, levels=1) :SmoothSubdivide(levels=1) :Crease(edges, 0..10)
:Slice(point, normal, "Both"|"Above"|"Below", fill=true)     "Both" requires fill=false
:Triangulate(faces?) :Quads(angle=5) :Boolean(mesh, "Union"|"Difference"|"Intersect")
:Mirror(point, normal, weld=0.001) :Array(count, Vector3) :ArrayRadial(count, center?, axis?, degrees=360)
:Join(mesh, CFrame?) :Separate(faces) -> Mesh :DeleteFaces(faces) :Weld(points?, distance=0.001)
:Decimate(keep 0..1) :Remesh(voxelSize) :Flip(faces?) :Orient() :Shade(degrees) :Sharp(edges, on=true)
:Transform(CFrame|Vector3, scale?, points?) :SetPoint(i, Vector3) :MoveSoft(points, offset, radius, falloff="Smooth")
:Smooth(points?, times=1, strength=0.5, keepVolume=true) :Displace(points?, amount, scale=1, octaves=3, seed=0)
:Bend(axis, toward, degrees) :Twist(axis, degrees) :Taper(axis, scale)      axis = "X" | "Y" | "Z"
:Sculpt("Inflate"|"Grab"|"Smooth"|"Pinch"|"Flatten", center, radius, strength, direction?, falloff?)
:Clone()
```
Falloff: `Smooth Sphere Linear Sharp Constant`. `Shade(0)` = flat, `Shade(180)` = all smooth. `Boolean` needs closed solids.

## UVs, colors, and bones
```text
:UvPlanar(faces?, normal, studsPerRepeat=1) :UvBox(faces?, studsPerRepeat=1) :UvCylinder(faces?, axis) :UvBall(faces?, axis)
:UvUnwrap(angle=66, margin=0.01) :UvTransform(faces?, scale?, degrees=0, offset?)
:PaintFaces(faces?, Color3, alpha=1) :PaintPoints(points?, Color3, strength=1)      multiplied by Part.Color
:WeightsByDistance(points?, { {start, end}, ... }, sharpness=4) :SetWeight(points, boneNumber, 0..1) :ClearWeights()
```

## Turning it into a part
- `mesh:ToPart()` creates a MeshPart the size of the mesh, with its `CFrame` at the center of the mesh. Its default color is gray.
- `mesh:ToPart({ bone1, bone2 })` creates a skinned mesh; the order of the bones = the bone numbers in the weights (from 0).
  The origin of the part is the origin of the mesh, **not** its center: the root `Bone.CFrame` and the points in
  `WeightsByDistance` use the same mesh coordinates, so do not subtract the center of the mesh. A mesh with its feet at Y = 0
  stands on the floor at `Position.Y = 0`.
- `mesh:UpdatePart(part)` replaces the shape of an existing part, every frame if you like (water, cloth).
- `Mesh.fromPart(part)` takes the shape of a Part or MeshPart for editing. Unions, TrussParts, and parts with a `SpecialMesh` are
  refused.

```luau
Stage.Duration = 1
local tail = Mesh.Capsule(0.4, 6, 16, 6)
local bones, spans = {}, {}
for i = 0, 2 do
	local b = Instance.new("Bone")
	b.Name = "Tail" .. i
	b.CFrame = CFrame.new(0, if i == 0 then -3 else 2, 0) -- relative to its parent
	b.Parent = bones[i]
	bones[i + 1] = b
	spans[i + 1] = { Vector3.new(0, -3 + 2 * i, 0), Vector3.new(0, -1 + 2 * i, 0) }
end
tail:WeightsByDistance(nil, spans)
local part = tail:ToPart(bones)
part.Anchored = true
part.Position += Vector3.new(0, 4, 0)
part.Parent = workspace

game:GetService("RunService").Heartbeat:Connect(function()
	for i, b in bones do
		b.Transform = CFrame.Angles(0, 0, math.sin(time() * 5 - i) * 0.3)
	end
end)
```

Small details make objects look real: thin bevels on edges, varied sizes, and colors that are not uniform.


The `examples/production/rig_probe.luau` fixture assigns weights from supplied
bone spans and checks a precise ray against the mesh. This can rig procedural hoses,
tails and similar parts. Full character skeleton inference, joint limits and skin
weight cleanup still need rig authoring.


For upright T-poses, `examples/production/humanoid_rig.luau` estimates a
15-bone biped skeleton from the bounds, assigns distance weights, and returns the
rig with its bones. Supply measured landmark positions to correct assumptions
about limb proportions. The humanoid fixture verifies that the arm follows the
inferred shoulder. Non-T-pose geometry, fingers and cleanup still need authoring.


## Local biped fitting

Use `examples/production/humanoid_rig.luau` for an upright T-pose or open A-pose mesh.
It estimates upper-limb placement from the mesh outline and accepts named joint and
hand-tip landmarks when the default fit needs correction. The T-pose and A-pose
probes verify that the weighted skin moves with the intended shoulder through
posed mesh raycasts. Keep hands clear of the torso and legs for automatic fitting.
Asymmetric or closed rest poses need manually supplied landmarks and weight review.
