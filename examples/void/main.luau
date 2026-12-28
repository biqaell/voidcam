-- The demo from the README. Everything is made in code: no models, textures, or sound files.
Stage.Duration = 9

local V, CF, rad = Vector3.new, CFrame.new, math.rad
local LAND = 2.9 -- the second the hero hits the ground
local VIOLET, CYAN = Color3.fromRGB(150, 70, 255), Color3.fromRGB(70, 210, 255)
local random = Random.new(7)

-- Light ---------------------------------------------------------------------------------------
local Lighting = game:GetService("Lighting")
Lighting.ClockTime = 1
Lighting.Brightness = 1.6
Lighting.Ambient = Color3.fromRGB(92, 80, 142)
Lighting.OutdoorAmbient = Lighting.Ambient
local sky = Instance.new("Sky")
sky.StarCount, sky.CelestialBodiesShown = 5000, false
sky.Parent = Lighting
local bloom = Instance.new("BloomEffect")
bloom.Intensity, bloom.Size, bloom.Threshold = 0.7, 30, 1
bloom.Parent = Lighting
local grade = Instance.new("ColorCorrectionEffect")
grade.Contrast, grade.Saturation, grade.Vignette = 0.12, 0.1, 0.35
grade.Parent = Lighting

local function part(size, cf, color, material, parent)
	local p = Instance.new("Part")
	p.Anchored, p.Size, p.CFrame, p.Color = true, size, cf, color
	p.Material = material or Enum.Material.SmoothPlastic
	p.Parent = parent or workspace
	return p
end

local function lamp(position, color, brightness, range)
	local p = part(Vector3.one, CF(position), color)
	p.Transparency = 1
	local light = Instance.new("PointLight")
	light.Color, light.Brightness, light.Range = color, brightness, range
	light.Parent = p
	return light
end
lamp(V(-7, 11, -15), Color3.fromRGB(255, 226, 205), 4, 46)
lamp(V(-14, 5, 6), CYAN, 4, 34)
lamp(V(12, 6, 6), VIOLET, 6, 36)
local burst = lamp(V(0, 2, 0), CYAN, 0, 40)

-- The island: tiles fly up out of the void, then ripple when the hero lands ------------------
local tiles = {}
local block = Mesh.Block(V(2.86, 2, 2.86))
block:Bevel({ Sharper = 60 }, 0.12, 2)
for x = -6, 6 do
	for z = -6, 6 do
		local far = math.sqrt(x * x + z * z)
		if far < 6.4 then
			local tile = block:ToPart()
			tile.Anchored, tile.Material = true, Enum.Material.Slate
			tile.Color = Color3.fromRGB(122, 110, 168):Lerp(Color3.fromRGB(72, 66, 112), random:NextNumber())
			tile.Parent = workspace
			local glow = part(V(2.3, 0.1, 2.3), CF(0, -90, 0), CYAN:Lerp(VIOLET, far / 6), Enum.Material.Neon)
			table.insert(tiles, {
				part = tile, glow = glow, far = far, x = x * 3, z = z * 3,
				start = -0.35 + far * 0.15 + random:NextNumber() * 0.25,
				spin = random:NextUnitVector(), drop = random:NextNumber(18, 34), lift = random:NextNumber(-0.18, 0.18),
			})
		end
	end
end

local rocks = {}
for i = 1, 46 do
	local a, r = random:NextNumber(-0.25, math.pi + 0.25), random:NextNumber(25, 60)
	local s = random:NextNumber(0.8, 3.4)
	local neon = i % 6 == 0
	local p = part(Vector3.one * s, CF(), if neon then VIOLET else Color3.fromRGB(120, 108, 170), if neon then Enum.Material.Neon else Enum.Material.Slate)
	table.insert(rocks, { part = p, at = V(math.cos(a) * r, random:NextNumber(-9, 20), math.sin(a) * r), axis = random:NextUnitVector(), speed = random:NextNumber(0.2, 0.7) })
end

local TweenService = game:GetService("TweenService")
local function island(t)
	for _, tile in tiles do
		local k = math.clamp((t - tile.start) / 1.1, 0, 1)
		local e = TweenService:GetValue(k, Enum.EasingStyle.Back, Enum.EasingDirection.Out)
		local y = -1 + tile.lift - tile.drop * (1 - e)
		local since = t - LAND - tile.far * 0.075
		local wave = if since > 0 then math.exp(-since * 3.2) * math.sin(since * 13) * (1.5 - tile.far * 0.12) else 0
		if tile.far < 1.2 then wave = -math.abs(wave) * 0.3 end
		local cf = CF(tile.x, y + wave, tile.z) * CFrame.fromAxisAngle(tile.spin, (1 - k) * 3)
		tile.part.CFrame = cf
		-- A ring of light runs outward with the ripple.
		local heat = if since > 0 then math.exp(-since * 2.4) else 0
		tile.glow.CFrame = cf * CF(0, 0.97, 0)
		tile.glow.Transparency = 1 - heat * 0.9
	end
	for _, rock in rocks do
		rock.part.CFrame = CF(rock.at + V(0, math.sin(t * rock.speed + rock.at.X) * 1.2, 0)) * CFrame.fromAxisAngle(rock.axis, t * rock.speed)
	end
end

-- The hero ------------------------------------------------------------------------------------
local hero = Instance.new("Model")
local function limb(name, size, color, material)
	local p = Instance.new("Part")
	p.Name, p.Size, p.Color, p.Material = name, size, color, material or Enum.Material.SmoothPlastic
	p.Parent = hero
	return p
end
local function joint(name, a, b, c0, c1)
	local m = Instance.new(if name then "Motor6D" else "Weld")
	m.Part0, m.Part1, m.C0, m.C1 = a, b, c0, c1 or CFrame.identity
	m.Name = name or "Weld"
	m.Parent = a
	return m
end
local HAIR = Color3.fromRGB(255, 92, 150)
local SUIT, SKIN, DARK = Color3.fromRGB(108, 72, 220), Color3.fromRGB(246, 208, 168), Color3.fromRGB(58, 58, 92)
local torso = limb("HumanoidRootPart", V(2, 2, 1), SUIT)
torso.Anchored = true
local head = limb("Head", V(1.25, 1.25, 1.25), SKIN)
local J = { Neck = joint("Neck", torso, head, CF(0, 1, 0), CF(0, -0.62, 0)) }
for _, s in { -1, 1 } do
	local side = if s < 0 then "L" else "R"
	local arm, leg = limb("Arm" .. side, V(1, 2, 1), SUIT), limb("Leg" .. side, V(1, 2, 1), DARK)
	J["Arm" .. side] = joint("Arm" .. side, torso, arm, CF(1.5 * s, 0.6, 0), CF(0, 0.6, 0))
	J["Leg" .. side] = joint("Leg" .. side, torso, leg, CF(0.5 * s, -1, 0), CF(0, 1, 0))
	joint(nil, arm, limb("Hand", V(1.04, 0.5, 1.04), SKIN), CF(0, -0.78, 0))
	joint(nil, leg, limb("Shoe", V(1.06, 0.45, 1.12), Color3.fromRGB(235, 235, 245)), CF(0, -0.79, -0.04))
	joint(nil, head, limb("Eye", V(0.17, 0.36, 0.06), Color3.fromRGB(24, 20, 34)), CF(0.24 * s, 0.05, -0.62))
end
joint(nil, head, limb("Hair", V(1.36, 0.5, 1.36), HAIR), CF(0, 0.52, 0.04))
joint(nil, head, limb("HairBack", V(1.36, 0.9, 0.4), HAIR), CF(0, 0.1, 0.52))
joint(nil, torso, limb("Belt", V(2.04, 0.22, 1.04), DARK), CF(0, -0.88, 0))
local core = limb("Core", V(0.55, 0.55, 0.1), CYAN, Enum.Material.Neon)
joint(nil, torso, core, CF(0, 0.3, -0.52) * CFrame.Angles(0, 0, rad(45)))
hero.PrimaryPart = torso
hero.Parent = workspace

local act = Timeline.new()
local function pose(t, p, easing)
	for name, m in J do
		local a = p[name] or { 0, 0, 0 }
		act:Key(m, "Transform", t, CFrame.Angles(rad(a[1]), rad(a[2]), rad(a[3])), easing)
	end
end
local function root(t, y, pitch, easing)
	act:Key(torso, "CFrame", t, CF(0, y, 0) * CFrame.Angles(rad(pitch), 0, 0), easing)
end
local FALL = { Neck = { 12, 0, 0 }, ArmL = { 0, 0, -128 }, ArmR = { 0, 0, 128 }, LegL = { -18, 0, -8 }, LegR = { 26, 0, 8 } }
local CROUCH = { Neck = { -4, 0, 0 }, ArmL = { -38, 0, -34 }, ArmR = { 28, 0, 18 }, LegL = { 62, 0, -10 }, LegR = { -34, 0, 12 } }
local IDLE = { Neck = { 6, 0, 0 }, ArmL = { 0, 0, -7 }, ArmR = { 0, 0, 7 }, LegL = { 0, 0, -4 }, LegR = { 0, 0, 4 } }
local POWER = { Neck = { 16, 0, 0 }, ArmL = { 0, 0, -24 }, ArmR = { 172, 0, 8 }, LegL = { 0, 0, -9 }, LegR = { 0, 0, 9 } }
root(0, 60, 0, "Linear")
root(2.2, 60, 0, "Linear")
root(LAND, 2.15, -24, { 0.3, 0, 0.2, 1 })
root(3.75, 2.05, -26, "Sine")
root(4.6, 3, 0, "Sine")
root(9, 3, 0)
pose(0, FALL)
pose(LAND - 0.08, FALL, { "Quad", "Out" })
pose(LAND + 0.06, CROUCH, "Sine")
pose(3.75, CROUCH, "Sine")
pose(4.6, IDLE, "Sine")
pose(5.5, IDLE, { 0.4, -0.3, 0.3, 1.25 })
pose(6.05, POWER, "Sine")
pose(9, POWER)

-- Effects -------------------------------------------------------------------------------------
local function emitter(parent, fields)
	local e = Instance.new("ParticleEmitter")
	for k, v in fields do e[k] = v end
	e.Parent = parent
	return e
end
local ground = part(V(5, 0.2, 5), CF(0, 0.2, 0), VIOLET)
ground.Transparency = 1
local sparks = emitter(ground, {
	Rate = 0, Lifetime = NumberRange.new(0.5, 1.2), Speed = NumberRange.new(16, 34), SpreadAngle = Vector2.new(75, 75),
	Acceleration = V(0, -46, 0), Drag = 1.2, Size = NumberSequence.new(0.34, 0), LightEmission = 1, Brightness = 3,
	Color = ColorSequence.new(CYAN, VIOLET), Orientation = Enum.ParticleOrientation.VelocityParallel,
})
local dust = emitter(ground, {
	Rate = 0, Lifetime = NumberRange.new(0.9, 1.9), Speed = NumberRange.new(9, 20), SpreadAngle = Vector2.new(88, 88),
	Drag = 3.4, Size = NumberSequence.new(1.6, 5), Transparency = NumberSequence.new(0.72, 1), LightEmission = 0.15,
	Color = ColorSequence.new(Color3.fromRGB(120, 105, 170)),
})
local motes = part(V(46, 14, 46), CF(0, 5, 0), VIOLET)
motes.Transparency = 1
emitter(motes, {
	Rate = 45, Lifetime = NumberRange.new(2, 4), Speed = NumberRange.new(0.4, 1.4), Size = NumberSequence.new(0.13, 0),
	LightEmission = 1, Brightness = 2, Color = ColorSequence.new(CYAN, VIOLET),
})

local ends = {}
for i, x in { -0.8, 0.8 } do
	ends[i] = Instance.new("Attachment")
	ends[i].Position = V(x, 0.6, 0.5)
	ends[i].Parent = torso
end
local trail = Instance.new("Trail")
trail.Attachment0, trail.Attachment1 = ends[1], ends[2]
trail.Lifetime, trail.LightEmission, trail.Brightness = 0.35, 1, 3
trail.Color, trail.Transparency = ColorSequence.new(CYAN, VIOLET), NumberSequence.new(0.1, 1)
trail.Parent = torso

local ringMesh = Mesh.Torus(1, 0.035, 72, 10)
local function ring(t, y, from, to, seconds, color)
	local p = ringMesh:ToPart()
	p.Anchored, p.CanCollide, p.CFrame = true, false, CF(0, y, 0)
	p.Material, p.Color, p.Transparency = Enum.Material.Neon, color, 1
	p.Parent = workspace
	local base = p.Size
	act:Drive(p, "Size", function(now)
		local r = from + (to - from) * (1 - (1 - math.clamp((now - t) / seconds, 0, 1)) ^ 3)
		return V(base.X * r, base.Y * 3, base.Z * r)
	end)
	act:Drive(p, "Transparency", function(now)
		local k = (now - t) / seconds
		return if k < 0 or k > 1 then 1 else 0.1 + 0.9 * k * k
	end)
end
ring(LAND, 0.35, 1, 26, 0.9, CYAN)
ring(LAND + 0.12, 0.6, 1, 17, 0.9, VIOLET)
for i = 0, 2 do ring(6.05 + i * 0.16, 1 + i * 2.4, 5.5, 2.6 - i * 0.4, 0.8, if i % 2 == 0 then CYAN else VIOLET) end

local beam = Instance.new("Part")
beam.Shape, beam.Anchored, beam.CanCollide, beam.Material = Enum.PartType.Cylinder, true, false, Enum.Material.Neon
beam.Color, beam.CastShadow = Color3.fromRGB(170, 200, 255), false
beam.Parent = workspace
act:Drive(beam, "Size", function(t)
	local k = math.clamp((t - 6.0) / 0.25, 0, 1)
	local w = 0.42 * k * (1 + 0.18 * math.sin(t * 40)) * (1 - math.clamp((t - 7.1) / 0.5, 0, 1))
	return V(120, math.max(w, 0.01), math.max(w, 0.01))
end)
act:Drive(beam, "Transparency", function(t) return if t < 6 or t > 7.6 then 1 else 0 end)
act:Drive(beam, "CFrame", function() return CF(1.62, 66, 0) * CFrame.Angles(0, 0, rad(90)) end)
act:Drive(burst, "Brightness", function(t)
	return 14 * math.exp(-math.max(t - LAND, 0) * 4) * (if t >= LAND then 1 else 0)
		+ 7 * math.exp(-math.max(t - 6, 0) * 1.4) * (if t >= 6 then 1 else 0)
end)
act:Drive(core, "Transparency", function(t) return 0.15 + 0.15 * math.sin(t * 6) end)

-- Title ---------------------------------------------------------------------------------------
local gui = Instance.new("ScreenGui")
gui.Parent = game:GetService("StarterGui")
local group = Instance.new("CanvasGroup")
group.Size, group.BackgroundTransparency, group.GroupTransparency = UDim2.fromScale(1, 1), 1, 1
group.Parent = gui
local function label(text, y, h, font, color)
	local l = Instance.new("TextLabel")
	l.Text, l.Font, l.TextScaled, l.TextColor3 = text, font, true, color
	l.BackgroundTransparency, l.AnchorPoint = 1, Vector2.new(0, 0.5)
	l.TextXAlignment = Enum.TextXAlignment.Left
	l.Position, l.Size = UDim2.fromScale(0.07, y), UDim2.fromScale(0.5, h)
	l.Parent = group
	return l
end
label("voidcam", 0.44, 0.19, Enum.Font.GothamBold, Color3.new(1, 1, 1))
label("Write Luau. Get an MP4.", 0.575, 0.062, Enum.Font.GothamMedium, Color3.fromRGB(190, 200, 255))
act:Keys(group, "GroupTransparency", { { 6.5, 1, "Sine" }, { 7.1, 0 } })
act:Keys(group, "Position", { { 6.5, UDim2.fromScale(-0.05, 0), { "Quint", "Out" } }, { 7.4, UDim2.fromScale(0, 0) } })

-- Sound ---------------------------------------------------------------------------------------
local function sound(name, spec, volume)
	local s = Instance.new("Sound")
	s.SoundId, s.Volume = Synth.Save(name, spec), volume
	s.Parent = game:GetService("SoundService")
	return s
end
local hum = sound("hum", { Reverb = { Mix = 0.3, Decay = 2 }, Layers = {
	{ Wave = "Saw", Frequency = 55, Duration = 9, Volume = 0.25, Attack = 1.5, Release = 1.5, Filter = { Pass = "Low", Cutoff = { 160, 420 } } },
	{ Wave = "Sine", Frequency = 82.4, Duration = 9, Volume = 0.3, Attack = 2, Release = 1.5 },
} }, 0.6)
local rise = sound("rise", { Layers = {
	{ Wave = "Noise", Duration = 1.9, Volume = 0.35, Attack = 1.3, Release = 0.5, Filter = { Pass = "Band", Cutoff = { 250, 1500 } } },
} }, 0.5)
local whoosh = sound("whoosh", { Layers = {
	{ Wave = "Noise", Duration = 1, Volume = 0.6, Attack = 0.9, Release = 0.05, Filter = { Pass = "Band", Cutoff = { 400, 3200 } } },
} }, 0.6)
local impact = sound("impact", { Reverb = { Mix = 0.3, Decay = 1.8 }, Layers = {
	{ Wave = "Sine", Frequency = { 130, 32 }, Duration = 0.8, Volume = 1, Decay = 0.7, Sustain = 0 },
	{ Wave = "Noise", Duration = 0.35, Volume = 0.6, Decay = 0.3, Sustain = 0, Filter = { Pass = "Low", Cutoff = { 3500, 300 } } },
} }, 1)
local power = sound("power", { Reverb = { Mix = 0.35, Decay = 2 }, Layers = {
	{ Wave = "Saw", Frequency = { 110, 220 }, Duration = 1.6, Volume = 0.35, Decay = 1.4, Sustain = 0, Filter = { Pass = "Low", Cutoff = { 3000, 500 } } },
	{ Wave = "Sine", Frequency = { 880, 440 }, Duration = 0.9, Volume = 0.3, Decay = 0.8, Sustain = 0 },
} }, 0.8)
act:Call(0, function() hum:Play() rise:Play() end)
act:Call(LAND - 1, function() whoosh:Play() end)
act:Call(LAND, function() impact:Play() sparks:Emit(130) dust:Emit(46) trail.Enabled = false trail:Clear() end)
act:Call(6, function() power:Play() sparks:Emit(70) end)
act:Play()

-- Camera --------------------------------------------------------------------------------------
local camera = workspace.CurrentCamera
local function mix(a, b, t, from, to)
	local k = math.clamp((t - from) / (to - from), 0, 1)
	return a + (b - a) * (k * k * (3 - 2 * k))
end
game:GetService("RunService"):BindToRenderStep("Camera", Enum.RenderPriority.Camera.Value, function()
	local t = time()
	island(t)
	local eye, target, fov
	if t < 2.35 then -- the island assembles
		local a = rad(mix(-38, -12, t, 0, 2.6))
		eye, target, fov = V(math.sin(a) * 40, mix(20, 14, t, 0, 2.4), -math.cos(a) * 40), V(0, 1, 0), 50
	elseif t < 4 then -- the landing, from low on the ground
		eye, target, fov = V(6.5, 1.9, mix(-12.5, -10, t, 2.35, 4)), V(0, mix(9, 2.6, t, 2.35, LAND), 0), 58
	else -- orbit up to the title, with room for text on the left
		local a = rad(mix(-34, 8, t, 4, 9))
		local r = mix(9.5, 15, t, 5.2, 7.2)
		eye = V(math.sin(a) * r, mix(2.4, 3.2, t, 4, 7), -math.cos(a) * r)
		local right = V(-math.cos(a), 0, -math.sin(a))
		target = V(0, mix(3.2, 4.6, t, 5.4, 7), 0) - right * mix(0, 4.6, t, 5.6, 7.2)
		fov = 46
	end
	local shake = 0.55 * math.exp(-math.max(t - LAND, 0) * 5) * (if t >= LAND then 1 else 0)
		+ 0.12 * math.exp(-math.max(t - 6, 0) * 2.5) * (if t >= 6 then 1 else 0)
	camera.FieldOfView = fov
	camera.CFrame = CFrame.lookAt(eye, target)
		* CFrame.Angles(math.noise(t * 14, 1) * shake * 0.25, math.noise(t * 14, 2) * shake * 0.25, math.noise(t * 14, 3) * shake * 0.2)
end)
