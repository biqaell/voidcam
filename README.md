<div align="center">

# voidcam

**The headless 3D camera for AI agents.**

### Don't render. Just record.

Write a scene in Luau and record it straight to MP4. Fully headless, no Roblox Studio, no dedicated GPU.

[![CI](https://github.com/biqaell/voidcam/actions/workflows/ci.yml/badge.svg)](https://github.com/biqaell/voidcam/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/biqaell/voidcam)](https://github.com/biqaell/voidcam/releases/latest)
[![License](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue)](#license)

<img src="docs/demo.gif" alt="Typed code shapes a drop of liquid metal, a glowing manta ray leaps out of a purple sea in front of a ringed planet, and the title voidcam appears" width="800">

*This whole video is [one Luau file](examples/manta/main.luau): no models, no textures, no sound files. [Watch all 29 seconds with sound](docs/demo.mp4).*

**[Install](#install)** · **[Try it](#try-it)** · **[Use it with an AI agent](#use-it-with-an-ai-agent)** · **[Speed](#speed)** · **[Commands](#commands)**

</div>

## Why voidcam
- **Don't render. Just record.** The GPU draws every frame the way a game does, so there is no slow offline render. On a 2016 laptop,
  simple scenes record in about real time.
- **Runs on modest hardware.** Integrated graphics are enough, and simple scenes use about 260 MB of RAM.
- **One 21 MB program.** No editor to install. The only extra is ffmpeg.
- **Made for the agent loop.** An AI agent writes the scene, `check`s it, looks at the frames from `shot`, fixes it, and records. The API
  reference is inside the program, and there is an MCP server.
- **Never drops a frame.** Time is virtual: a slower computer takes longer, but the video stays smooth.
- **An API many people know.** Parts, CFrames, tweens, particles, and Motor6D rigs work like in Roblox.

## Hours become minutes
Path tracing a stylized film on a modest computer means leaving it on overnight, then finding the mistake in the morning. voidcam draws
like a game instead:

| 1080x1920, four CPU cores, no GPU | Time per frame | 90 seconds at 30 fps (calculated) |
|---|---|---|
| Blender Cycles, 10 samples, a simple scene of blocks | 27 s | about 20 hours |
| voidcam, a character of 630,000 triangles | 1.07 s | about 50 minutes |

That is about 25 times faster per frame. The two scenes are not the same, so read it as a rough guide, not a benchmark.

What you feel most is the second try. On a 2016 laptop with integrated graphics, a 360x640 preview of a whole 94-second film takes about
four minutes, with three recordings running side by side. Spot a mistake, fix it, and watch it again before the coffee is cold.

Cycles is still the better choice when light, reflections, and shadows must be physically accurate. voidcam is for stylized scenes, where
that accuracy rarely pays for the wait.

## What you can make
<img src="docs/grove.jpg" alt="Giant glowing mushrooms on a grassy island at night, casting colored cones of light, with a full moon behind them and their reflections in still water">

*[This grove](examples/grove/main.luau) is code too: every mushroom, hill, and blade of grass is modeled in the script. Lamp shadows, light
beams, and reflections included, its six seconds record in nine on the same 2016 laptop.*

| | |
|---|---|
| **Build** | Parts, polygon modeling, booleans, sweeps, and lofts, or import a GLB or Roblox model |
| **Move** | Keyframe curves, tweens, skeletons, inverse kinematics, and rigid-body physics |
| **Light** | Sun and sky, lamps with shadows, light beams, fog, bloom, and depth of field |
| **Finish** | Particles, trails, text and GUI, and motion blur that a script can turn up only for the fast shots |
| **Hear** | Your own sound files, or effects synthesized from code |

Every topic is documented inside the program: `voidcam docs`.

## Install
**Windows**, in PowerShell:
```powershell
winget install Gyan.FFmpeg
irm https://raw.githubusercontent.com/biqaell/voidcam/main/install.ps1 | iex
```
The [script](install.ps1) downloads the latest release, verifies its checksum, and adds it to your `PATH`. You can also take the zip from
[Releases](https://github.com/biqaell/voidcam/releases/latest) yourself. The program is not code-signed, so SmartScreen may warn.

**From source** (needs [Rust](https://rustup.rs), a C++ compiler, and ffmpeg 4.4 or newer):
```sh
cargo install --git https://github.com/biqaell/voidcam voidcam
```

Then run `voidcam info` to see the GPU and encoder that will be used.

## Try it
```sh
voidcam new film
voidcam check film/main.luau
voidcam shot film/main.luau --time 1 --time 3 -o check.png
voidcam record film/main.luau -o film.mp4
```

A scene is ordinary Luau:
```luau
Stage.Duration = 3

local box = Instance.new("Part")
box.Anchored, box.Size = true, Vector3.one * 3
box.Color, box.Material = Color3.fromRGB(255, 120, 40), Enum.Material.Wood
box.Parent = workspace

local spin = Timeline.new()
spin:Key(box, "CFrame", 0, CFrame.new(0, 2, 0))
spin:Key(box, "CFrame", 3, CFrame.new(0, 2, 0) * CFrame.Angles(0, math.pi / 2, 0))
spin:Play()

workspace.CurrentCamera.CFrame = CFrame.lookAt(Vector3.new(6, 6, 10), Vector3.new(0, 2, 0))
```
Start with `voidcam docs start`, or open an example: [small](examples/void/main.luau),
[mushroom grove](examples/grove/main.luau), or [the demo above](examples/manta/main.luau).

## Use it with an AI agent
Replace the path with your video project folder. The MCP tools only read and write inside that folder.

**Claude Code**
```sh
claude mcp add voidcam -- voidcam mcp C:/path/to/project
```
To teach Claude the workflow, copy `skills/voidcam` to `.claude/skills/` in your project or home folder.

**Codex** (`~/.codex/config.toml`)
```toml
[mcp_servers.voidcam]
command = "voidcam"
args = ["mcp", "C:/path/to/project"]
tool_timeout_sec = 3600
```

**Cursor** (`.cursor/mcp.json`)
```json
{ "mcpServers": { "voidcam": { "command": "voidcam", "args": ["mcp", "C:/path/to/project"] } } }
```

For other agents that can run commands it is enough to say: "run `voidcam docs start` first".

## Speed
The slowest of several runs, measured on an Intel i5-7200U (2016) with integrated HD Graphics 620 and 12 GB of RAM, at 1280x720 and 30 fps, including encoding:

| Scene | Video | Time to record |
|---|---:|---:|
| [The demo above](examples/manta/main.luau), one run: a sea, a manta, and a drop reshaped every frame, hundreds of sounds | 29 s | 70 s |
| [Small example](examples/void/main.luau): 331 parts, particles, bloom, sound | 9 s | 8.1 s |
| Effect-heavy character entrance with smoke, lightning, and a textured GLB | 12 s | 12.3 s |
| Two skinned meshes bending on a plain floor | 3 s | 1.7 s |

Motion blur multiplies the work: `--motion-blur 8` draws every frame eight times, so expect a multiple of these times.
Set `Stage.MotionBlur` in the scene to spend that only on the shots that need it.

## Commands
| Command | Purpose |
|---|---|
| `new <folder>` | Empty project |
| `check <scene> [--json]` | Run without a GPU: errors with line numbers, warnings, problems that can be computed |
| `shot <scene> --time 3.2 -o check.png` | Image at a given second |
| `record <scene> -o video.mp4` | Record; default 1280x720, 30 fps |
| `tree <file>` | Contents of a Roblox file, GLB, or scene |
| `convert <in> <out>` | Between Roblox formats, and from GLB or scenes to Roblox formats (experimental) |
| `docs [topic]` | API reference |
| `mcp [folder]` | MCP server |
| `info` | GPU, encoder, version |

All options: `voidcam <command> --help`.

## Guarantees
- **Virtual time.** Frame n is at second `n / fps`. A slow computer only makes the recording take longer, never choppy.
- **Repeatable.** The content of a scene is the same on every run, unless the script walks a table keyed by Instance (`voidcam docs
  language`). Pixels can differ slightly between GPUs, and text depends on the installed fonts.
- **Empty.** No sample scenes, styles, or bundled assets.
- **Limited to the project folder.** Scripts only read files in the folder of their scene and only write to `synth/` inside it. There is
  no internet access. The MCP tools are limited to the folder given when the server starts.
- **Not silent.** Unsupported Roblox features give a warning or an error. Those without a warning yet are listed in
  `voidcam docs limits`.
- **Old files are safe.** `record` replaces the destination only once the picture is complete. Ctrl+C leaves no file behind. A failed
  sound mix becomes a warning, and the video is still saved.

The `synth/` folder belongs to the tool: its contents are overwritten every time a scene that uses `Synth` runs.

## Status
Version 0.1, tested on one Windows PC so far. Expect rough edges, and please [report them](https://github.com/biqaell/voidcam/issues).
- macOS and Linux have no download yet and have not been tried on real hardware.
- `convert` is experimental: meshes from a GLB do not show up in Roblox Studio yet.
- GLB files that already contain bones and animation are untested. There is no automatic rigging.
- Everything else that is missing is listed in [`voidcam docs limits`](crates/cli/docs/limits.md).

## Contributing
See [CONTRIBUTING.md](CONTRIBUTING.md) and [ARCHITECTURE.md](ARCHITECTURE.md). Made something with voidcam? Open an issue and show it.

## License
MIT or Apache-2.0, at your option: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE). ffmpeg is a separate program with its
own license and is not included.

The binary contains third-party libraries, including `option-ext`, which is licensed under MPL-2.0. When you redistribute
`voidcam.exe`, include [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) together with both license files above.

voidcam is not affiliated with or endorsed by Roblox Corporation.
