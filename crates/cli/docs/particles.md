# ParticleEmitter, Trail, Beam, Fire, Smoke, and Sparkles

## ParticleEmitter
Inside a Part (particles spawn anywhere in its box) or an Attachment (they spawn from a single point).
- Amount and lifetime: `Rate Lifetime Enabled TimeScale`, `:Emit(n)`, `:Clear()`.
- Motion: `Speed SpreadAngle Acceleration Drag EmissionDirection VelocityInheritance LockedToPart WindAffectsDrag`.
- Look: `Size Transparency Color Squash Rotation RotSpeed LightEmission LightInfluence Brightness ZOffset Texture Orientation`.
- Spawn area: `Shape ShapeStyle ShapeInOut ShapePartial`.
- Flipbook: `FlipbookLayout FlipbookMode FlipbookFramerate FlipbookStartRandom`.

Without a `Texture`, particles are soft round dots of light. `LightEmission = 1` adds light (fire, magic); `0` covers, like smoke
and dust. The number of particles per emitter is limited, with a warning when the limit is reached.

`Fire`, `Smoke`, and `Sparkles` are drawn too. `Explosion` is not.

## Trail and Beam
- A `Trail` between two moving Attachments: `Lifetime Color Transparency WidthScale MinLength MaxLength FaceCamera
  LightEmission LightInfluence Brightness Texture TextureMode TextureLength Enabled`, `:Clear()`.
- `Beam`: `Width0 Width1 CurveSize0 CurveSize1 Segments TextureSpeed ZOffset` and the same look properties. Its curve follows the
  X axes of both Attachments. Set `FaceCamera = true` if the line looks thin from the side.

```luau
Stage.Duration = 1.5

local source = Instance.new("Part")
source.Anchored, source.Transparency = true, 1
source.Size, source.Position = Vector3.new(1, 0.2, 1), Vector3.new(0, 1, 0)
source.Parent = workspace

local spark = Instance.new("ParticleEmitter")
spark.Rate = 0
spark.Lifetime = NumberRange.new(0.4, 0.9)
spark.Speed = NumberRange.new(12, 22)
spark.SpreadAngle = Vector2.new(60, 60)
spark.Acceleration = Vector3.new(0, -40, 0)
spark.Drag = 1.5
spark.Size = NumberSequence.new({
	NumberSequenceKeypoint.new(0, 0.35, 0.1),
	NumberSequenceKeypoint.new(1, 0),
})
spark.Color = ColorSequence.new(Color3.fromRGB(255, 240, 180), Color3.fromRGB(255, 90, 20))
spark.LightEmission, spark.Brightness = 1, 3
spark.Orientation = Enum.ParticleOrientation.VelocityParallel
spark.Parent = source

task.delay(0.3, function()
	spark:Emit(60)
end)

local blade = Instance.new("Part")
blade.Anchored, blade.Size = true, Vector3.new(0.2, 0.2, 4)
blade.Parent = workspace
local ends = {}
for i, z in { -2, 2 } do
	ends[i] = Instance.new("Attachment")
	ends[i].Position = Vector3.new(0, 0, z)
	ends[i].Parent = blade
end
local trail = Instance.new("Trail")
trail.Attachment0, trail.Attachment1 = ends[1], ends[2]
trail.Lifetime, trail.LightEmission = 0.25, 1
trail.Transparency = NumberSequence.new(0.2, 1)
trail.Parent = blade
game:GetService("RunService").Heartbeat:Connect(function()
	blade.CFrame = CFrame.new(0, 3, 0) * CFrame.Angles(0, time() * 9, 0) * CFrame.new(0, 0, -3)
end)
```
