# Sun, sky, lamps, fog, and screen effects

## Lighting
| Property | Meaning |
|---|---|
| `ClockTime` 0..24, `TimeOfDay` | Position of the sun; night has a dim moon and stars |
| `GeographicLatitude` | Tilt of the sun's path, changes the direction of shadows |
| `Brightness` | Strength of the sun; default 2 |
| `Ambient`, `OutdoorAmbient` | Even light; the brighter of the two is used. Lower it for sharper contrast |
| `ColorShift_Top` | Added sun color |
| `ExposureCompensation` | In stops: +1 = twice as bright |
| `GlobalShadows` | Sun shadows (default `true`), up to 250 studs from the camera |
| `FogColor FogStart FogEnd` | Simple fog |

Children of `Lighting` that have an effect:
- `Atmosphere`: `Density Haze Color`.
- `Sky`: `StarCount CelestialBodiesShown`. The sky is always a gradient that follows `ClockTime`; skybox images are not
  supported yet.
- `BloomEffect` (`Intensity Size Threshold`), `ColorCorrectionEffect` (`Brightness Contrast Saturation TintColor`, plus an extra
  `Vignette` 0..1 that darkens the corners of the screen), `BlurEffect` (`Size`), `DepthOfFieldEffect` (topic `camera`). All of
  them may also be placed inside the camera.

## Lamps
`PointLight`, `SpotLight`, `SurfaceLight` inside a Part or Attachment: `Color Brightness Range Enabled`, and for the last two
`Angle Face`. `Range` is at most 120. Lamps do not cast shadows; only the sun does, so lamp light can pass through walls. The
direction of a SpotLight follows `Face`, by default `Front` (-Z of the part).

```luau
Stage.Duration = 1
local Lighting = game:GetService("Lighting")
Lighting.ClockTime = 20.5
Lighting.Ambient = Color3.fromRGB(18, 20, 34)
Lighting.OutdoorAmbient = Color3.fromRGB(18, 20, 34)

local bloom = Instance.new("BloomEffect")
bloom.Intensity, bloom.Size, bloom.Threshold = 0.6, 24, 1
bloom.Parent = Lighting

local grade = Instance.new("ColorCorrectionEffect")
grade.Contrast, grade.Saturation = 0.12, 0.08
grade.TintColor = Color3.fromRGB(255, 244, 232)
grade.Parent = Lighting

local lamp = Instance.new("Part")
lamp.Anchored, lamp.Size = true, Vector3.one
lamp.CFrame = CFrame.lookAt(Vector3.new(4, 9, 4), Vector3.zero)
lamp.Transparency = 1
lamp.Parent = workspace
local spot = Instance.new("SpotLight")
spot.Brightness, spot.Range, spot.Angle = 6, 40, 50
spot.Color = Color3.fromRGB(255, 200, 140)
spot.Parent = lamp
```
