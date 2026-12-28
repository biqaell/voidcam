# Command line, the meaning of the check report, and MCP

```text
voidcam new <folder>
voidcam check <scene> [--json] [--fps 30] [--size 1280x720] [--to seconds]
voidcam shot <scene> --time 3.2 [--time 5] -o check.png [--size] [--fps] [--msaa 1|4] [--motion-blur N]
voidcam record <scene> -o video.mp4 [--fps 30] [--size 1280x720] [--from] [--to]
                [--motion-blur N] [--msaa 1|4] [--quality draft|high|max]
voidcam tree <file> [--json] [--props] [--depth N]
voidcam convert <in> <out>
voidcam docs [topic | all]
voidcam info
voidcam mcp [folder]
```

- A scene is a `.luau`, `.lua`, `.rbxlx`, or `.rbxl` file. For a place, its active Scripts and LocalScripts are run.
- The project folder = the folder the scene file is in. Scripts cannot read anything outside it.
- `--motion-blur N` computes N samples per frame with a 180 degree shutter: script, physics, and image run N times.
  A script can set `Stage.MotionBlur` instead, so that only fast shots pay for it (topic `start`).
- Vertical, for phones: `--size 720x1280`. The width and height of a video must be even.
- `shot` uses fps to work out the frame; use the same `--fps` as the recording.
- `record` and `shot` stop if the script fails while loading. An error in the middle of the scene does not stop the
  recording, but is reported at the end.

## The `check --json` report
| Key | Content |
|---|---|
| `ok` | `false` when there are script errors |
| `errors` | `{time, message}`; messages start with `file:line:` |
| `problems` | `{kind, time, message}`, see below |
| `warnings` | Unsupported features or missing assets, once per kind |
| `output` | The output of `print` |
| `dropped` | Only through MCP: how many list entries were dropped to keep the report short |
| `duration` `finished` `frames` `parts` `sounds` | `finished = false` means the time limit cut the scene off |
| `max` | The most in a single frame: `draws` `triangles` `particles` `lights` `ui` |
| `characters` | `on_screen` = the fraction of time (0..1) the character is on screen |
| `camera_cuts` | The seconds at which the camera moves instantly |

`kind` in `problems`:
- `through-floor`: a character or moving object enters a wide Anchored block. Sometimes intended (something rising from
  the ground).
- `camera-inside-object`, `empty-screen`, `dark`, `off-screen`: the viewer sees nothing.
- `jump`: an object on screen moves or turns far within one frame.
- `falling`: a part without `Anchored` falls below the world.
- `never-finishes`: `Stage.Duration` is not set. `invalid-number`: a CFrame contains NaN.

`check` does not judge beauty and does not know when one object hides another. Always look at the images from `shot`.

## MCP
`voidcam mcp <folder>` offers the tools `docs` `check` `shot` `record` `tree` `convert` `read_file` `write_file` over stdio.
All paths are relative to that folder and cannot leave it. Files starting with a dot cannot be written.
