# Luau, data types, task, events, and require

The language is full Luau: types, `continue`, `+=`, string interpolation with backticks, `if` as an expression. There is no
`loadstring`, `io`, or network access.

## Data types
- `Vector3`: `.new .zero .one .xAxis .yAxis .zAxis .fromNormalId .fromAxis`; `.Magnitude .Unit .X .Y .Z`;
  `:Dot :Cross :Lerp :Abs :Floor :Ceil :Sign :Min :Max :Angle :FuzzyEq`.
- `Vector2`: `.new .zero .one .xAxis .yAxis`, the same methods.
- `CFrame`: `.new(x,y,z) .new(pos) .new(pos, target) .identity .lookAt(at, target, up?) .lookAlong(at, direction, up?)
  .Angles .fromEulerAnglesXYZ .fromEulerAnglesYXZ .fromOrientation .fromEulerAngles .fromAxisAngle .fromMatrix
  .fromRotationBetweenVectors`; `.Position .Rotation .LookVector .RightVector .UpVector .X .Y .Z`;
  `:Inverse :Lerp :Orthonormalize :ToWorldSpace :ToObjectSpace :PointToWorldSpace :PointToObjectSpace
  :VectorToWorldSpace :VectorToObjectSpace :GetComponents :ToEulerAnglesXYZ :ToEulerAnglesYXZ :ToOrientation
  :ToAxisAngle :AngleBetween :FuzzyEq`; operators `cf * cf`, `cf * vector`, `cf + vector`, `cf - vector`.
- `Color3`: `.new .fromRGB .fromHSV .fromHex`; `:Lerp :ToHSV :ToHex`.
- `UDim`, `UDim2` (`.new .fromScale .fromOffset`, `:Lerp`), `NumberRange`, `NumberSequence`, `NumberSequenceKeypoint`,
  `ColorSequence`, `ColorSequenceKeypoint`, `Rect`, `Font` (`.new .fromName .fromEnum`), `TweenInfo`, `BrickColor`, `Enum`.
- `Random.new(seed?)`: `:NextNumber :NextInteger :NextUnitVector :Shuffle :Clone`.
- Enum properties accept both `Enum.Material.Wood` and `"Wood"`.

Not available yet: `PhysicalProperties`, `RaycastParams`, `OverlapParams`, `Ray`, `Region3`. Using them gives a clear error.

## Waiting and scheduling
```luau
Stage.Duration = 1

task.spawn(function()
	for i = 1, 3 do
		task.wait(0.2) -- returns how long it really waited
	end
end)
local later = task.delay(0.5, print, "half a second")
task.cancel(later)
task.defer(function() end)

local run = game:GetService("RunService")
local link = run.Heartbeat:Connect(function(dt) end)
run:BindToRenderStep("Camera", Enum.RenderPriority.Camera.Value, function(dt) end)
run.Stepped:Wait()
link:Disconnect()
```

The order of one frame: tweens and animations, `PreAnimation`, `PreSimulation`, `Stepped`, `task.wait` calls that are due,
`PostSimulation`, `Heartbeat`, `BindToRenderStep`, `PreRender`, `RenderStepped`. After that physics, joints, and IK are
computed, and then the frame is drawn. So a script reads the physics result of the previous frame.

Signals have `:Connect :Once :Wait`, and connections have `:Disconnect`.

## Modules
- `require("lib/city")` loads `lib/city.luau`, `.lua`, or `init.luau`, relative to the calling file.
- `require(moduleScript)` for a ModuleScript inside a place.

## The order of table contents
A table whose keys are Instances, tables, or functions (`data[part] = ...`) is walked by `for` in an order that is **different
on every run**, so random numbers can land on other objects and `shot` will not match `record`. To walk objects, keep them in
an ordinary list; use tables keyed by Instance only for lookups:
```luau
local parts, speed = {}, {}
for i = 1, 3 do
	local p = Instance.new("Part")
	table.insert(parts, p)
	speed[p] = i
end
for _, p in parts do -- the order is always the same
	p.Position = Vector3.new(speed[p], 0, 0)
end
```
Number and text keys are safe.

## Limits
One piece of script may run for 10 real seconds without a pause. A signal listener that exceeds this is disconnected, and the
third time the scene is stopped. `print` and `warn` are recorded up to 5,000 lines for the whole scene. Luau memory is 512 MB.
At most 500,000 instances. Break up long computations with `task.wait()`, but remember that it advances scene time by a frame.
