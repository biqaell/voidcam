# panggung

Plays Roblox-style scenes from a Luau script, without Roblox Studio and without opening a window, and records them to MP4. Made for
AI agents: the API reference is inside the binary, `check` reports problems without a GPU, and `shot` returns images an AI can look
at. ("Panggung" is Indonesian for "stage".)

Status: version 0.1, tested on a single Windows PC so far (Intel HD 620). `shot`, `record`, and GLB import are proven there. macOS and
Linux are untested. `convert` is experimental: meshes from a GLB do not show up in Roblox Studio yet. GLB files that already contain
bones and animation are untested as well.

## Install
**Windows:** download the zip from the [latest release](https://github.com/skenarix-oss/panggung/releases/latest), extract it, and put
the folder in your `PATH`. Install ffmpeg 4.4 or newer with `winget install Gyan.FFmpeg`, then run `panggung info`.

**From source:**
1. A recent Rust from <https://rustup.rs> (tested with 1.101), plus a C++ compiler (Windows: Visual Studio Build Tools).
2. ffmpeg 4.4 or newer: Windows `winget install Gyan.FFmpeg`, macOS `brew install ffmpeg`, Linux `sudo apt install ffmpeg`.
3. In this folder:
   ```sh
   cargo install --path crates/cli
   panggung info
   ```

`panggung info` shows the GPU and encoder that will be used. Without a suitable GPU, Windows falls back to WARP (software, slow).
Environment variables: `PANGGUNG_FFMPEG` points to a specific ffmpeg, `WGPU_BACKEND=dx12` or `vulkan` forces a GPU backend.

## Quick start
```sh
panggung new film
panggung docs start
panggung check film/main.luau
panggung shot film/main.luau --time 1 --time 3 -o check.png
panggung record film/main.luau -o film.mp4
```

A new project is truly empty. Code samples for every feature are in `panggung docs <topic>`.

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

All options: `panggung <command> --help`.

## Guarantees
- **Virtual time.** Frame n is at second `n / fps`. A slow computer only makes the recording take longer, never choppy.
- **Repeatable.** The content of a scene is the same on every run, unless the script walks a table keyed by Instance (`panggung docs
  language`). Pixels can differ slightly between GPUs, and text depends on the installed fonts.
- **Empty.** No sample scenes, styles, or bundled assets.
- **Limited to the project folder.** Scripts only read files in the folder of their scene and only write to `synth/` inside it. There is
  no internet access. The MCP tools are limited to the folder given when the server starts.
- **Not silent.** Unsupported Roblox features give a warning or an error. Those without a warning yet are listed in
  `panggung docs limits`.
- **Old files are safe.** `record` replaces the destination only once the picture is complete. Ctrl+C leaves no file behind. A failed
  sound mix becomes a warning, and the video is still saved.

The `synth/` folder belongs to the tool: its contents are overwritten every time a scene that uses `Synth` runs.

## Connecting an AI agent
Replace the path with your video project folder. The panggung MCP tools only read and write inside that folder.

**Claude Code**
```sh
claude mcp add panggung -- panggung mcp C:/path/to/project
```
To teach Claude the workflow, copy `skills/panggung` to `.claude/skills/` in your project or home folder.

**Codex** (`~/.codex/config.toml`)
```toml
[mcp_servers.panggung]
command = "panggung"
args = ["mcp", "C:/path/to/project"]
tool_timeout_sec = 3600
```

**Cursor** (`.cursor/mcp.json`)
```json
{ "mcpServers": { "panggung": { "command": "panggung", "args": ["mcp", "C:/path/to/project"] } } }
```

For other agents that can run commands it is enough to say: "run `panggung docs start` first".

## Development
The structure of the code and its data conventions are in [ARCHITECTURE.md](ARCHITECTURE.md).
```sh
cargo clippy --workspace --all-targets
cargo test --workspace
```

## License
MIT or Apache-2.0, at your option: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE). ffmpeg is a separate program with its
own license and is not included.

The binary contains third-party libraries, including `option-ext`, which is licensed under MPL-2.0. When you redistribute
`panggung.exe`, include [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) together with both license files above.

panggung is not affiliated with or endorsed by Roblox Corporation.
