# Characters: joints, bones, clips, and IK

There are no built-in characters and no automatic rigging. Use a GLB that already has bones (topic `import`), a `.rbxm` file, or
build your own from parts and `Motor6D`.

## Joints
- `Motor6D` and `Weld`: `Part1.CFrame = Part0.CFrame * C0 * Transform * C1:Inverse()`. Animate `Transform`, not `C0`.
- `WeldConstraint` locks the offset between two parts when it first becomes active. `RigidConstraint` joins two Attachments.
- `AnimationConstraint` works like a Motor6D through Attachment0/1.
- Anchor only one root part (`HumanoidRootPart.Anchored = true`); the other parts follow their joints.
- Moving one part moves its whole assembly. Move characters with `Model:PivotTo`.
- Characters with a `Motor6D` or `Humanoid` do not fall and are not pushed by physics. `Humanoid:MoveTo` does not exist.

## Clips and the Animator
`animator:LoadAnimation(animation)` (also from an `AnimationController` or `Humanoid`) returns an `AnimationTrack`:
`:Play(fade?, weight?, speed?) :Stop(fade?) :AdjustSpeed :AdjustWeight :GetMarkerReachedSignal`,
`Looped Priority TimePosition Length Speed IsPlaying WeightCurrent`, `Stopped Ended DidLoop`.
Several tracks are blended by `Priority` and then by weight. A `KeyframeSequence` inside a Roblox file is turned into a clip with
`KeyframeSequenceProvider:RegisterKeyframeSequence(seq)`; `Loop`, `Priority`, and the easing of each Pose come along.

```luau
Stage.Duration = 2

local model = Instance.new("Model")
local function limb(name, size, position)
	local p = Instance.new("Part")
	p.Name, p.Size, p.Position = name, size, position
	p.Parent = model
	return p
end
local root = limb("HumanoidRootPart", Vector3.new(2, 2, 1), Vector3.new(0, 4, 0))
root.Anchored = true
local arm = limb("Arm", Vector3.new(1, 2, 1), Vector3.zero)
local shoulder = Instance.new("Motor6D")
shoulder.Name = "Shoulder"
shoulder.Part0, shoulder.Part1 = root, arm
shoulder.C0 = CFrame.new(1.5, 0.75, 0) -- pivot position on the body
shoulder.C1 = CFrame.new(0, 0.75, 0) -- pivot position on the arm
shoulder.Parent = root
model.PrimaryPart = root
model.Parent = workspace

local wave = Timeline.new()
wave:Key(shoulder, "Transform", 0, CFrame.identity)
wave:Key(shoulder, "Transform", 0.4, CFrame.Angles(0, 0, math.rad(150)))
wave:Key(shoulder, "Transform", 0.8, CFrame.identity)

local controller = Instance.new("AnimationController")
controller.Parent = model
local track = controller:LoadAnimation(wave:ToAnimation("Wave"))
track.Looped = true
track:Play(0.2)
```

## Bone
`Bone.CFrame` is the rest pose relative to its parent, `Bone.Transform` is its animated motion. Bones from a GLB are under
`model.RootPart`. A mesh you made yourself gets bones through `Mesh:WeightsByDistance` and `Mesh:ToPart(bones)` (topic `model`).
A clip overrides `Transform` while it plays; the value from the script returns after the clip stops.

Adding bones to an existing mesh, including one from a plain GLB:
1. `local m = Mesh.fromPart(part)`; measure it with `m:Bounds()` to decide where the joints go.
2. Create Bones with unique names. `CFrame` = the joint position minus the parent's joint position; the root uses mesh
   coordinates.
3. `m:WeightsByDistance(nil, { {start, end}, ... })`, touch up with `m:SetWeight` if needed, then `m:ToPart(bones)`.
4. Copy the old part's `SurfaceAppearance` to the new part so the texture comes along.
5. Check with `shot`: the rest pose first, then each joint bent. A stretched joint means a wrong bone position or weight.

## IK
`IKControl` inside a model: `ChainRoot EndEffector Target Pole Type Weight SmoothTime Priority Offset EndEffectorOffset
Enabled`. `Type`: `Transform Position Rotation LookAt`. It is computed after clips, so it suits planted feet and hands holding
objects. `Pole` decides which way an elbow or knee points. There are no joint angle limits yet.

```luau
Stage.Duration = 1
local model = Instance.new("Model")
local parts = {}
for i = 1, 3 do
	local p = Instance.new("Part")
	p.Name, p.Size, p.Position = "Segment" .. i, Vector3.new(0.6, 2, 0.6), Vector3.new(0, 7 - 2 * i, 0)
	p.Parent = model
	parts[i] = p
	if i > 1 then
		local m = Instance.new("Motor6D")
		m.Part0, m.Part1 = parts[i - 1], p
		m.C0, m.C1 = CFrame.new(0, -1, 0), CFrame.new(0, 1, 0)
		m.Parent = p
	end
end
parts[1].Anchored = true
model.Parent = workspace

local goal = Instance.new("Part")
goal.Anchored, goal.CanCollide, goal.Transparency = true, false, 1
goal.Position = Vector3.new(1.5, 2, 1)
goal.Parent = workspace

local ik = Instance.new("IKControl")
ik.Type = Enum.IKControlType.Position
ik.ChainRoot, ik.EndEffector, ik.Target = parts[1], parts[3], goal
ik.SmoothTime = 0
ik.Parent = model
```
