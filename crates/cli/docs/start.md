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
| `Stage:Finish()` | Finish now; this frame is not recorded |
| `Stage:Import("file")` | Load `.glb` `.gltf` `.rbxm` `.rbxmx`; returns a Model without a Parent. See `import` |
| `Stage.Time` | The current second |
| `Stage.FPS`, `Stage.Size` | Recording settings; `Size` is a Vector2 in pixels |

## Units
1 stud = 1 unit. Y is up, forward = -Z, X is right. `CFrame.Angles` uses radians, `Orientation` uses degrees.
`Color3` colors use sRGB 0..1.


## Local editor and fixture set

Run `python tools/scene_editor.py --exe target/release/voidcam.exe` from the Voidcam
checkout on a desktop with Tk installed. Position blocks in the top view or use the
form for transform, dimensions, colour, camera and preview time. Import a GLB, glTF,
RBXM or RBXMX under the scene folder. Imported models retain their materials and
use transform and animation tracks. The preview shows their actual geometry; the top view uses
a placement proxy. Keep the files the asset references inside the project as well.
Save editable JSON or export Luau next to the assets or in an ancestor folder.

Choose Transform, Size, Color or Camera under Track keys. Set the preview time and
save the values currently in the form as a key. The Camera track keys viewpoint,
focus and field of view. Use Apply for the base pose or double-click a key to load
its values into the form. Click or drag the time ruler to move the playhead across the visible tracks. Scenes without camera keys retain start/end interpolation.
Select Animation on an imported model and enter a clip name from its AnimationController.
Add a cue to play it at the selected time, with speed and fade in seconds. Leave the clip
name empty to cue a stop. Preview calls `voidcam shot` at the requested time.

The examples under `examples/production` include animated faces, exact mesh casts,
editable voxel chunks, and a deterministic local session replay. The replay
compares two tick rates, simulates input latency, and drops old commands when a
player leaves. It runs in the scene clock and opens no network sockets.


### Local player replication and input capture

Start `python tools/session_relay.py host --record captured_input.luau` and open
two clients with `python tools/session_relay.py client --name Amber` and a different
name for the second player. With the client focused, use WASD, arrow keys or drag away
from the centre of the pad. On Windows, pass `--gamepad 0` (slot 0 to 3) to use an
XInput-compatible controller's left stick. Keyboard overrides the mouse, which overrides
the stick. Losing focus stops movement.
Clients receive snapshots from one authoritative loopback server. The host rejects
stale sequence numbers and records inputs received on its clock. Stop the host
with Ctrl+C to save its input log, then provide that log to
`examples/production/captured_session_probe.luau`. The host capture contains authoritative movement cues for all clients.
To record one client's device cues, start it with `--device-cues input.luau`.
Run the resulting module with `require("./input")(0)` at scene start. Each cue
calls `Stage:QueueInput` on the virtual clock and dispatches `UserInputService` events
for keyboard, mouse or gamepad. Simulated input supports key state, mouse position,
gamepad state and last-input-type lookups.

Use `Stage:AddTestPlayer(name, userId, isLocal)` to make a player for a rehearsal.
Choose at most one local player. `Stage:ReceiveTestRemote(player, event, ...)` queues
`RemoteEvent.OnServerEvent` as that test player. Ordinary `FireServer`, `FireClient`,
and `FireAllClients` dispatch between the server and selected client within the same VM.
`Stage:RemoveTestPlayer(player)` triggers removal. Separate client VMs, live Roblox
replication, automatic character spawning and datastores are outside this test environment.


For a rehearsal across hosts, supply the server certificate and private key to
`host --listen <IPv4> --certificate <chain> --private-key <key> --join-key-file <file>`.
Pass `client --host <certificate hostname> --ca-file <trust anchor> --join-key-file <file>`
on each client. The same join key is supplied as a local file. The client verifies
the certificate and hostname. The relay expires a disconnected client after five seconds
without input or a snapshot request, then records its leave.
