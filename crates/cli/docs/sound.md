# Sound and Synth: music and sound effects

A `Sound` anywhere inside `workspace` or `SoundService`: `SoundId` (file path), `Volume` (default 0.5), `PlaybackSpeed`,
`Looped`, `TimePosition`, `TimeLength`, `SoundGroup`; `:Play :Stop :Pause :Resume`; `Loaded Played Stopped Ended DidLoop`.
Volume and speed may be tweened. Formats: wav, mp3, ogg, flac. `record` mixes the sound into the MP4; `check` and `shot` do not
play it. A Sound from a Roblox file with `Playing = true` starts as soon as it is inside the scene.

Sounds stay at their original levels by default. For placed Foley, enable camera-relative balance and falloff below. Effects such as `ReverbSoundEffect` are ignored.

## Synth
Sound effects without files. `Synth.Save(name, { Seed, Reverb, Layers })` writes `synth/<name>.wav` in the project folder and
returns its path. The `synth/` folder belongs to the tool: its contents are overwritten every time the scene runs.

Layers: `Wave` (`Sine Triangle Square Saw Noise`), `Frequency` in Hz (a number or `{start, end}`), `Start`, `Duration`, `Volume`,
`Pan` (-1..1), `Attack Decay Sustain Release`, `Filter = { Pass = "Low"|"High"|"Band", Cutoff = number or {start, end},
Resonance = 0.707 }`. `Reverb = { Mix = 0..1, Decay = seconds }`.

```luau
Stage.Duration = 1

local thud = Synth.Save("thud", {
	Reverb = { Mix = 0.15, Decay = 0.6 },
	Layers = {
		{ Wave = "Sine", Frequency = { 140, 45 }, Duration = 0.35, Volume = 0.9, Decay = 0.3, Sustain = 0 },
		{ Wave = "Noise", Duration = 0.08, Volume = 0.4, Decay = 0.07, Sustain = 0, Filter = { Pass = "Low", Cutoff = 1800 } },
	},
})
local sound = Instance.new("Sound")
sound.SoundId = thud
sound.Volume = 0.8
sound.Parent = game:GetService("SoundService")
task.delay(0.4, function()
	sound:Play()
end)
```

A sound exactly on the frame of an event feels much stronger; attach it with `Timeline:Call` or a `Marker`.


### Camera-relative Foley

Set the `SpatialSound` attribute to true on a Sound parented to a BasePart or Attachment.
The current camera is the listener. `RollOffMinDistance` sets the unity-gain radius and
`RollOffMaxDistance` is the silent radius. Balance and gain follow the scene each frame.
Keep music, dialogue beds and pre-panned mixes unmarked to preserve their stereo levels.
This film mode provides distance and stereo balance. It does not simulate occlusion or HRTFs.
See `examples/production/main.luau` for a test with a camera listener.
