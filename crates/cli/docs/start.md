# Workflow, time rules, and the skeleton of a scene

voidcam runs a Luau script with a Roblox-style API, computes its motion and lighting, and records it to
MP4. There is no Roblox Studio, window, player, or internet. A scene starts empty: no floor, no character,
no built-in assets.

## Recommended workflow
1. `voidcam new film` creates `film/main.luau` and `film/assets/`.
2. Write the scene in `main.luau`. Put GLB files, images, sounds, and fonts in the same folder.
3. Run `voidcam check film/main.luau --json` until `errors` is empty. Read `problems` and `warnings` too.
4. Run `voidcam shot film/main.luau --time 0.5 --time 2 --time 4 -o check.png`, then look at the images. Numbers
   cannot tell you whether the composition, colors, and poses are good.
5. Fix, repeat, and only then run `voidcam record film/main.luau -o film.mp4`.

## Time rules
- Time is virtual: frame n is always at second `n / fps`, however fast or slow the computer is.
- `time()`, `tick()`, `os.clock()`, `os.time()`, `task.wait()`, tweens, particles, and physics all use that time.
- The result is the same on every run. `math.random` and `Random.new()` use a fixed seed.
- Scene length: set `Stage.Duration`, or call `Stage:Finish()`. Without either, the scene is stopped at second 60.

## Skeleton
```luau
Stage.Duration = 4

local lighting = game:GetService("Lighting")
lighting.ClockTime = 15
lighting.Brightness = 2.5

local floor = Instance.new("Part")
floor.Name = "Floor"
floor.Size = Vector3.new(80, 1, 80)
floor.Position = Vector3.new(0, -0.5, 0) -- the top surface is exactly at Y = 0
floor.Anchored = true
floor.Material = Enum.Material.SmoothPlastic
floor.Parent = workspace

local camera = workspace.CurrentCamera
camera.FieldOfView = 50
camera.CFrame = CFrame.lookAt(Vector3.new(0, 6, 18), Vector3.new(0, 2, 0))
```

## The `Stage` global
| Member | Meaning |
|---|---|
| `Stage.Duration` | Scene length in seconds. May be set at any time, `nil` = unspecified |
| `Stage.MotionBlur` | Motion blur samples per frame, 1 (off) to 64. May change at any time and counts from the next frame; `nil` = use `--motion-blur`. Set it to 1 in calm shots: N samples take N times as long |
| `Stage:Finish()` | Finish now; this frame is not recorded |
| `Stage:Import("file")` | Load `.glb` `.gltf` `.rbxm` `.rbxmx`; returns a Model without a Parent. See `import` |
| `Stage.Time` | The current second |
| `Stage.FPS`, `Stage.Size` | Recording settings; `Size` is a Vector2 in pixels |

## Units
1 stud = 1 unit. Y is up, forward = -Z, X is right. `CFrame.Angles` uses radians, `Orientation` uses degrees.
`Color3` colors use sRGB 0..1.
