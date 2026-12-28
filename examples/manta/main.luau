-- voidcam promo, 29 seconds. Everything is made in code: no models, textures, or sound files.
-- 0-8 a drop of liquid metal is born from typed code | 8-14 a manta flies over a glowing sea
-- 14-18.4 it dives and breaches | 18.4-25 the facts | 25-29 the world collapses into the title
Stage.Duration = 29

local V, CF, rad, sin, cos, exp, clamp = Vector3.new, CFrame.new, math.rad, math.sin, math.cos, math.exp, math.clamp
local rgb = Color3.fromRGB
local WORLD, DIVE, BREACH, FACTS, COLLAPSE, TITLE = 8, 14, 16, 18.4, 24.9, 26
local CYAN, VIOLET, PINK, GOLD = rgb(60, 220, 255), rgb(140, 80, 255), rgb(255, 80, 170), rgb(255, 190, 110)
local random = Random.new(11)
local Lighting = game:GetService("Lighting")
local camera = workspace.CurrentCamera
local show = Timeline.new()

local function ramp(t, from, to)
	local k = clamp((t - from) / (to - from), 0, 1)
	return k * k * (3 - 2 * k)
end
local function mix(a, b, k) return a + (b - a) * k end
local function after(t, from, speed) return if t < from then 0 else exp(-(t - from) * speed) end
local function outBack(k)
	k = clamp(k, 0, 1) - 1
	return 1 + 2.7 * k ^ 3 + 1.7 * k * k
end

-- Containers that are only in the scene during their part of the film ---------------------------
local void, world = Instance.new("Folder"), Instance.new("Folder")
local function part(parent, size, at, color, material, shape)
	local p = Instance.new("Part")
	p.Anchored, p.CanCollide, p.CastShadow = true, false, false
	p.Size, p.CFrame, p.Color = size, if typeof(at) == "Vector3" then CF(at) else at, color
	p.Material, p.Shape = material or Enum.Material.SmoothPlastic, shape or Enum.PartType.Block
	p.Parent = parent
	return p
end
local function solid(parent, mesh, color, fields)
	local p = mesh:ToPart()
	p.Anchored, p.CanCollide, p.CastShadow, p.Color = true, false, false, color
	for k, v in fields or {} do p[k] = v end
	p.Parent = parent
	return p
end
local function lamp(parent, at, color, brightness, range)
	local p = part(parent, V(0.1, 0.1, 0.1), at, color)
	p.Transparency = 1
	local l = Instance.new("PointLight")
	l.Color, l.Brightness, l.Range = color, brightness, range
	l.Parent = p
	return l, p
end
local function emitter(parent, fields)
	local e = Instance.new("ParticleEmitter")
	for k, v in fields do e[k] = v end
	e.Parent = parent
	return e
end
local function range(a, b) return NumberRange.new(a, b) end
local function fade(...)
	local points, n = {}, select("#", ...)
	for i = 1, n do points[i] = NumberSequenceKeypoint.new((i - 1) / (n - 1), (select(i, ...))) end
	return NumberSequence.new(points)
end

-- Light -------------------------------------------------------------------------------------------
Lighting.GeographicLatitude = 0
Lighting.Ambient = rgb(40, 40, 70)
Lighting.OutdoorAmbient = Lighting.Ambient
local air = Instance.new("Atmosphere")
air.Parent = Lighting
local sky = Instance.new("Sky")
sky.StarCount = 5000
sky.Parent = Lighting
local bloom = Instance.new("BloomEffect")
bloom.Intensity, bloom.Size, bloom.Threshold = 0.75, 36, 1
bloom.Parent = Lighting
local grade = Instance.new("ColorCorrectionEffect")
grade.Contrast, grade.Saturation, grade.Vignette = 0.1, 0.12, 0.4
grade.Parent = Lighting

-- THE DROP ----------------------------------------------------------------------------------------
local HOME = V(0, 1000, 0)
local HIT = { 2, 4, 5, 6, 7.25 } -- the second each typed line takes effect
local orbMesh = Mesh.Icosphere(3, 4)
do -- one smooth sweep of color across the drop
	local lists = {}
	for i = 0, orbMesh.PointCount - 1 do
		local p = orbMesh:Point(i)
		p = if typeof(p) == "Vector3" then p else p.Position
		local k = clamp((p.Y + p.X * 0.6 + 3.5) / 7, 0, 1)
		local slot = math.floor(k * 23)
		lists[slot] = lists[slot] or {}
		table.insert(lists[slot], i)
	end
	for slot = 0, 23 do
		if lists[slot] then
			local k = slot / 23
			orbMesh:PaintPoints(lists[slot], if k < 0.5 then rgb(255, 130, 190):Lerp(rgb(170, 130, 255), k * 2) else rgb(170, 130, 255):Lerp(rgb(120, 235, 255), k * 2 - 1))
		end
	end
end
orbMesh:Shade(180)
local orb = solid(void, orbMesh, rgb(255, 255, 255), { Roughness = 0.55 })
local orbLights = {}
for i, c in { CYAN, PINK, rgb(255, 255, 255), VIOLET, GOLD, CYAN } do
	orbLights[i] = { lamp(void, HOME, c, 0, 34) }
end
local seed = part(void, Vector3.one, HOME, rgb(255, 255, 255), Enum.Material.Neon, Enum.PartType.Ball)
local core = part(void, V(1, 1, 1), HOME, CYAN)
core.Transparency = 1
local burstSparks = emitter(core, {
	Rate = 0, Lifetime = range(0.5, 1.6), Speed = range(10, 42), SpreadAngle = Vector2.new(180, 180), Drag = 2.6,
	Size = fade(0.16, 0.1, 0), Color = ColorSequence.new(rgb(220, 250, 255), PINK), LightEmission = 1, Brightness = 4,
	Orientation = Enum.ParticleOrientation.VelocityParallel, Squash = NumberSequence.new(1.6),
})
local glitter = emitter(core, {
	Rate = 0, Lifetime = range(1.2, 2.6), Speed = range(3, 13), SpreadAngle = Vector2.new(180, 180), Drag = 2,
	Size = fade(0, 0.13, 0.07, 0), Color = ColorSequence.new(CYAN, VIOLET), LightEmission = 1, Brightness = 3,
})
local halo = emitter(core, {
	Rate = 0, Lifetime = range(0.35, 0.35), Speed = range(0, 0), Size = NumberSequence.new(4, 17),
	Transparency = NumberSequence.new(0.35, 1), Color = ColorSequence.new(rgb(150, 210, 255)), LightEmission = 1, Brightness = 1.5,
})
local dustBox = part(void, V(46, 26, 40), HOME, CYAN)
dustBox.Transparency = 1
emitter(dustBox, {
	Rate = 40, Lifetime = range(2.5, 5), Speed = range(0.2, 0.8), Size = fade(0, 0.07, 0.07, 0),
	Color = ColorSequence.new(CYAN, PINK), LightEmission = 1, Brightness = 1.6, SpreadAngle = Vector2.new(180, 180),
})

local ringMesh = Mesh.Torus(1, 0.007, 96, 6)
local function ring(parent, at, from, to, start, seconds, color, tilt)
	local p = solid(parent, ringMesh, color, { Material = Enum.Material.Neon, Transparency = 1 })
	local base = p.Size
	show:Drive(p, "Size", function(t)
		local r = mix(from, to, 1 - (1 - clamp((t - start) / seconds, 0, 1)) ^ 3)
		return V(base.X * r, base.Y * (3 + r * 0.12), base.Z * r)
	end)
	show:Drive(p, "CFrame", function() return CF(at) * (tilt or CFrame.identity) end)
	show:Drive(p, "Transparency", function(t)
		local k = (t - start) / seconds
		return if k < 0 or k > 1 then 1 else 0.15 + 0.85 * k
	end)
end
for i, t in HIT do
	if i < 5 then
		ring(void, HOME, 2.5, 13, t, 0.9, if i % 2 == 0 then PINK else CYAN, CFrame.Angles(rad(70 + i * 9), 0, rad(i * 31)))
	end
end
-- Three comets orbit the drop and draw ribbons.
local comets = {}
for i = 1, 3 do
	local p = part(void, Vector3.one * 0.22, HOME, rgb(255, 255, 255), Enum.Material.Neon, Enum.PartType.Ball)
	local ends = {}
	for j, y in { -0.16, 0.16 } do
		ends[j] = Instance.new("Attachment")
		ends[j].Position = V(0, y, 0)
		ends[j].Parent = p
	end
	local trail = Instance.new("Trail")
	trail.Attachment0, trail.Attachment1, trail.FaceCamera = ends[1], ends[2], true
	trail.Lifetime, trail.LightEmission, trail.Brightness = 0.75, 1, 3
	trail.Color = ColorSequence.new(if i == 1 then CYAN elseif i == 2 then PINK else GOLD, VIOLET)
	trail.Transparency, trail.WidthScale = NumberSequence.new(0.1, 1), NumberSequence.new(1, 0)
	trail.Parent = p
	comets[i] = { part = p, trail = trail, tilt = CFrame.Angles(rad(i * 55), rad(i * 80), rad(20)) }
end

local function updateDrop(t)
	local born = outBack((t - HIT[1]) / 0.55)
	local pull = ramp(t, HIT[5], WORLD - 0.06)
	local scale = born * (1 - pull ^ 2 * 0.97) * (1 + 0.07 * sin(t * 40) * pull)
	seed.Transparency = if t < HIT[1] or t > WORLD - 0.35 then 0 else 1
	local spark = if t < HIT[1] then 0.08 + 0.22 * ramp(t, 0.2, 1.8) + 0.05 * sin(t * 9) else 0.5 * pull
	seed.Size = Vector3.one * math.max(spark, 0.02)
	if t >= HIT[1] and t < WORLD then
		local m = orbMesh:Clone()
		local liquid = ramp(t, HIT[2], HIT[2] + 0.35)
		local kick = after(t, HIT[2], 2.6) * 1.5 + after(t, HIT[3], 4) * 0.8 + after(t, HIT[4], 3.2) * 1.8 + pull * 2.2
		local flow = V(0, -t * 1.5, t * 0.8)
		m:Transform(flow)
		m:Displace(nil, liquid * 1.25 + kick, 2.4 - 0.7 * pull, 2, 3)
		m:Transform(-flow)
		m:Transform(CF(HOME) * CFrame.Angles(0, t * 0.7, 0.2), math.max(scale, 0.01))
		m:UpdatePart(orb)
		orb.Transparency = 0
	else
		orb.Transparency = 1
	end
	local metal = ramp(t, HIT[3], HIT[3] + 0.4)
	orb.Metalness, orb.Roughness = metal, mix(0.55, 0.17, metal)
	for i, l in orbLights do
		local a = t * (0.5 + i * 0.13) + i * 1.05
		l[2].Position = HOME + V(cos(a) * 9, sin(a * 1.3 + i) * 7, sin(a) * 9 - 4)
		l[1].Brightness = (mix(2.6, 7.5, metal) + 9 * after(t, HIT[4], 3)) * (if t < HIT[1] then 0 else 1) * (1 - pull * 0.5)
	end
	for i, c in comets do
		local since = t - HIT[4] - (i - 1) * 0.08
		local a = since * (4.2 + i * 0.5) * (1 + pull * 0.6)
		local r = mix(0.4, 5.4 + i * 0.45, clamp(since / 0.5, 0, 1)) * (1 - pull)
		c.part.CFrame = CF(HOME) * c.tilt * CF(cos(a) * r, sin(a * 2) * 0.5, sin(a) * r)
		c.part.Transparency = if since < 0 then 1 else 0
		c.trail.Enabled = since > 0.05
	end
end
show:Call(HIT[1], function() burstSparks:Emit(70) glitter:Emit(60) halo:Emit(1) end)
show:Call(HIT[2], function() glitter:Emit(90) halo:Emit(1) end)
show:Call(HIT[3], function() burstSparks:Emit(40) halo:Emit(1) end)
show:Call(HIT[4], function() burstSparks:Emit(400) glitter:Emit(160) halo:Emit(2) end)

-- THE SEA -----------------------------------------------------------------------------------------
local RINGS, SPOKES = 62, 84
local seaMesh, seaAt
do
	local points, faces = { V(0, 0, 0) }, {}
	seaAt = { { 0, 0, 1 } }
	for i = 1, RINGS do
		local r = 1.15 * i + 0.9 * (1.12 ^ i - 1)
		for j = 0, SPOKES - 1 do
			local a = (j + (i % 2) * 0.5) / SPOKES * math.pi * 2
			table.insert(points, V(cos(a) * r, 0, sin(a) * r))
			table.insert(seaAt, { cos(a) * r, sin(a) * r, clamp(1.25 - r / 230, 0, 1) })
		end
	end
	local function id(i, j) return if i == 0 then 0 else 1 + (i - 1) * SPOKES + j % SPOKES end
	for j = 0, SPOKES - 1 do table.insert(faces, { 0, id(1, j + 1), id(1, j) }) end
	for i = 1, RINGS - 1 do
		for j = 0, SPOKES - 1 do
			local a, b, c, d = id(i, j), id(i, j + 1), id(i + 1, j), id(i + 1, j + 1)
			if i % 2 == 0 then
				table.insert(faces, { a, b, c })
				table.insert(faces, { b, d, c })
			else
				table.insert(faces, { a, d, c })
				table.insert(faces, { a, b, d })
			end
		end
	end
	seaMesh = Mesh.FromPolygons(points, faces)
	seaMesh:Shade(180)
end
local sea = solid(world, seaMesh, rgb(6, 34, 70), { Roughness = 0.16, DoubleSided = true })

local DIVE_AT, BREACH_AT = V(-203, 0, 0), V(-266, 0, 0)
local function ripple(d, since, height)
	if since <= 0 then return 0 end
	local front = since * 19
	local crown = height * 1.5 * exp(-d * d / (14 + since * 26)) * sin(math.min(since * 5.2, 9)) * exp(-since * 1.7)
	if d > front + 7 then return crown end
	return crown + height * 0.42 * sin((d - front) * 0.72) * exp(-((d - front) / 11) ^ 2) * exp(-since * 0.75)
end
local waveClock = 0
local function wave(x, z, calm)
	return calm * (0.62 * sin(x * 0.115 + z * 0.05 + waveClock * 1.25) + 0.42 * sin(x * 0.07 - z * 0.17 + waveClock * 1.6 + 1.3)
		+ 0.24 * sin(x * 0.31 + z * 0.23 - waveClock * 2.1) + 0.15 * sin(-x * 0.42 + z * 0.51 + waveClock * 2.7)
		+ 0.09 * sin(x * 0.93 + z * 0.4 + waveClock * 3.4))
end
local function updateSea(t, center)
	waveClock = t
	local cx, cz = center.X, center.Z
	local d1, d2 = t - DIVE, (t - BREACH) * (if t > BREACH + 0.3 then 0.6 else 1)
	local near = t > DIVE and t < FACTS
	for i, p in seaAt do
		local x, z = cx + p[1], cz + p[2]
		local y = wave(x, z, p[3])
		if near and p[3] > 0.5 then
			local dx = x - DIVE_AT.X
			y += ripple(math.sqrt(dx * dx + z * z), d1, 1.9)
			if d2 > 0 then
				dx = x - BREACH_AT.X
				y += ripple(math.sqrt(dx * dx + z * z), d2, 2.8)
			elseif t > 15 then -- the water swells before it breaks
				dx = x - BREACH_AT.X
				y += 1.6 * ramp(t, 15, BREACH) ^ 2 * exp(-(dx * dx + z * z) / 60)
			end
		end
		seaMesh:SetPoint(i - 1, V(x, y, z))
	end
	seaMesh:UpdatePart(sea)
end

-- Curved horns that grow out of the sea, each with a glowing vein ---------------------------------
local function circle(r, n)
	local list = {}
	for i = 0, n - 1 do list[i + 1] = Vector2.new(cos(i / n * math.pi * 2) * r, sin(i / n * math.pi * 2) * r) end
	return list
end
for i = 1, 26 do
	local side = if i % 2 == 0 then 1 else -1
	local h, lean = random:NextNumber(16, 46), random:NextNumber(0.5, 1.1)
	local path, veinPath, scales, veinScales = {}, {}, {}, {}
	local steps = 26
	for k = 0, steps do
		local s = k / steps
		local a = s * 2.1
		local at = V(sin(a * 1.4 + i) * 1.4 * s, sin(a) * h * 0.92, (1 - cos(a)) * h * 0.62 * lean)
		table.insert(path, at - V(0, 4, 0))
		local thick = (1 - s) ^ 0.75 * h * 0.085 + 0.05
		table.insert(scales, thick)
		local twist = s * 8 + i
		table.insert(veinPath, at - V(0, 4, 0) + V(cos(twist), 0, sin(twist)) * thick * 0.97)
		table.insert(veinScales, (0.1 + h * 0.006) * (1 - s * 0.7))
	end
	local x = -30 - i * 13 - random:NextNumber(0, 8)
	local z = side * random:NextNumber(30, 74)
	if i > 13 then z = side * random:NextNumber(48, 110) end
	local at = CF(x, 0, z) * CFrame.Angles(0, (if side > 0 then math.pi else 0) + random:NextNumber(-0.7, 0.7), 0)
	local function place(mesh, color, fields)
		mesh:Shade(180)
		mesh:Transform(at)
		return solid(world, mesh, color, fields)
	end
	place(Mesh.Sweep(circle(1, 14), path, { Scale = scales }), rgb(58, 44, 120), { Roughness = 0.3 })
	local tone = if i % 3 == 0 then PINK else CYAN
	local vein = place(Mesh.Sweep(circle(1, 6), veinPath, { Scale = veinScales }), tone, { Emissive = tone })
	-- Light runs through the veins on the word "Light."
	show:Drive(vein, "EmissiveStrength", function(t) return 1.7 + 7 * after(t, 11 + i % 5 * 0.05, 2.2) + 4 * after(t, BREACH, 1.5) end)
end

-- Jellyfish drifting above the water --------------------------------------------------------------
local jellies = {}
do
	local profile = {}
	for k = 0, 14 do
		local a = k / 14 * 1.75
		table.insert(profile, Vector2.new(math.max(sin(a) * 2, 0.001), cos(a) * 1.7))
	end
	local bell = Mesh.Lathe(profile, 30)
	bell:Shade(180)
	for i = 1, 11 do
		local color = ({ PINK, CYAN, VIOLET })[i % 3 + 1]
		local size = random:NextNumber(0.9, 2.3)
		local j = {
			at = V(-26 - i * 19, random:NextNumber(9, 24), (if i % 2 == 0 and i < 7 then 1 else -1) * random:NextNumber(16, 36)),
			size = size, phase = i * 1.7, arms = {},
		}
		j.bell = solid(world, bell, color, { Transparency = 0.45, Roughness = 0.15, DoubleSided = true, Emissive = color, EmissiveStrength = 0.5 })
		j.base = j.bell.Size * size
		j.heart = part(world, Vector3.one * 0.9 * size, j.at, color:Lerp(rgb(255, 255, 255), 0.5), Enum.Material.Neon, Enum.PartType.Ball)
		for k = 1, 5 do
			local ends = {}
			for e = 1, 2 do
				local anchor = part(world, V(0.1, 0.1, 0.1), j.at, color)
				anchor.Transparency = 1
				ends[e] = Instance.new("Attachment")
				ends[e].Parent = anchor
				ends[e + 2] = anchor
			end
			local beam = Instance.new("Beam")
			beam.Attachment0, beam.Attachment1, beam.FaceCamera, beam.Segments = ends[1], ends[2], true, 16
			beam.Width0, beam.Width1, beam.LightEmission, beam.Brightness = 0.22 * size, 0.02, 1, 1.6
			beam.Color, beam.Transparency = ColorSequence.new(color), NumberSequence.new(0.25, 0.9)
			beam.Parent = ends[3]
			j.arms[k] = { top = ends[3], tip = ends[4], beam = beam, a = k / 5 * math.pi * 2 }
		end
		jellies[i] = j
	end
end
local function updateJellies(t)
	for _, j in jellies do
		local beat = sin(t * 2.4 + j.phase)
		local at = j.at + V(sin(t * 0.4 + j.phase), t * 0.25 + beat * 0.35, cos(t * 0.5 + j.phase)) * V(1.2, 1, 1.2)
		j.bell.Size = j.base * V(1 + 0.11 * beat, 1 - 0.13 * beat, 1 + 0.11 * beat)
		j.bell.CFrame = CF(at) * CFrame.Angles(sin(t + j.phase) * 0.12, 0, cos(t * 0.8 + j.phase) * 0.12)
		j.heart.Position = at + V(0, 0.2 * j.size, 0)
		for _, arm in j.arms do
			local out = V(cos(arm.a), 0, sin(arm.a))
			-- Beams bend along the X axis of their ends, so X points down.
			local down = CFrame.fromMatrix(Vector3.zero, V(0, -1, 0), V(1, 0, 0))
			arm.top.CFrame = CF(at + out * 1.1 * j.size + V(0, -0.2, 0) * j.size) * down
			local sway = V(sin(t * 1.7 + j.phase + arm.a), 0, cos(t * 1.4 + arm.a * 2)) * 0.8 * j.size
			arm.tip.CFrame = CF(at + out * 0.7 * j.size + V(0, -6.5, 0) * j.size + sway) * down
			arm.beam.CurveSize0, arm.beam.CurveSize1 = 2.4 * j.size, (2 + beat * 1.5) * j.size
		end
	end
end

-- The planet --------------------------------------------------------------------------------------
local planetMesh = Mesh.Ball(1, 72, 48)
do
	local lists = {}
	for i = 0, planetMesh.PointCount - 1 do
		local p = planetMesh:Point(i)
		p = if typeof(p) == "Vector3" then p else p.Position
		local band = sin(p.Y * 11 + math.noise(p.X * 2, p.Y * 3, p.Z * 2) * 3.4) * 0.5 + 0.5
		local slot = math.floor(clamp(band, 0, 0.999) * 12)
		lists[slot] = lists[slot] or {}
		table.insert(lists[slot], i)
	end
	for slot = 0, 11 do
		if lists[slot] then planetMesh:PaintPoints(lists[slot], rgb(255, 150, 130):Lerp(rgb(110, 80, 190), slot / 11)) end
	end
end
planetMesh:Shade(180)
local planet = solid(world, planetMesh, rgb(255, 255, 255), { Roughness = 0.9, Emissive = rgb(120, 40, 90), EmissiveStrength = 0.35 })
local bands = {}
for i, r in { 1.42, 1.6, 1.74, 2.02, 2.14 } do
	local wide = ({ 0.07, 0.09, 0.03, 0.1, 0.03 })[i]
	bands[i] = solid(world, Mesh.Tube(r + wide, r - wide, 0.004, 120), rgb(255, 205, 190):Lerp(VIOLET, i / 8),
		{ Transparency = 0.35 + i * 0.07, Unlit = true, DoubleSided = true })
	bands[i]:SetAttribute("Base", bands[i].Size)
end
local planetAt, starEnd = 0, V(-660, 28, 0)
local function placePlanet(eye, direction, radius)
	local at = CF((eye + direction.Unit * 400):Lerp(eye + (starEnd - eye).Unit * 400, planetAt)) * CFrame.Angles(rad(17), 0, rad(-19))
	planet.Size, planet.CFrame = Vector3.one * math.max(radius * 1.053, 0.1), at
	for _, b in bands do
		b.Size, b.CFrame = b:GetAttribute("Base") * math.max(radius * 0.526, 0.05), at
	end
end

-- THE MANTA: a grid bent every frame. Body, light lines, horns, and tail share one bend ------------
local SPAN = 10
local function front(s) return -5.2 + 7.9 * s ^ 1.6 end
local function back(s) return 4.5 - 2.6 * sin(math.pi * 0.9 * s ^ 0.8) end
local function thick(s, v)
	local f = math.sqrt(v) * (1 - v) * 2.6
	return f * (1.45 * (1 - s) ^ 1.3 + 0.08 + 0.55 * exp(-(s * 6) ^ 2))
end
local bodyRest, bodyFaces, glowRest, glowFaces = {}, {}, {}, {}
local paint = {}
do
	local across, along = 56, 14
	local round = along * 2
	for i = 0, across do
		local u = (i / across * 2 - 1)
		u = math.sign(u) * math.abs(u) ^ 0.92
		local s = math.abs(u)
		for j = 0, round - 1 do
			local top = j <= along
			local v = if top then j / along else (round - j) / along
			v = 0.5 - 0.5 * cos(v * math.pi)
			local h = thick(s, v)
			table.insert(bodyRest, V(u * SPAN, if top then h * 0.75 else -h * 0.42, mix(front(s), back(s), v)))
			local slot = if top then math.floor(s * 7.9) else 8 + math.floor(s * 3.9)
			paint[slot] = paint[slot] or {}
			table.insert(paint[slot], #bodyRest - 1)
		end
	end
	for i = 0, across - 1 do
		for j = 0, round - 1 do
			local a, b = i * round + j, i * round + (j + 1) % round
			table.insert(bodyFaces, { a, b, b + round, a + round })
		end
	end
end
local function tube(rest, faces, steps, sides, at, radius)
	local first = #rest
	for k = 0, steps do
		local s = k / steps
		local p, q = at(s), at(math.min(s + 0.01, 1.01))
		local frame = CFrame.lookAt(p, q, V(0.03, 1, 0.02))
		for j = 0, sides - 1 do
			local a = j / sides * math.pi * 2
			table.insert(rest, frame * V(cos(a) * radius(s), sin(a) * radius(s), 0))
		end
	end
	for k = 0, steps - 1 do
		for j = 0, sides - 1 do
			local a, b = first + k * sides + j, first + k * sides + (j + 1) % sides
			table.insert(faces, { a, b, b + sides, a + sides })
		end
	end
end
for _, m in { -1, 1 } do
	-- Horns beside the mouth, curling inward.
	tube(bodyRest, bodyFaces, 10, 10, function(s) return V(m * (1.75 - 0.75 * s * s), -0.05 - 0.55 * s * s, -4.1 - 3 * s) end,
		function(s) return 0.46 * (1 - s) ^ 0.5 + 0.03 end)
	-- Light along both edges and three veins across each wing.
	tube(glowRest, glowFaces, 44, 5, function(s) local w = 0.2 + s * 0.79 return V(m * w * SPAN, 0.02, front(w) - 0.02) end,
		function(s) return 0.085 * (1 - s * 0.55) end)
	tube(glowRest, glowFaces, 40, 5, function(s) local w = 0.05 + s * 0.94 return V(m * w * SPAN, 0.02, back(w) + 0.02) end,
		function(s) return 0.055 * (1 - s * 0.4) end)
	for k, v in { 0.24, 0.45, 0.68 } do
		tube(glowRest, glowFaces, 34, 5, function(s)
			local w = 0.1 + s * (0.8 - k * 0.09)
			local at = v + 0.09 * sin(s * 5 + k)
			return V(m * w * SPAN, thick(w, at) * 0.75 + 0.02, mix(front(w), back(w), at))
		end, function(s) return 0.075 * sin(math.pi * clamp(s * 0.94 + 0.05, 0, 1)) + 0.008 end)
	end
	tube(glowRest, glowFaces, 4, 8, function(s) return V(m * 2.05, 0.22, -3.9 + s * 0.5) end, function(s) return 0.17 * sin(math.pi * (0.12 + s * 0.76)) end)
end
tube(bodyRest, bodyFaces, 34, 8, function(s) return V(0, 0.1, 4 + s * 10) end, function(s) return 0.2 * (1 - s) ^ 0.8 + 0.02 end)
tube(glowRest, glowFaces, 34, 5, function(s) return V(0, 0.24 * (1 - s) ^ 0.8 + 0.1, 4 + s * 10) end, function(s) return 0.05 * (1 - s * 0.5) end)

local bodyMesh, glowMesh = Mesh.FromPolygons(bodyRest, bodyFaces), Mesh.FromPolygons(glowRest, glowFaces)
for slot = 0, 11 do
	if paint[slot] then
		bodyMesh:PaintPoints(paint[slot], if slot < 8 then rgb(26, 34, 92):Lerp(rgb(20, 120, 170), slot / 8)
			else rgb(190, 205, 240):Lerp(rgb(80, 110, 200), (slot - 8) / 4))
	end
end
bodyMesh:Shade(180)
glowMesh:Shade(180)
local body = solid(world, bodyMesh, rgb(255, 255, 255), { Roughness = 0.24, DoubleSided = true })
local glow = solid(world, glowMesh, CYAN, { Emissive = CYAN, EmissiveStrength = 3.2 })
body.CastShadow = true

local function bend(p, phase, power)
	local s = math.min(math.abs(p.X) / SPAN, 1)
	local lag = phase - 1.9 * s - clamp(p.Z, -4, 5) * 0.09
	local lift = power * s ^ 1.55 * (sin(lag) + 0.12)
	local x = p.X * (1 - 0.1 * (lift / SPAN) ^ 2 * 4)
	local y = p.Y + lift + sin(phase - 0.5) * -0.3 * (1 - s)
	if p.Z > 4 and s < 0.1 then
		local k = (p.Z - 4) / 10
		x += sin(phase * 0.6 - k * 3.4) * k * 1.7
		y += sin(phase - k * 4) * k * 0.9
	end
	return V(x, y, p.Z)
end
local tips = {}
for i = 1, 2 do
	local holder = part(world, V(0.1, 0.1, 0.1), Vector3.zero, CYAN)
	holder.Transparency = 1
	local ends = {}
	for j, y in { -0.1, 0.1 } do
		ends[j] = Instance.new("Attachment")
		ends[j].Position = V(0, y, 0)
		ends[j].Parent = holder
	end
	local trail = Instance.new("Trail")
	trail.Attachment0, trail.Attachment1, trail.FaceCamera = ends[1], ends[2], true
	trail.Lifetime, trail.LightEmission, trail.Brightness = 1.3, 1, 2.2
	trail.Color, trail.Transparency = ColorSequence.new(rgb(190, 245, 255), VIOLET), NumberSequence.new(0.25, 1)
	trail.WidthScale = NumberSequence.new(1, 0.1)
	trail.Parent = holder
	-- Spray where a wing tip cuts the water.
	local spray = emitter(holder, {
		Rate = 0, Lifetime = range(0.4, 1), Speed = range(5, 13), SpreadAngle = Vector2.new(40, 40), Acceleration = V(0, -22, 0),
		Drag = 0.8, Size = fade(0.12, 0.2, 0), Color = ColorSequence.new(rgb(235, 250, 255), CYAN), LightEmission = 0.9, Brightness = 2,
		EmissionDirection = Enum.NormalId.Top, Orientation = Enum.ParticleOrientation.VelocityParallel, Squash = NumberSequence.new(0.8),
	})
	tips[i] = { holder = holder, trail = trail, spray = spray, side = if i == 1 then -1 else 1 }
end
local bellyLight, bellyHolder = lamp(world, Vector3.zero, CYAN, 3, 34)

local function curve(keys, t)
	if t <= keys[1][1] then return keys[1][2] end
	for i = 1, #keys - 1 do
		local a, b = keys[i], keys[i + 1]
		if t <= b[1] then
			local before, next = keys[i - 1] or a, keys[i + 2] or b
			local span = b[1] - a[1]
			local va = (b[2] - before[2]) / (b[1] - before[1]) * span
			local vb = (next[2] - a[2]) / (next[1] - a[1]) * span
			local k = (t - a[1]) / span
			local k2, k3 = k * k, k * k * k
			return a[2] * (2 * k3 - 3 * k2 + 1) + va * (k3 - 2 * k2 + k) + b[2] * (3 * k2 - 2 * k3) + vb * (k3 - k2)
		end
	end
	return keys[#keys][2]
end
local FLIGHT = {
	{ 7.6, V(16, 12, 0) }, { 8, V(0, 10, 0) }, { 9, V(-35, 7.5, 0) }, { 10, V(-70, 5.6, 0) }, { 11, V(-105, 4.4, 1) }, { 12, V(-140, 8, 1) },
	{ 12.8, V(-168, 20, 0) }, { 13.35, V(-184, 22, 0) }, { DIVE, V(-203, 0, 0) }, { 14.5, V(-212, -14, 0) },
}
local LEAP = {
	{ 15.6, V(-258, -20, 0) }, { BREACH, V(-266, -1, 0) }, { 16.5, V(-271, 13, 0) }, { 17.2, V(-277, 20.5, 0) }, { 18, V(-284, 21.5, 0) },
	{ 18.8, V(-292, 16, 0) },
}
local GLIDE = { { 18, V(-622, 20, -30) }, { 18.9, V(-631, 23, -9) }, { 20.4, V(-643, 26, -3) }, { 25, V(-656, 29, -4) }, { 26.4, V(-690, 36, -10) } }
local ROLL = { { 8, 0.5 }, { 9, 0 }, { 10, 0.12 }, { 11, -0.3 }, { 12, 0.1 }, { 13, 0 }, { 14, 0 }, { 15.9, 0 }, { 16.5, 0.5 }, { 17.4, 3.6 }, { 18.3, 6.1 }, { 18.39, 6.28 },
	{ 18.4, 0.75 }, { 20.4, 0.35 }, { 25, 0.6 }, { 26, 0.6 } }
local phase, lastTime = 0, 0
local mantaAt, starAt = V(0, 10, 0), V(-660, 28, 0)
local function updateManta(t)
	local track = if t < 15 then FLIGHT elseif t < FACTS then LEAP else GLIDE
	local at, ahead = curve(track, t), curve(track, t + 0.04)
	mantaAt = at
	-- Wing speed follows effort; the leap is in slow motion.
	local speed = if t < 13.3 then 5.4 elseif t < BREACH then 9 elseif t < FACTS then 2.6 else 3.6
	phase += speed * (t - lastTime)
	lastTime = t
	local power = if t > 13.3 and t < 14.4 then 1.6 elseif t > BREACH and t < FACTS then 5 else 3.7
	local direction = ahead - at
	if direction.Magnitude < 1e-3 then direction = V(-1, 0, 0) end
	-- At the end everything falls into one star.
	local gone = ramp(t, COLLAPSE, TITLE - 0.25)
	at = at:Lerp(starAt, gone ^ 1.5)
	local size = 1 - gone ^ 1.5
	local cf = CFrame.lookAt(at, at + direction) * CFrame.Angles(0, 0, curve(ROLL, t))
	local hidden = t > 14.45 and t < 15.65
	body.Transparency = if hidden then 1 else 0
	glow.Transparency = body.Transparency
	if not hidden then
		for i, p in bodyRest do bodyMesh:SetPoint(i - 1, cf * (bend(p, phase, power) * size)) end
		for i, p in glowRest do glowMesh:SetPoint(i - 1, cf * (bend(p, phase, power) * size)) end
		bodyMesh:UpdatePart(body)
		glowMesh:UpdatePart(glow)
	end
	glow.EmissiveStrength = 2.6 + 1.2 * sin(t * 6) + 5 * after(t, WORLD, 1.6) + 5 * after(t, BREACH, 1.4)
	for _, tip in tips do
		local p = cf * bend(V(tip.side * SPAN * 0.99, 0, 3.2), phase, power)
		tip.holder.CFrame = CF(p)
		tip.trail.Enabled = not hidden and t < COLLAPSE + 0.2
		tip.spray.Rate = if t > WORLD and t < 13 and p.Y < 2.4 then 260 else 0
	end
	-- Under water only its light is visible, racing ahead.
	if t > DIVE and t < BREACH then
		local k = (t - DIVE) / (BREACH - DIVE)
		bellyHolder.Position = V(mix(DIVE_AT.X, BREACH_AT.X, k), 3.2, sin(k * 9) * 3)
		bellyLight.Brightness, bellyLight.Range = 5 + 12 * k * k, 26 + 22 * k
	else
		bellyHolder.Position = at + V(0, -1.6, 0)
		bellyLight.Brightness, bellyLight.Range = 0.9 + 9 * after(t, BREACH, 1.5), 40
	end
end

-- Splashes ----------------------------------------------------------------------------------------
local function splash(at, width)
	local p = part(world, V(width, 0.5, width), at + V(0, 0.6, 0), CYAN)
	p.Transparency = 1
	return {
		drops = emitter(p, {
			Rate = 0, Lifetime = range(0.9, 2.3), Speed = range(12, 44), SpreadAngle = Vector2.new(24, 24), Acceleration = V(0, -30, 0), Drag = 0.5,
			Size = fade(0.24, 0.3, 0.12, 0), Color = ColorSequence.new(rgb(235, 250, 255), CYAN), LightEmission = 0.8, Brightness = 1.8,
			Orientation = Enum.ParticleOrientation.VelocityParallel, Squash = NumberSequence.new(0.9),
		}),
		crown = emitter(p, {
			Rate = 0, Lifetime = range(0.8, 1.7), Speed = range(14, 28), SpreadAngle = Vector2.new(58, 58), Acceleration = V(0, -30, 0), Drag = 0.7,
			Size = fade(0.2, 0.24, 0), Color = ColorSequence.new(rgb(225, 245, 255), VIOLET), LightEmission = 0.9, Brightness = 2,
			Orientation = Enum.ParticleOrientation.VelocityParallel, Squash = NumberSequence.new(0.7),
		}),
		mist = emitter(p, {
			Rate = 0, Lifetime = range(1.2, 2.8), Speed = range(5, 21), SpreadAngle = Vector2.new(42, 42), Acceleration = V(0, -5, 0), Drag = 2.2,
			Size = NumberSequence.new(2.4, 9), Transparency = fade(0.7, 0.84, 1), Color = ColorSequence.new(rgb(170, 205, 240)),
			LightEmission = 0.35, Brightness = 1,
		}),
		jet = emitter(p, {
			Rate = 0, Lifetime = range(0.7, 2.2), Speed = range(8, 40), SpreadAngle = Vector2.new(11, 11), Acceleration = V(0, -27, 0), Drag = 0.6,
			Size = fade(0.5, 0.85, 0.5), Transparency = fade(0.2, 0.5, 1), Color = ColorSequence.new(rgb(225, 245, 255), rgb(120, 190, 255)),
			LightEmission = 0.5, Brightness = 1.3, Orientation = Enum.ParticleOrientation.VelocityParallel, Squash = NumberSequence.new(1.1),
		}),
	}
end
local dive, leap = splash(DIVE_AT, 5), splash(BREACH_AT, 9)
show:Call(DIVE, function() dive.drops:Emit(420) dive.crown:Emit(300) dive.mist:Emit(40) dive.jet:Emit(420) end)
show:Call(BREACH, function() leap.drops:Emit(800) leap.crown:Emit(520) leap.mist:Emit(70) leap.jet:Emit(850) end)
show:Call(BREACH + 0.12, function() leap.drops:Emit(400) leap.mist:Emit(30) end)
for _, e in { leap.drops, leap.crown, leap.mist, leap.jet } do
	show:Drive(e, "TimeScale", function(t) return mix(1, 0.42, ramp(t, BREACH + 0.2, BREACH + 0.7)) end)
end
-- Water that runs off the wings during the leap.
local runoffHolder = part(world, V(9, 0.4, 5), BREACH_AT, CYAN)
runoffHolder.Transparency = 1
local runoff = emitter(runoffHolder, {
	Rate = 0, Lifetime = range(0.7, 1.7), Speed = range(0.5, 4), SpreadAngle = Vector2.new(180, 180), Acceleration = V(0, -11, 0),
	Size = fade(0.16, 0.18, 0), Color = ColorSequence.new(rgb(240, 250, 255), CYAN), LightEmission = 0.9, Brightness = 2.2,
	Orientation = Enum.ParticleOrientation.VelocityParallel, Squash = NumberSequence.new(0.5),
})
-- Fireflies of the sea.
local motes = part(world, V(110, 26, 90), Vector3.zero, CYAN)
motes.Transparency = 1
local moteEmitter = emitter(motes, {
	Rate = 150, Lifetime = range(1.6, 3.4), Speed = range(0.4, 2), SpreadAngle = Vector2.new(180, 180), Size = fade(0, 0.17, 0.12, 0),
	Color = ColorSequence.new(CYAN, PINK), LightEmission = 1, Brightness = 2.4,
})
show:Call(12, function() moteEmitter:Emit(420) end)
ring(world, DIVE_AT + V(0, 1, 0), 2, 46, DIVE, 1.5, CYAN)
ring(world, BREACH_AT + V(0, 1.2, 0), 3, 62, BREACH, 1.6, CYAN)
ring(world, BREACH_AT + V(0, 1.6, 0), 2, 38, BREACH + 0.14, 1.5, PINK)

-- The star that swallows the world, with streaks falling into it.
local star = part(world, Vector3.one, starAt, rgb(255, 255, 255), nil, Enum.PartType.Ball)
star.Emissive, star.Transparency = rgb(210, 240, 255), 1
local streaks = {}
local streakMesh = Mesh.Ball(0.5, 8, 6)
for i = 1, 70 do
	local p = solid(world, streakMesh, CYAN)
	p.Emissive, p.Transparency = if i % 3 == 0 then PINK else CYAN, 1
	streaks[i] = { part = p, way = random:NextUnitVector(), from = random:NextNumber(14, 40), start = COLLAPSE + random:NextNumber(0, 0.7) }
end
local function updateStar(t)
	if t < COLLAPSE then return end
	local gone = ramp(t, COLLAPSE, TITLE - 0.1)
	local gain = 2 ^ (9 * gone ^ 2.2) -- the picture darkens by this much around them
	star.Transparency, star.EmissiveStrength = 0, 5 * gain
	star.Size = Vector3.one * (0.15 + 1.5 * gone * (1 - ramp(t, TITLE - 0.25, TITLE - 0.05)))
	for _, s in streaks do
		local k = clamp((t - s.start) / 0.42, 0, 1)
		local r = s.from * (1 - k * k)
		s.part.Transparency = if k <= 0 or k >= 1 then 1 else 0
		s.part.EmissiveStrength = 3 * gain
		s.part.Size = V(0.16, 0.16, 1.5 + 9 * k)
		s.part.CFrame = CFrame.lookAt(starAt + s.way * (r + 0.01), starAt)
	end
end

-- THE TITLE ---------------------------------------------------------------------------------------
-- The o of voidcam is a ring of the same liquid metal.
local loopMesh = Mesh.Torus(1.0, 0.3, 80, 28)
loopMesh:Transform(CFrame.Angles(math.pi / 2, 0, 0))
do
	local lists = {}
	for i = 0, loopMesh.PointCount - 1 do
		local p = loopMesh:Point(i)
		p = if typeof(p) == "Vector3" then p else p.Position
		local slot = math.floor((math.atan2(p.Y, p.X) / math.pi * 0.5 + 0.5) * 23.99)
		lists[slot] = lists[slot] or {}
		table.insert(lists[slot], i)
	end
	for slot = 0, 23 do
		local k = math.abs(slot / 23 * 2 - 1)
		if lists[slot] then loopMesh:PaintPoints(lists[slot], if k < 0.5 then CYAN:Lerp(VIOLET, k * 2) else VIOLET:Lerp(PINK, k * 2 - 1)) end
	end
end
loopMesh:Shade(180)
local loop = solid(void, loopMesh, rgb(255, 255, 255), { Metalness = 0.75, Roughness = 0.2, EmissiveStrength = 0 })
loop.Transparency = 1
local LOOP = HOME + V(0, 0, 0)

-- SCREEN ------------------------------------------------------------------------------------------
local gui = Instance.new("ScreenGui")
gui.ZIndexBehavior = Enum.ZIndexBehavior.Sibling
gui.Parent = game:GetService("StarterGui")
local function label(text, x, y, w, h, font, color, align)
	local l = Instance.new("TextLabel")
	l.Text, l.Font, l.TextScaled, l.TextColor3, l.RichText = text, font, true, color, true
	l.BackgroundTransparency, l.AnchorPoint = 1, Vector2.new(0, 0.5)
	l.TextXAlignment = align or Enum.TextXAlignment.Left
	l.Position, l.Size = UDim2.fromScale(x, y), UDim2.fromScale(w, h)
	l.Parent = gui
	return l
end
local function c(hex, text) return `<font color="#{hex}">{text}</font>` end
local K, F, N, S, W = "FF7AC6", "5FE0FF", "FFC27A", "9DF0C0", "E8ECFF"
-- { start, end, plain text, colored text }
local LINES = {
	{ 0.35, 1.75, "local orb = Mesh.Icosphere(3, 4)", c(K, "local ") .. c(W, "orb = Mesh.") .. c(F, "Icosphere") .. c(W, "(") .. c(N, "3") .. c(W, ", ") .. c(N, "4") .. c(W, ")") },
	{ 2.7, 3.8, "orb:Displace(nil, 1.25, 2.4)", c(W, "orb:") .. c(F, "Displace") .. c(W, "(") .. c(K, "nil") .. c(W, ", ") .. c(N, "1.25") .. c(W, ", ") .. c(N, "2.4") .. c(W, ")") },
	{ 4.3, 4.88, "part.Metalness = 1", c(W, "part.") .. c(F, "Metalness") .. c(W, " = ") .. c(N, "1") },
	{ 5.25, 5.9, "sparks:Emit(400)", c(W, "sparks:") .. c(F, "Emit") .. c(W, "(") .. c(N, "400") .. c(W, ")") },
	{ 6.55, 7.1, "world:Play()", c(W, "world:") .. c(F, "Play") .. c(W, "()") },
}
local code = {}
for i, line in LINES do
	local y = 0.32 + (i - 1) * 0.083
	local l = label(line[4], 0.055, y, 0.6, 0.052, Enum.Font.Code, rgb(232, 236, 255))
	l.MaxVisibleGraphemes = 0
	code[i] = { label = l, y = y }
end
local caret = Instance.new("Frame")
caret.BorderSizePixel, caret.BackgroundColor3, caret.AnchorPoint = 0, CYAN, Vector2.new(0, 0.5)
caret.Size = UDim2.fromScale(0.0035, 0.052)
caret.Parent = gui
local CHAR = 0.01593 -- width of one character on screen; measured in a shot
local function updateCode(t)
	local active = 1
	for i, line in LINES do
		if t >= line[1] - 0.25 then active = i end
		local k = clamp((t - line[1]) / (line[2] - line[1]), 0, 1)
		local count = math.floor(k * #line[3] + 0.001)
		local item = code[i]
		item.label.MaxVisibleGraphemes = count
		-- Finished lines dim; a line lights up when it takes effect; at the end all are pulled into the drop.
		local lit = after(t, HIT[i], 3)
		local pull = ramp(t, 7.3 + i * 0.05, 7.72 + i * 0.05)
		item.label.TextTransparency = math.max(if t > HIT[i] then 0.42 - 0.42 * lit else 0, pull ^ 2)
		item.label.Position = UDim2.fromScale(mix(0.055 + 0.008 * lit, 0.64, pull ^ 2), mix(item.y, 0.5, pull))
		item.label.Size = UDim2.fromScale(0.6 * (1 - pull * 0.8), 0.052 * (1 - pull * 0.8))
		if i == active then
			caret.Position = UDim2.fromScale(0.0565 + count * CHAR, item.y)
			local typing = k > 0 and k < 1
			caret.BackgroundTransparency = if t > 7.2 then 1 elseif typing or t % 0.5 < 0.28 then 0 else 1
		end
	end
end

local flash = Instance.new("Frame")
flash.BorderSizePixel, flash.Size, flash.BackgroundTransparency, flash.ZIndex = 0, UDim2.fromScale(1, 1), 1, 50
flash.BackgroundColor3 = rgb(225, 245, 255)
flash.Parent = gui
show:Drive(flash, "BackgroundTransparency", function(t)
	local a = if t < WORLD then ramp(t, 7.86, WORLD) ^ 3 else 0.95 * after(t, WORLD, 5)
	return 1 - math.max(a, 0.3 * after(t, BREACH, 9), 0.4 * after(t, TITLE, 9), 0.12 * after(t, HIT[4], 10))
end)

local function pop(l, from, to, drift, enter)
	enter = enter or 0.12 -- seconds to fade in
	local home, size = l.Position, l.Size
	show:Drive(l, "TextTransparency", function(t)
		return 1 - ramp(t, from, from + enter) * (1 - ramp(t, to - 0.16, to))
	end)
	show:Drive(l, "Position", function(t)
		local k = 1 - clamp((t - from) / math.max(enter * 1.8, 0.45), 0, 1)
		return home + UDim2.fromScale(-(if drift then 0.05 else 0.02) * k ^ 3 + (drift or 0) * (t - from), 0)
	end)
end
for i, word in { "Motion.", "Light.", "Particles.", "Sound." } do
	pop(label(word, 0.055, 0.83, 0.5, 0.15, Enum.Font.GothamBold, rgb(255, 255, 255)), 8.98 + i, 9.94 + i, 0.012)
end
for i, fact in { "Don't render. Just record.", "Straight to MP4. All from code.", "No dedicated GPU. Recorded on a 2016 laptop." } do
	pop(label(fact, 0.055, ({ 0.33, 0.44, 0.53 })[i], 0.62, ({ 0.086, 0.062, 0.046 })[i], Enum.Font.GothamBold,
		if i == 3 then rgb(140, 235, 255) else rgb(255, 255, 255)), 19 + (i - 1) * 1.5, COLLAPSE + 0.25 + i * 0.05, nil, 0.7)
end
local white = rgb(255, 255, 255)
local v = label("v", 0.227, 0.44, 0.1, 0.15, Enum.Font.GothamBold, white, Enum.TextXAlignment.Right)
local idcam = label("idcam", 0.417, 0.44, 0.5, 0.15, Enum.Font.GothamBold, white)
for _, l in { v, idcam } do
	local grow = Instance.new("UIScale") -- TextScaled stops at 100 pixels
	grow.Scale = 1.75
	grow.Parent = l
end
v.AnchorPoint = Vector2.new(1, 0.5)
v.Position = UDim2.fromScale(0.3508, 0.44)
local tagline = label("Write Luau. Get an MP4.", 0.2, 0.665, 0.6, 0.066, Enum.Font.GothamMedium, rgb(200, 212, 255), Enum.TextXAlignment.Center)
local link = label("github.com/biqaell/voidcam", 0.2, 0.765, 0.6, 0.046, Enum.Font.Code, CYAN, Enum.TextXAlignment.Center)
for _, item in { { v, TITLE + 0.05, 0.05 }, { idcam, TITLE + 0.05, -0.05 }, { tagline, TITLE + 0.5, 0 }, { link, TITLE + 0.95, 0 } } do
	local l, from, shift = item[1], item[2], item[3]
	local home = l.Position
	show:Drive(l, "TextTransparency", function(t) return 1 - ramp(t, from, from + 0.3) * (1 - ramp(t, 28.6, 29)) end)
	show:Drive(l, "Position", function(t)
		local k = 1 - clamp((t - from) / 0.8, 0, 1)
		return home + UDim2.fromScale(shift * k ^ 3, if shift == 0 then 0.03 * k ^ 3 else 0)
	end)
end
show:Call(TITLE, function()
	for _, comet in comets do
		comet.trail.Enabled = false
		comet.trail:Clear()
	end
	burstSparks:Emit(260) glitter:Emit(260) halo:Emit(1)
end)
ring(void, HOME, 1.5, 30, TITLE, 1.3, CYAN, CFrame.Angles(math.pi / 2, 0, 0))
ring(void, HOME, 1.5, 18, TITLE + 0.1, 1.2, PINK, CFrame.Angles(rad(74), 0, rad(12)))

-- SOUND -------------------------------------------------------------------------------------------
local SoundService = game:GetService("SoundService")
local function sound(at, id, volume, speed)
	show:Call(at, function()
		local s = Instance.new("Sound")
		s.SoundId, s.Volume, s.PlaybackSpeed = id, volume * 0.6, speed or 1 -- headroom, so hits stay above the music
		s.Parent = SoundService
		s:Play()
	end)
end
local function hz(note) return 440 * 2 ^ ((note - 69) / 12) end -- MIDI number to pitch
local function low(a, b, q) return { Pass = "Low", Cutoff = if b then { a, b } else a, Resonance = q } end
local function band(a, b, q) return { Pass = "Band", Cutoff = if b then { a, b } else a, Resonance = q } end
local function high(a, b) return { Pass = "High", Cutoff = if b then { a, b } else a } end

local key = Synth.Save("key", { Reverb = { Mix = 0.08, Decay = 0.25 }, Layers = {
	{ Wave = "Noise", Duration = 0.022, Volume = 0.8, Decay = 0.018, Sustain = 0, Filter = band(2600, 1700, 1.4) },
	{ Wave = "Sine", Frequency = { 420, 210 }, Duration = 0.03, Volume = 0.35, Decay = 0.028, Sustain = 0 },
} })
local enter = Synth.Save("enter", { Reverb = { Mix = 0.25, Decay = 0.8 }, Layers = {
	{ Wave = "Noise", Duration = 0.05, Volume = 0.8, Decay = 0.045, Sustain = 0, Filter = band(1500, 800, 1.2) },
	{ Wave = "Sine", Frequency = { 170, 62 }, Duration = 0.3, Volume = 1, Decay = 0.28, Sustain = 0 },
} })
local boom = Synth.Save("boom", { Reverb = { Mix = 0.35, Decay = 3 }, Layers = {
	{ Wave = "Sine", Frequency = { 118, 29 }, Duration = 1.9, Volume = 1.2, Decay = 1.8, Sustain = 0 },
	{ Wave = "Triangle", Frequency = { 190, 40 }, Duration = 0.5, Volume = 0.6, Decay = 0.45, Sustain = 0 },
	{ Wave = "Noise", Duration = 0.9, Volume = 0.8, Decay = 0.8, Sustain = 0, Filter = low(5200, 180) },
	{ Wave = "Noise", Duration = 0.05, Volume = 0.9, Decay = 0.04, Sustain = 0, Filter = high(1800) },
} })
local shimmerLayers = {}
for i, n in { 74, 81, 86, 89, 93, 98 } do
	table.insert(shimmerLayers, { Wave = "Sine", Frequency = hz(n), Start = (i - 1) * 0.045, Duration = 1.5, Volume = 0.2, Attack = 0.004, Decay = 1.4, Sustain = 0, Pan = (i % 2 * 2 - 1) * 0.6 })
	table.insert(shimmerLayers, { Wave = "Sine", Frequency = hz(n) * 2.76, Start = (i - 1) * 0.045, Duration = 0.5, Volume = 0.07, Decay = 0.45, Sustain = 0, Pan = (i % 2 * 2 - 1) * -0.6 })
end
local shimmer = Synth.Save("shimmer", { Reverb = { Mix = 0.5, Decay = 2.8 }, Layers = shimmerLayers })
local liquidLayers = {}
for i = 0, 9 do
	local f = 240 + (i * 137) % 420
	table.insert(liquidLayers, { Wave = "Sine", Frequency = { f, f * 2.6 }, Start = i * 0.05 + (i % 3) * 0.013, Duration = 0.09, Volume = 0.42 - i * 0.03, Attack = 0.01, Decay = 0.08, Sustain = 0, Pan = (i % 3 - 1) * 0.7 })
end
table.insert(liquidLayers, { Wave = "Noise", Duration = 0.7, Volume = 0.3, Attack = 0.05, Decay = 0.6, Sustain = 0, Filter = band(400, 1500, 2.5) })
local liquid = Synth.Save("liquid", { Reverb = { Mix = 0.3, Decay = 1.3 }, Layers = liquidLayers })
local metal = Synth.Save("metal", { Reverb = { Mix = 0.45, Decay = 2.6 }, Layers = {
	{ Wave = "Sine", Frequency = 523, Duration = 1.8, Volume = 0.35, Decay = 1.7, Sustain = 0, Pan = -0.4 },
	{ Wave = "Sine", Frequency = 1409, Duration = 1.3, Volume = 0.28, Decay = 1.2, Sustain = 0, Pan = 0.5 },
	{ Wave = "Sine", Frequency = 2637, Duration = 0.9, Volume = 0.2, Decay = 0.8, Sustain = 0, Pan = -0.6 },
	{ Wave = "Sine", Frequency = 4310, Duration = 0.5, Volume = 0.12, Decay = 0.45, Sustain = 0, Pan = 0.6 },
	{ Wave = "Noise", Duration = 0.6, Volume = 0.35, Attack = 0.12, Decay = 0.45, Sustain = 0, Filter = band(1200, 7500, 3) },
} })
local riser = Synth.Save("riser", { Layers = {
	{ Wave = "Noise", Duration = 2, Volume = 0.55, Attack = 1.9, Release = 0.02, Filter = band(260, 6500, 1.6) },
	{ Wave = "Saw", Frequency = { 73, 587 }, Duration = 2, Volume = 0.2, Attack = 1.8, Release = 0.02, Filter = low(300, 5000, 1.5), Pan = -0.5 },
	{ Wave = "Saw", Frequency = { 74, 592 }, Duration = 2, Volume = 0.2, Attack = 1.8, Release = 0.02, Filter = low(300, 5000, 1.5), Pan = 0.5 },
} })
local suckIn = Synth.Save("suck", { Layers = {
	{ Wave = "Noise", Duration = 1.1, Volume = 0.8, Attack = 1.05, Release = 0.02, Filter = band(5200, 320, 1.2) },
	{ Wave = "Sine", Frequency = { 660, 48 }, Duration = 1.1, Volume = 0.45, Attack = 0.9, Release = 0.02 },
} })
local wing = Synth.Save("wing", { Reverb = { Mix = 0.2, Decay = 0.9 }, Layers = {
	{ Wave = "Noise", Duration = 0.62, Volume = 0.8, Attack = 0.24, Decay = 0.36, Sustain = 0, Filter = band(170, 620, 1.1) },
	{ Wave = "Sine", Frequency = { 48, 70 }, Duration = 0.5, Volume = 0.4, Attack = 0.2, Decay = 0.28, Sustain = 0 },
} })
local fly = Synth.Save("fly", { Reverb = { Mix = 0.25, Decay = 1.2 }, Layers = {
	{ Wave = "Noise", Duration = 0.55, Volume = 0.75, Attack = 0.4, Decay = 0.1, Sustain = 0.6, Release = 0.05, Filter = band(320, 2600, 1.2), Pan = -0.7 },
	{ Wave = "Noise", Start = 0.42, Duration = 0.8, Volume = 0.75, Attack = 0.08, Decay = 0.7, Sustain = 0, Filter = band(2600, 260, 1.2), Pan = 0.7 },
} })
local splashLayers = {
	{ Wave = "Noise", Duration = 2.4, Volume = 0.9, Attack = 0.012, Decay = 2.2, Sustain = 0, Filter = low(7500, 420), Pan = -0.5 },
	{ Wave = "Noise", Duration = 2.8, Volume = 0.8, Attack = 0.05, Decay = 2.5, Sustain = 0, Filter = band(2400, 700, 0.8), Pan = 0.5 },
	{ Wave = "Sine", Frequency = { 95, 34 }, Duration = 1, Volume = 1.1, Decay = 0.95, Sustain = 0 },
}
for i = 1, 22 do -- falling drops
	local f = random:NextNumber(700, 2600)
	table.insert(splashLayers, { Wave = "Sine", Frequency = { f, f * 1.7 }, Start = 0.35 + i * 0.09 + random:NextNumber(0, 0.07), Duration = 0.045, Volume = 0.16 * (1 - i / 30), Attack = 0.004, Decay = 0.04, Sustain = 0, Pan = random:NextNumber(-0.9, 0.9) })
end
local water = Synth.Save("splash", { Reverb = { Mix = 0.3, Decay = 2.2 }, Layers = splashLayers })
local under = Synth.Save("under", { Reverb = { Mix = 0.4, Decay = 1.5 }, Layers = {
	{ Wave = "Noise", Duration = 2, Volume = 1, Attack = 0.5, Release = 0.15, Filter = low(110, 420, 2) },
	{ Wave = "Sine", Frequency = { 36, 73 }, Duration = 2, Volume = 0.7, Attack = 0.9, Release = 0.05 },
	{ Wave = "Triangle", Frequency = { 55, 110 }, Duration = 2, Volume = 0.22, Attack = 1.4, Release = 0.05 },
} })
-- The call of the manta: a whale-like glide of formants.
local call = Synth.Save("call", { Reverb = { Mix = 0.55, Decay = 3.6 }, Layers = {
	{ Wave = "Saw", Frequency = { 196, 330 }, Duration = 0.7, Volume = 0.4, Attack = 0.25, Release = 0.12, Filter = band(420, 980, 5) },
	{ Wave = "Saw", Frequency = { 330, 147 }, Start = 0.6, Duration = 1.3, Volume = 0.42, Attack = 0.1, Release = 0.7, Filter = band(980, 300, 5) },
	{ Wave = "Sine", Frequency = { 392, 660 }, Duration = 0.7, Volume = 0.25, Attack = 0.25, Release = 0.12, Pan = -0.4 },
	{ Wave = "Sine", Frequency = { 660, 294 }, Start = 0.6, Duration = 1.3, Volume = 0.25, Attack = 0.1, Release = 0.7, Pan = 0.4 },
} })
local kick = Synth.Save("kick", { Layers = {
	{ Wave = "Sine", Frequency = { 165, 43 }, Duration = 0.34, Volume = 1, Decay = 0.32, Sustain = 0 },
	{ Wave = "Noise", Duration = 0.012, Volume = 0.4, Decay = 0.01, Sustain = 0, Filter = high(2500) },
} })
local snare = Synth.Save("snare", { Reverb = { Mix = 0.28, Decay = 1.1 }, Layers = {
	{ Wave = "Noise", Duration = 0.24, Volume = 0.75, Decay = 0.22, Sustain = 0, Filter = band(2300, 1500, 0.7) },
	{ Wave = "Triangle", Frequency = { 260, 165 }, Duration = 0.13, Volume = 0.6, Decay = 0.12, Sustain = 0 },
} })
local hat = Synth.Save("hat", { Layers = { { Wave = "Noise", Duration = 0.05, Volume = 0.5, Decay = 0.045, Sustain = 0, Filter = high(8000) } } })
local pluck = Synth.Save("pluck", { Reverb = { Mix = 0.35, Decay = 1.6 }, Layers = { -- D5
	{ Wave = "Saw", Frequency = hz(74), Duration = 0.4, Volume = 0.4, Decay = 0.38, Sustain = 0, Filter = low(5200, 500, 1.6), Pan = -0.3 },
	{ Wave = "Saw", Frequency = hz(74) * 1.006, Duration = 0.4, Volume = 0.4, Decay = 0.38, Sustain = 0, Filter = low(5200, 500, 1.6), Pan = 0.3 },
	{ Wave = "Sine", Frequency = hz(74), Duration = 0.5, Volume = 0.35, Decay = 0.48, Sustain = 0 },
} })
local drone = Synth.Save("drone", { Reverb = { Mix = 0.4, Decay = 3 }, Layers = {
	{ Wave = "Saw", Frequency = hz(26), Duration = 8, Volume = 0.3, Attack = 2, Release = 0.1, Filter = low(90, 700, 1.4), Pan = -0.4 },
	{ Wave = "Saw", Frequency = hz(26) * 1.007, Duration = 8, Volume = 0.3, Attack = 2, Release = 0.1, Filter = low(90, 700, 1.4), Pan = 0.4 },
	{ Wave = "Sine", Frequency = hz(38), Duration = 8, Volume = 0.25, Attack = 1, Release = 0.1 },
	{ Wave = "Triangle", Frequency = hz(57), Duration = 6, Start = 2, Volume = 0.09, Attack = 2, Release = 0.1, Pan = 0.5 },
	{ Wave = "Triangle", Frequency = hz(65), Duration = 4, Start = 4, Volume = 0.09, Attack = 2, Release = 0.1, Pan = -0.5 },
} })
-- A chord that ducks on every beat, as if pushed aside by the kick.
local function chord(name, notes, bass, seconds, pump, bright)
	local layers = {}
	local step = if pump then 0.5 else seconds
	for beat = 0, math.floor(seconds / step + 0.01) - 1 do
		local attack = if pump then 0.17 else 0.5
		table.insert(layers, { Wave = "Saw", Frequency = hz(bass), Start = beat * step, Duration = step, Volume = 0.4, Attack = attack, Release = 0.04, Filter = low(bright * 0.22, bright * 0.12, 1.3) })
		table.insert(layers, { Wave = "Sine", Frequency = hz(bass), Start = beat * step, Duration = step, Volume = 0.5, Attack = attack, Release = 0.04 })
		for i, n in notes do
			for d = -1, 1, 2 do
				table.insert(layers, { Wave = "Saw", Frequency = hz(n) * (1 + d * 0.0045), Start = beat * step, Duration = step, Volume = 0.13, Attack = attack, Release = 0.05, Filter = low(bright, bright * 0.7, 0.9), Pan = d * (0.35 + i * 0.13) })
			end
		end
	end
	return Synth.Save(name, { Reverb = { Mix = 0.3, Decay = 1.8 }, Layers = layers })
end
local Dm, Bb = chord("dm", { 62, 65, 69, 76 }, 38, 2, true, 2600), chord("bb", { 62, 65, 70, 74 }, 34, 2, true, 3000)
local Fm = chord("f", { 60, 65, 69, 72 }, 41, 2, true, 3600)
local DmWide = chord("dmwide", { 62, 69, 74, 77, 81 }, 38, 2, true, 4600)
local BbWide = chord("bbwide", { 62, 65, 70, 77, 81 }, 34, 2, true, 4200)
local Cw = chord("c", { 60, 64, 67, 72, 79 }, 36, 1, true, 3600)
local final = chord("final", { 62, 66, 69, 76, 81 }, 38, 2.8, false, 2400)

sound(0, drone, 0.4)
for i, line in LINES do
	local n = #line[3]
	for k = 1, n, 2 do
		sound(line[1] + (line[2] - line[1]) * (k - 0.5) / n, key, 0.3 + (k * 7 % 5) * 0.025, 0.92 + (k * 13 % 7) * 0.035)
	end
end
sound(HIT[1], enter, 0.9) sound(HIT[1], shimmer, 0.45) sound(HIT[1], boom, 0.45)
sound(HIT[2], enter, 0.8) sound(HIT[2], liquid, 0.8)
sound(HIT[3], enter, 0.8) sound(HIT[3], metal, 0.6)
sound(HIT[4], boom, 0.6, 1.25) sound(HIT[4], shimmer, 0.5, 1.12) sound(HIT[4], fly, 0.4)
sound(HIT[5], enter, 0.8)
sound(6, riser, 0.62)
sound(7, suckIn, 0.4, 1.1)
for i = 0, 7 do sound(4 + i * 0.5, kick, 0.3 + i * 0.03) end
for i = 0, 7 do sound(7 + i * 0.125 - 0.06, snare, 0.06 + i * 0.03, 1 + i * 0.05) end

sound(WORLD, boom, 0.95) sound(WORLD, shimmer, 0.35)
sound(8, Dm, 0.5) sound(10, Bb, 0.5) sound(12, Fm, 0.5)
for i = 0, 11 do sound(8 + i * 0.5, kick, 0.75) end
for i = 0, 5 do sound(8.5 + i, snare, 0.4) end
for i = 0, 23 do sound(8.125 + i * 0.25, hat, 0.16 + (i % 2) * 0.1) end
local ARPS = { { 62, 69, 74, 77 }, { 62, 65, 70, 77 }, { 60, 65, 72, 76 } }
for i = 0, 45 do
	local arp = ARPS[math.min(math.floor(i / 16) + 1, 3)]
	local n = arp[({ 1, 3, 2, 4, 3, 1, 4, 2 })[i % 8 + 1]] + (if i % 8 > 5 then 12 else 0)
	sound(8 + i * 0.125, pluck, 0.17 + 0.05 * (i % 4 == 0 and 1 or 0), 2 ^ ((n - 74) / 12))
end
sound(8.7, call, 0.42)
for i = 0, 3 do sound(8.35 + i * 1.16, wing, 0.5) end
sound(10.2, fly, 0.5) sound(11.35, fly, 0.45, 1.1) sound(13.2, fly, 0.6, 0.85)

sound(DIVE, water, 0.85, 1.25) sound(DIVE, boom, 0.55, 0.85)
sound(DIVE + 0.02, under, 0.6) sound(14.55, call, 0.34, 0.7)
sound(15, riser, 0.4, 2)
sound(BREACH, water, 1, 0.9) sound(BREACH, boom, 1) sound(BREACH, shimmer, 0.5)
sound(16.55, call, 0.6, 1.12)
sound(16, DmWide, 0.58) sound(18, BbWide, 0.48) sound(20, Fm, 0.5) sound(22, DmWide, 0.48) sound(24, Cw, 0.48)
for i = 0, 17 do sound(16 + i * 0.5, kick, if i < 5 then 0.6 else 0.75) end
for i = 0, 8 do sound(16.5 + i, snare, 0.38) end
for i = 0, 70 do
	local arp = if i < 16 then { 74, 77, 81, 86 } elseif i < 32 then { 74, 77, 82, 86 } elseif i < 48 then { 72, 77, 81, 84 } elseif i < 64 then { 74, 77, 81, 86 } else { 72, 76, 79, 84 }
	sound(16 + i * 0.125, pluck, 0.16, 2 ^ ((arp[({ 1, 3, 2, 4, 3, 1, 4, 2 })[i % 8 + 1]] - 74) / 12))
end
sound(17, fly, 0.45, 0.7)
for i = 0, 2 do sound(19 + i * 1.5, enter, 0.55 + i * 0.1, 1 + i * 0.12) end
sound(22, metal, 0.35)
sound(COLLAPSE, suckIn, 0.85)
sound(TITLE, boom, 1) sound(TITLE, final, 0.7) sound(TITLE, shimmer, 0.6) sound(TITLE + 0.5, shimmer, 0.25, 0.75)
sound(TITLE + 0.95, enter, 0.35, 1.3)

-- DIRECTOR: one step per frame --------------------------------------------------------------------
show:Call(Stage.Duration, function() end) -- a timeline ends at its last key
show:Play()
local SHAKES = { { HIT[4], 0.25, 5 }, { WORLD, 0.7, 3 }, { DIVE, 0.6, 3.5 }, { BREACH, 1, 2.6 }, { TITLE, 0.5, 5 } }
local place = nil
game:GetService("RunService"):BindToRenderStep("Film", Enum.RenderPriority.Camera.Value, function()
	local t = time()
	local inWorld = t >= WORLD and t < TITLE - 0.03
	if place ~= inWorld then
		place = inWorld
		void.Parent, world.Parent = if inWorld then nil else workspace, if inWorld then workspace else nil
	end
	local eye, target, fov, roll = nil, nil, 50, 0
	updateCode(t)
	if inWorld then
		local gone = ramp(t, COLLAPSE, TITLE - 0.1)
		updateManta(t)
		updateStar(t)
		local p = mantaAt
		local planetWay, planetSize = V(-1, 0.2, -0.36), 150
		if t < 10 then -- out of the flash, over the shoulder, toward the planet
			local k = ramp(t, WORLD, 10)
			eye = p + V(mix(8, 22, k), mix(2.5, 8.5, k), mix(6, 9, k))
			target, fov = p + V(-14, mix(0.5, 3, k), -2), mix(74, 52, k)
			roll = mix(0.12, 0, k)
		elseif t < 12 then -- beside the head, wing tips cutting the water
			local k = ramp(t, 10, 12)
			eye = p + V(mix(-17, -9, k), 0, mix(13, 22, k))
			eye = V(eye.X, mix(2.6, 3.4, k), eye.Z)
			target, fov = p + V(1, 0.6, 0), 50
			planetWay = V(-0.05, 0.2, -1)
		elseif t < 15.55 then -- from the water: climb, dive, silence
			local k = ramp(t, 12, DIVE)
			eye = V(mix(-190, -194, k), 3.4 + 1.2 * ramp(t, 14, 15.5), mix(27, 31, k))
			local look = V(-203, 6, 0):Lerp(V(-236, 3, -4), ramp(t, 14.4, 15.5))
			target = p:Lerp(look, ramp(t, 13.5, 14.1))
			fov = mix(37, 52, k)
			planetWay = V(-0.55, 0.17, -1)
		elseif t < FACTS then -- the leap against the planet
			local k = ramp(t, 15.55, FACTS)
			eye = V(mix(-250, -258, k), mix(2.8, 5, k), mix(35, 31, k))
			target = V(-268, 5, 0):Lerp(p, ramp(t, 15.9, 16.7) * 0.86)
			fov, roll = mix(56, 46, k), mix(0, -0.07, k)
			planetWay, planetSize = V(-0.44, 0.5, -1), 185
		else -- the facts: small against everything
			local k = t - FACTS
			eye = V(-600 - k * 2.2, 17 + k * 0.55, 4)
			target, fov = eye + V(-1, 0.17, 0.12), 42
			planetWay, planetSize = V(-1, 0.3, -0.4), 170 * (1 - gone)
			planetAt = gone
		end
		updateSea(t, eye + (target - eye).Unit * 14)
		updateJellies(t)
		placePlanet(eye, planetWay, planetSize)
		motes.Position = V(eye.X, 13, eye.Z) + (target - eye).Unit * 48
		runoffHolder.Position = p
		runoff.Rate = if t > 11.95 and t < 13.6 then 520 elseif t > BREACH + 0.05 and t < 17.9 then 420 * (1 - ramp(t, 16.8, 17.9)) else 0
		Lighting.ClockTime = 17.86
		Lighting.ExposureCompensation = -0.35 - 9 * gone ^ 2.2
		Lighting.Brightness = 3.4 * (1 - gone) ^ 2
		Lighting.ColorShift_Top = rgb(110, 20, 120)
		Lighting.Ambient = rgb(70, 74, 130)
		Lighting.OutdoorAmbient = Lighting.Ambient
		air.Density, air.Haze, air.Color = 0.22, 5.2, rgb(74, 50, 190)
		grade.TintColor = rgb(226, 238, 255)
		grade.Contrast = 0.24
		bloom.Intensity = 0.55
	else
		Lighting.ClockTime, Lighting.ExposureCompensation = 0, 0
		Lighting.Brightness, Lighting.ColorShift_Top = 0.4, rgb(0, 0, 0)
		Lighting.Ambient = rgb(70, 60, 110)
		Lighting.OutdoorAmbient = Lighting.Ambient
		air.Density, air.Haze, air.Color = 0, 0, rgb(0, 0, 0)
		grade.TintColor, grade.Contrast = rgb(255, 255, 255), 0.1
		bloom.Intensity = 0.7
		if t < WORLD then
			updateDrop(t)
			loop.Transparency = 1
			local a = rad(-10 + t * 3.4)
			local r = mix(24, 17.5, ramp(t, 0, 2.4)) - 5 * ramp(t, 7.2, WORLD)
			eye = HOME + V(sin(a) * r, -3.2, cos(a) * r)
			local right = V(cos(a), 0, -sin(a))
			target = HOME - right * mix(5, 0, ramp(t, 7.3, 7.95)) + V(0, 0.3, 0)
			fov = 46 + 12 * ramp(t, 7.4, WORLD) - 2.5 * after(t, HIT[4], 4)
		else
			seed.Transparency, orb.Transparency = 1, 1
			local k = clamp((t - TITLE) / 0.7, 0, 1)
			local m = loopMesh:Clone()
			local flow = V(0, -t * 0.9, t * 0.5)
			m:Transform(flow)
			m:Displace(nil, 0.06 + 0.9 * after(t, TITLE, 3), 0.9, 2, 5)
			m:Transform(-flow)
			m:Transform(CF(LOOP) * CFrame.Angles(0, sin(t * 1.1) * 0.35 + (1 - k) ^ 3 * 6, 0), 0.503 * math.max(outBack(k), 0.01) * (1 - ramp(t, 28.6, 29)) + 0.001)
			m:UpdatePart(loop)
			loop.Transparency = 0
			for i, l in orbLights do
				local a = t * (0.7 + i * 0.1) + i * 1.05
				l[2].Position = HOME + V(cos(a) * 5, sin(a * 1.2 + i) * 4, 5 + sin(a) * 2)
				l[1].Brightness = 2.6 + 10 * after(t, TITLE, 3)
			end
			for _, comet in comets do comet.part.Transparency, comet.trail.Enabled = 1, false end
			eye, target, fov = HOME + V(2.42, -0.39, 14), HOME + V(2.42, -0.39, 0), 46
		end
	end
	local shake = 0
	for _, s in SHAKES do shake += s[2] * after(t, s[1], s[3]) end
	camera.FieldOfView = fov
	camera.CFrame = CFrame.lookAt(eye, target) * CFrame.Angles(math.noise(t * 13, 1.5) * shake * 0.11, math.noise(t * 13, 7.5) * shake * 0.11, roll + math.noise(t * 11, 3.5) * shake * 0.09)
end)
