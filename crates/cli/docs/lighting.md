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
`Angle Face`. `Range` is at most 120. The
direction of a SpotLight follows `Face`, by default `Front` (-Z of the part).

A lamp passes through walls until it has `Shadows = true` (`PointLight` and `SpotLight`). The part around the lamp does not block
it. `GlobalShadows = false` also turns lamp shadows off. One frame has room for 24 shadow maps: a SpotLight uses 1, a PointLight 6.

## Extra effects for dark scenes
These are attributes that do not exist in Roblox. Each is a strength from 0 to 1; without the attribute the effect is off.

| Attribute | Meaning |
|---|---|
| `Lighting:SetAttribute("AmbientOcclusion", 1)` | Darkens ambient light in corners and under objects, so they look grounded |
| `Lighting:SetAttribute("Reflections", 1)` | Surfaces with `Roughness` below 0.35 mirror what is on screen (puddles, wet floors) |
| `spot:SetAttribute("Beam", 0.5)` | A visible cone of light in the air, cut by objects when `Shadows = true` |

A beam grows with `Brightness` and `Range`: use 0.1..0.3 for a strong lamp that shines toward the camera.

```luau
Stage.Duration = 1
local Lighting = game:GetService("Lighting")
Lighting.ClockTime = 20.5
Lighting.Ambient = Color3.fromRGB(18, 20, 34)
Lighting.OutdoorAmbient = Color3.fromRGB(18, 20, 34)

Lighting:SetAttribute("AmbientOcclusion", 1)
Lighting:SetAttribute("Reflections", 1)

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
spot.Shadows = true
spot:SetAttribute("Beam", 0.4)
spot.Parent = lamp
```
