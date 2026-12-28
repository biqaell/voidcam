# Contributing

Bug reports, scenes that look wrong, and pull requests are all welcome.

## Reporting a problem
Include the output of `voidcam info`, the smallest `main.luau` that shows the problem, and an image from `voidcam shot` if it is visual.

## Changing the code
You need a recent [Rust](https://rustup.rs), a C++ compiler, and ffmpeg in your `PATH`.
```sh
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```
All three must be clean; CI checks them too. [ARCHITECTURE.md](ARCHITECTURE.md) explains how the crates fit together and which decisions are
fixed, for example: no bundled assets or presets, and an unsupported feature must say so instead of being silently ignored.

After changing the recorder or an encoder setting, also record a real scene and look at the video. Some drivers scramble frames without
reporting an error.

Work on the `dev` branch and open pull requests against it. `main` holds the latest release.

Contributions are licensed under MIT or Apache-2.0, like the rest of the project.
