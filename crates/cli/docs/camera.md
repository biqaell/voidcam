# Camera, camera motion, and focus

The active camera is always `workspace.CurrentCamera`: `CFrame` and `FieldOfView` (vertical angle in degrees, default 70). To
change the angle, set a new `CFrame`; that becomes a cut.

- FOV 25..40 feels like a telephoto lens: a compressed background, good for faces. FOV 60..80 feels wide and close.
- `camera:WorldToViewportPoint(position)` returns (a Vector3 of pixels and distance, whether it is visible).
- `camera:ViewportPointToRay(x, y)` returns a table `{Origin, Direction}`. `ViewportSize` = `Stage.Size`.

```luau
Stage.Duration = 1.5
local camera = workspace.CurrentCamera
local target = Vector3.new(0, 3, 0)

-- Orbit the target; the curve controls the speed.
local shot = Timeline.new()
shot:Drive(camera, "CFrame", function(t)
	local angle = math.rad(20 + 40 * t)
	local eye = target + Vector3.new(math.sin(angle) * 14, 3, math.cos(angle) * 14)
	return CFrame.lookAt(eye, target)
end)
shot:Key(camera, "FieldOfView", 0, 55)
shot:Key(camera, "FieldOfView", 1.5, 38)
shot:Play()

-- A blurred background behind the target.
local focus = Instance.new("DepthOfFieldEffect")
focus.FocusDistance, focus.InFocusRadius = 14, 4
focus.NearIntensity, focus.FarIntensity = 0.2, 0.8
focus.Parent = game:GetService("Lighting")
```

Shake: add a small rotation from `math.noise(t * 12, seed)` inside `Drive`, and shrink it over time.
To follow a moving object: set `camera.CFrame` in `BindToRenderStep`, so it uses the position the script wrote in that frame.
