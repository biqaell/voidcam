-- A material-aware impact. The query, particles and sound share one contact.
Stage.Duration = 1.6
local V, C = Vector3.new, CFrame.new
local function part(size, position, material, color)
    local p = Instance.new("Part", workspace)
    p.Anchored, p.Size, p.Position = true, size, position
    p.Material, p.Color = material, color
    return p
end

local slab = part(V(9, .5, 6), V(0, -.25, 0), Enum.Material.Metal, Color3.fromRGB(49, 65, 82))
slab.CFrame = C(slab.Position) * CFrame.Angles(0, 0, .08)
local hammer = part(V(1.4, 1, 1.4), V(0, 4, 0), Enum.Material.Metal, Color3.fromRGB(218, 136, 42))
local camera = workspace.CurrentCamera
camera.CFrame = CFrame.lookAt(V(5, 3, 8), V(0, 1, 0))
camera.FieldOfView = 38

local filter = RaycastParams.new()
filter.FilterType = Enum.RaycastFilterType.Include
filter.FilterDescendantsInstances = {slab}
local hit = assert(workspace:Raycast(hammer.Position, V(0, -8, 0), filter))
local metal = hit.Material == Enum.Material.Metal
local ring = Instance.new("Sound", workspace)
ring.SoundId = Synth.Save("contact", {
    Seed = 81,
    Reverb = { Mix = .1, Decay = .32 },
    Layers = {
        { Wave = "Sine", Frequency = {170, 58}, Duration = .24, Decay = .18, Sustain = 0, Volume = .7 },
        { Wave = "Noise", Duration = .065, Decay = .05, Sustain = 0, Volume = .35,
          Filter = { Pass = "Low", Cutoff = metal and 3800 or 1200 } },
        { Wave = "Sine", Frequency = metal and 973 or 216, Duration = .4, Decay = .34, Sustain = 0,
          Volume = metal and .17 or .06 },
    },
})
ring.Volume = .85
local sparks = Instance.new("ParticleEmitter", hammer)
sparks.Rate = 0
sparks.Speed = NumberRange.new(4, 10)
sparks.Lifetime = NumberRange.new(.09, .32)
sparks.Acceleration = V(0, -32, 0)
sparks.SpreadAngle = Vector2.new(80, 80)
sparks.Color = ColorSequence.new(Color3.fromRGB(255, 194, 85))
sparks.Size = NumberSequence.new(.095)
sparks.LightEmission = 1
local contactTime = .5
local seated = hit.Position + hit.Normal * .5
local fired = false
game:GetService("RunService"):BindToRenderStep("Strike", 1, function()
    local age = time() - contactTime
    local lift = if age < 0 then 3.5 * (1 - (time()/contactTime)^3)
        else .26 * math.abs(math.sin(age * 21)) * math.exp(-age * 10)
    hammer.CFrame = C(seated + hit.Normal * lift) * slab.CFrame.Rotation
    if age >= 0 and not fired then
        fired = true
        ring:Play()
        sparks:Emit(if metal then 32 else 12)
    end
end)
