---
name: voidcam
description: Make Roblox-style 3D animated videos headless from a Luau script and record them to MP4 with voidcam. Use when the user asks for a Roblox-style or blocky 3D video, animation, cutscene, trailer, intro, or scene, or mentions voidcam.
---

# voidcam

`voidcam` plays `main.luau` with a Roblox-style API (Instance, CFrame, TweenService, ParticleEmitter, Lighting, ScreenGui) plus its
own tools (`Stage`, `Timeline`, `Mesh`, `Synth`), and records the result. A scene starts truly empty.

Do not guess the API from what you remember about Roblox. The reference is inside the tool itself and matches its code.

## Steps
1. Read `voidcam docs start` and `voidcam docs limits`. Read other topics when you need them (`voidcam docs` lists them).
2. Write a shot list first: for each shot, how many seconds, what is visible, what moves, where the camera is, and its sound.
3. `voidcam new <folder>`, then write `main.luau`. Split large parts into other modules with `require`.
4. Work in this order: layout and camera, light, motion, effects, text, sound.
5. `voidcam check main.luau --json`. Fix all `errors`. For each entry in `problems`, fix it or make sure it is intended.
6. `voidcam shot main.luau --time <seconds> ... -o check.png` at the start, middle, and end of each shot, then **look at the images**.
7. Repeat 4 to 6 until the images match the plan, and only then `voidcam record main.luau -o video.mp4`.

If the `voidcam` MCP tools are available, use `docs` `write_file` `check` `shot` `record`; `shot` returns the images directly.

## Common mistakes
- `Instance.new("Part")` falls. Set `Anchored = true` on everything that must not fall.
- `Stage.Duration` must be set, or call `Stage:Finish()`.
- `rbxassetid://` is not downloaded. Use files in the project folder, `Mesh`, and `Synth`.
- `CFrame.Angles` uses radians, angles in `Mesh` are degrees.
- Animate `Motor6D.Transform`, not `C0`. Move characters with `Model:PivotTo`.
- Lamps do not cast shadows; the sun (`Lighting.ClockTime`) does.
- `Neon` and `Emissive` only glow when there is a `BloomEffect`.

## Checking images
When looking at the output of `shot`, ask: is the subject immediately visible and not cut off? Is there a difference in brightness
between subject and background? Do feet touch the floor? Do large surfaces look plain and empty? Is the text readable on a phone screen?
Fix the most distracting thing first.

## Saving time
Record only the part you are working on: `--from 3 --to 6 --quality draft`. Use `--motion-blur 8` only for the final recording.
