-- Giant mushrooms over still water at night: smooth modeled shapes, lamp shadows, light beams, screen reflections.
Stage.Duration = 6

local Lighting = game:GetService("Lighting")
local camera = workspace.CurrentCamera
local rng = Random.new(12)
local rgb, V3 = Color3.fromRGB, Vector3.new

Lighting.ClockTime = 20.6
Lighting.Ambient, Lighting.OutdoorAmbient = rgb(112, 122, 176), rgb(112, 122, 176)
Lighting:SetAttribute("AmbientOcclusion", 1)
Lighting:SetAttribute("Reflections", 1)
local air = Instance.new("Atmosphere", Lighting)
air.Density, air.Color = 0.32, rgb(74, 78, 150)
local bloom = Instance.new("BloomEffect", Lighting)
bloom.Intensity, bloom.Size, bloom.Threshold = 0.6, 32, 0.9

local function solid(mesh, at, color, fields)
	mesh:Shade(180)
	local part = mesh:ToPart()
	part.Anchored, part.Color, part.Roughness = true, color, 0.6
	part.CFrame = at * part.CFrame
	for key, value in fields or {} do
		part[key] = value
	end
	part.Parent = workspace
	return part
end

-- Still water: dark and very smooth, so it mirrors whatever is on screen.
local water = Instance.new("Part")
water.Anchored, water.Size, water.Position = true, V3(400, 1, 400), V3(0, -0.5, 0)
water.Color, water.Roughness = rgb(16, 34, 62), 0.03
water.Parent = workspace

-- Mossy ground and far hills.
local function mound(at, size, color, seed)
	local mesh = Mesh.Ball(1, 64, 32)
	mesh:Displace(nil, 0.09, 2.2, 4, seed)
	mesh:Transform(CFrame.new(), size)
	return solid(mesh, CFrame.new(at), color, { Roughness = 0.95 })
end
mound(V3(-6, -0.7, -6), V3(13, 2.4, 8), rgb(46, 92, 70), 1)
mound(V3(11, -0.8, -13), V3(10, 2.2, 7), rgb(40, 82, 74), 2)
mound(V3(6.5, -0.4, 3.5), V3(3.4, 1, 2.2), rgb(52, 100, 74), 3)
for i = 0, 6 do
	mound(V3(-75 + i * 25, -3, -75 - i % 2 * 12), V3(24, 12 + i * 5 % 9, 12), rgb(24, 38, 74), 10 + i)
end

-- A low moon.
local moon = Mesh.Ball(1, 64, 40)
local shades = {}
for i = 0, moon.PointCount - 1 do
	local p = moon:Point(i)
	local shade = math.floor(math.clamp(0.5 + math.noise(p.X * 2.1, p.Y * 2.1, p.Z * 2.1 + 4) * 1.3, 0, 1) * 8)
	shades[shade] = shades[shade] or {}
	table.insert(shades[shade], i)
end
for shade, points in shades do
	moon:PaintPoints(points, Color3.new(1, 1, 1):Lerp(rgb(150, 150, 205), shade / 8))
end
moon:Transform(CFrame.new(), Vector3.one * 30)
solid(moon, CFrame.new(24, 92, -330), rgb(255, 222, 190), { EmissiveStrength = 0.5, CastShadow = false })

local function circle(sides)
	local points = {}
	for i = 0, sides - 1 do
		local a = i / sides * math.pi * 2
		points[i + 1] = Vector2.new(math.cos(a), math.sin(a))
	end
	return points
end

-- One mushroom: a curved stem, a lathed cap, glowing gills and spots, and a lamp under the cap.
local function mushroom(at, height, radius, lean, cap, glow, lit)
	local path = Mesh.CatmullRom({ at, at + V3(lean * 0.1, height * 0.35, 0), at + V3(lean * 0.55, height * 0.72, 0), at + V3(lean, height, 0) }, false, 8)
	local scales = {}
	for i = 1, #path do
		local k = (i - 1) / (#path - 1)
		scales[i] = radius * (0.2 - 0.1 * math.sin(k * math.pi * 0.62) + 0.05 * k ^ 6)
	end
	solid(Mesh.Sweep(circle(20), path, { Scale = scales }), CFrame.new(), rgb(224, 214, 206))

	local top = CFrame.new(at + V3(lean, height, 0)) * CFrame.Angles(0, 0, -lean / height * 0.7)
	local outline = { Vector2.new(0, 0.62), Vector2.new(0.22, 0.6), Vector2.new(0.46, 0.51), Vector2.new(0.7, 0.34), Vector2.new(0.9, 0.1), Vector2.new(1, -0.14), Vector2.new(0.97, -0.21), Vector2.new(0.86, -0.13), Vector2.new(0.5, 0), Vector2.new(0, 0.04) }
	for i, p in outline do
		outline[i] = p * radius
	end
	local dome = Mesh.Lathe(outline, 40)
	dome:SmoothSubdivide(1)
	solid(dome, top, cap, { Roughness = 0.28 })

	local gills = Mesh.Lathe({ Vector2.new(0.14, -0.05) * radius, Vector2.new(0.5, -0.05) * radius, Vector2.new(0.84, -0.17) * radius }, 56)
	gills:Solidify(0.02 * radius)
	solid(gills, top, glow, { Emissive = glow })
	for i = 1, 13 do
		local a, r = i * 2.4, 0.2 + 0.62 * (i / 13) ^ 0.8
		local y = 0.62 - 0.6 * r ^ 2.3
		local size = radius * rng:NextNumber(0.05, 0.1)
		local spot = Mesh.Ball(1, 16, 10)
		spot:Transform(CFrame.new(), V3(size, size * 0.6, size))
		solid(spot, top * CFrame.new(math.cos(a) * r * radius, y * radius, math.sin(a) * r * radius) * CFrame.Angles(math.sin(a) * r, 0, -math.cos(a) * r), glow:Lerp(Color3.new(1, 1, 1), 0.5), { Emissive = glow:Lerp(Color3.new(), 0.45) })
	end

	if lit then
		local holder = Instance.new("Part")
		holder.Anchored, holder.Transparency, holder.Size = true, 1, Vector3.one * 0.1
		holder.CFrame = top * CFrame.new(0, -0.1 * radius, 0)
		holder.Parent = workspace
		local spot = Instance.new("SpotLight")
		spot.Face, spot.Angle, spot.Range = Enum.NormalId.Bottom, 88, height * 1.9
		spot.Brightness, spot.Color, spot.Shadows = 7, glow, true
		spot:SetAttribute("Beam", 0.35)
		spot.Parent = holder
	end
end

local CYAN, ROSE, AMBER = rgb(70, 230, 240), rgb(255, 110, 190), rgb(255, 176, 84)
mushroom(V3(-6, 1.2, -6), 10.5, 5.2, 1.6, rgb(64, 116, 236), CYAN, true)
mushroom(V3(-13.5, 0.8, -8), 6, 3.1, -1, rgb(186, 74, 206), ROSE, true)
mushroom(V3(10, 1, -13), 8.2, 4.2, -1.3, rgb(244, 96, 88), AMBER, true)
mushroom(V3(-0.5, 0.9, -3.6), 2.6, 1.3, 0.5, rgb(206, 80, 180), ROSE, false)
mushroom(V3(1.3, 0.3, -4.4), 1.6, 0.85, 0.3, rgb(64, 124, 230), CYAN, false)
mushroom(V3(6, 0.5, 3.3), 1.9, 0.95, -0.35, rgb(244, 110, 84), AMBER, false)
mushroom(V3(7.4, 0.4, 3.6), 1.2, 0.6, 0.25, rgb(206, 80, 180), ROSE, false)

-- Grass: thin swept blades that bend outward.
for _, spot in { { -6, -6, 11.5, 6.8, 620 }, { 11, -13, 8.5, 5.8, 340 }, { 6.5, 3.5, 2.9, 1.8, 90 } } do
	local blades
	for i = 1, spot[5] do
		local a, r = rng:NextNumber(0, math.pi * 2), math.sqrt(rng:NextNumber(0.1, 1))
		local base = V3(spot[1] + math.cos(a) * r * spot[3], 1.3 * (1 - r * r), spot[2] + math.sin(a) * r * spot[4])
		local tall, bend = rng:NextNumber(0.4, 1.25), rng:NextNumber(0.1, 0.5)
		local out = V3(math.cos(a), 0, math.sin(a)) * bend
		local blade = Mesh.Sweep(circle(4), { base - V3(0, 0.6, 0), base + V3(0, tall * 0.5, 0) + out * 0.3, base + V3(0, tall, 0) + out }, { Scale = { 0.06, 0.045, 0.006 } })
		if blades then
			blades:Join(blade)
		else
			blades = blade
		end
		-- Joining copies the whole mesh, so every tuft of 60 blades becomes a part of its own.
		if i % 60 == 0 or i == spot[5] then
			solid(blades, CFrame.new(), rgb(92, 176, 118), { Roughness = 0.8 })
			blades = nil
		end
	end
end

-- Spores drifting up.
local cloud = Instance.new("Part")
cloud.Anchored, cloud.Transparency, cloud.Size, cloud.Position = true, 1, V3(40, 6, 24), V3(0, 3, -6)
cloud.Parent = workspace
local spores = Instance.new("ParticleEmitter")
spores.Rate, spores.Lifetime, spores.Speed = 40, NumberRange.new(3, 6), NumberRange.new(0.3, 0.9)
spores.SpreadAngle, spores.LightEmission, spores.Brightness = Vector2.new(60, 60), 1, 2.5
spores.Size = NumberSequence.new({ NumberSequenceKeypoint.new(0, 0), NumberSequenceKeypoint.new(0.3, 0.14, 0.06), NumberSequenceKeypoint.new(1, 0) })
spores.Color = ColorSequence.new(rgb(190, 255, 240))
spores.Parent = cloud

camera.FieldOfView = 50
game:GetService("RunService").Heartbeat:Connect(function()
	local t = Stage.Time
	camera.CFrame = CFrame.lookAt(V3(3.4 - t * 0.6, 3.1, 25 - t * 0.5), V3(-0.4, 3.2, -8))
end)
