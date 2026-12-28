# Timeline: keyframes, curves, and triggers

`Timeline` moves the properties of many objects at once with curves like those in Blender. For a single short motion,
`TweenService` is enough (topic `instance`).

```luau
Stage.Duration = 3

local ball = Instance.new("Part")
ball.Shape, ball.Anchored = Enum.PartType.Ball, true
ball.Size = Vector3.one * 2
ball.Parent = workspace

local line = Timeline.new()
line:Keys(ball, "Position", {
	{ 0.0, Vector3.new(-6, 1, 0), "Sine" },
	{ 0.8, Vector3.new(-6, 1, 0), { 0.3, -0.4, 0.4, 1.3 } }, -- anticipate, then overshoot slightly
	{ 1.6, Vector3.new(6, 4, 0) },
	{ 2.4, Vector3.new(6, 1, 0) },
})
line:Key(ball, "Color", 0, Color3.new(1, 1, 1), "Constant")
line:Key(ball, "Color", 1.6, Color3.new(1, 0.4, 0.1))
line:Drive(ball, "Transparency", function(t) return math.max(0, t - 2.5) end)
line:Call(1.6, function() end) -- sound, particles, camera cuts
line:Marker(2.4, "land", "hard")
line:GetMarkerReachedSignal("land"):Connect(function(value) end)
line.Completed:Connect(function() end)
line:Play()
```

## Creating and playing
- `Timeline.new{ Looped = false, Speed = 1, Length = 0 }`; `Length` grows by itself to the last keyframe.
- `:Play(from?) :Pause :Resume :Stop :Seek(t)`, `.Time`, `.Playing`, `.Completed`.
- `:At(object, property, t)` reads a value without changing the scene.
- Values that can be blended: number, Vector2/3, CFrame, Color3, UDim, UDim2, NumberRange. Other types switch instantly.

## Easing
The easing on a keyframe shapes the motion from that keyframe to the next:
- empty or `"Auto"`: a smooth curve through all points without going past their values;
- `"Constant"`: hold, then jump; `"Linear"`, `"Sine"`, `Enum.EasingStyle.Quad`, and so on: direction InOut;
- `{ "Quint", "Out" }` or `{ Style = , Direction = }`: style and direction;
- `"Overshoot"` or `{ Overshoot = 2.5 }`: goes past the goal and comes back;
- `{ x1, y1, x2, y2 }`: a bezier curve as in CSS; y may be outside 0..1.

For lively motion: anticipate before a big move, end with a small overshoot, and do not move all parts at exactly the same time.

## Turning it into a clip
`line:ToAnimation(name)` turns the `Transform` tracks of Motor6Ds or Bones into an `Animation` for `Animator:LoadAnimation`,
including its Markers (topic `rig`).
