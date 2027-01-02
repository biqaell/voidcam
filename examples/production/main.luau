-- Small production fixture. No episode assets are required.
Stage.Duration = 2
local V, C, A = Vector3.new, CFrame.new, CFrame.Angles
local function part(name, size, position, color, parent)
    local p = Instance.new("Part", parent or workspace)
    p.Name, p.Size, p.Position, p.Color = name, size, position, color
    p.Anchored = true
    return p
end
local gray = Color3.fromRGB(72, 84, 103)
local amber = Color3.fromRGB(234, 144, 57)
workspace.Gravity = 55
local stage = part("StageFloor", V(24,1,24), V(0,-.5,0), gray)
local floor = OverlapParams.new()
floor.FilterType = Enum.RaycastFilterType.Include
floor.FilterDescendantsInstances = {stage}
assert(#workspace:GetPartBoundsInBox(C(0,0,0), V(3,1,3), floor) == 1)

local camera = workspace.CurrentCamera
camera.CFrame = CFrame.lookAt(V(0,4,9), V(0,1.8,0))
camera.FieldOfView = 48

local marker = Stage:Import("marker.gltf")
marker:PivotTo(C(2.45,1.05,0)*A(0,math.pi,0))
marker.Parent = workspace
-- An empty corner of the imported triangle lies inside its bounding box.
local face = marker:FindFirstChildWhichIsA("MeshPart", true)
local meshParams = RaycastParams.new()
meshParams.FilterType = Enum.RaycastFilterType.Include
meshParams.FilterDescendantsInstances = {marker}
local rayDirection = face.CFrame.LookVector * 2
local function testRay(x, y)
    local point = face.CFrame:PointToWorldSpace(V(x*face.Size.X,y*face.Size.Y,0))
    return workspace:Raycast(point-rayDirection*.5,rayDirection,meshParams)
end
assert(testRay(.43,.43), "Expected bounding box at empty corner")
meshParams.ExactMeshes = true
local triangleHit = assert(testRay(0,-.2), "Expected rigid triangle hit")
assert(triangleHit.Instance==face and triangleHit.Normal:Dot(rayDirection.Unit)<-.99)
assert(math.abs(triangleHit.Distance-1)<.001)
assert(not testRay(.43,.43), "Ray hit the empty corner of a triangle")

local model = Instance.new("Model", workspace)
local head = part("Head", V(1.8,1.45,1.1), V(-2,2.8,0), gray, model)
local jaw = part("Jaw",V(1,.2,.22), V(-2,2.38,.61), amber, model)
local hinge = Instance.new("Motor6D", jaw)
hinge.Name, hinge.Part0, hinge.Part1 = "JawJoint", head, jaw
hinge.C0 = C(0,-.42,.61)
jaw.CanCollide = false
jaw.Anchored = false

local controller = Instance.new("AnimationController", model)
local animator = Instance.new("Animator", controller)
local function clip(name, open)
    local line = Timeline.new()
    line:Keys(hinge,"Transform",{
        {0, CFrame.identity},
        {.24, C(0,-open,0)*A(open*.65,0,0)},
        {.55, CFrame.identity},
    })
    return animator:LoadAnimation(line:ToAnimation(name))
end
local small, large = clip("SoftVowel", .07), clip("OpenVowel", .22)
small:Play(.05, 1)
local eye = part("EyeIndicator",V(.65,.15,.05), V(-2,3.02,.57), amber)
-- IK holds a tool tip on a station while the base shifts.
local rig = Instance.new("Model", workspace)
rig.Name = "BenchArm"
local links = {}
for i = 1, 3 do
    local link = part("Link"..i, V(.25,.7,.25), V(-.45,2.6-.7*i,-.5), gray, rig)
    link.CanCollide = false
    link.Anchored = i==1
    links[i] = link
    if i > 1 then
        local joint = Instance.new("Motor6D", link)
        joint.Part0,joint.Part1 = links[i-1],link
        joint.C0,joint.C1 = C(0,-.35,0), C(0,.35,0)
    end
end
local target = part("ToolSocket", V(.13,.13,.13), V(-.14,.87,-.42), amber)
target.CanCollide = false
local ik = Instance.new("IKControl", rig)
ik.Type, ik.ChainRoot, ik.EndEffector = Enum.IKControlType.Position, links[1], links[3]
ik.SmoothTime,ik.Target = 0,target
local fragments = {}
for i = 1, 5 do
    local piece = part("Tile"..i,V(.48,.55,.68),V(1.08+i*.49,.275,0),gray)
    piece.Material = Enum.Material.Concrete
    fragments[i] = piece
end
local emitter = part("ImpactEmitter", V(.05,.05,.05), V(2.45,.7,0), amber)
emitter.Transparency, emitter.CanCollide, emitter.CanQuery = 1,false,false
local sound = Instance.new("Sound", emitter)
sound.SoundId = Synth.Save("production-hit", { Layers = {
    { Wave = "Noise", Duration = .22, Decay = .11, Sustain = 0, Volume = .5,
      Filter = { Pass = "Low", Cutoff = 1900 } },
    { Wave = "Sine", Frequency = {140,60}, Duration = .21, Decay = .15, Sustain = 0, Volume = .42 }
} })
sound.RollOffMinDistance, sound.RollOffMaxDistance = 4, 35
sound:SetAttribute("SpatialSound", true)

local dust = Instance.new("ParticleEmitter", emitter)
dust.Rate, dust.Speed, dust.Lifetime = 0, NumberRange.new(2,5), NumberRange.new(.15,.43)
dust.Size, dust.Color = NumberSequence.new(.14), ColorSequence.new(amber)
dust.SpreadAngle, dust.Acceleration = Vector2.new(60,60), V(0,-12,0)
local light = Instance.new("PointLight", emitter)
light.Color, light.Range, light.Brightness = amber, 4, 0
local filter = RaycastParams.new()
filter.FilterType, filter.FilterDescendantsInstances = Enum.RaycastFilterType.Include, fragments
local contact = require("./contact")
local striker = part("Striker", V(.4,.4,.4), V(2.45,3,0), amber)
striker.Shape, striker.CanCollide, striker.CanQuery = Enum.PartType.Ball,false,false
local scanStrike = contact.once(striker,.2,filter)
local fired, switched, reply, checkedRig = false, false, false, false
local returnEmitter = part("ReflectionEmitter", V(.05,.05,.05), V(-2.6,.7,-.1), amber)
returnEmitter.Transparency, returnEmitter.CanCollide, returnEmitter.CanQuery = 1,false,false
local response = sound:Clone()
response.Parent = returnEmitter
response.PlaybackSpeed = .85
local aim = require("./transition")
local eyeLean = aim.switch(0, 0.16, -0.18, .16)
assert(eyeLean(0) == 0 and eyeLean(1) == -.18)
game:GetService("RunService"):BindToRenderStep("ProductionFixture", 1, function()
    local t = time()
    if t < 7/6 then
        camera.CFrame = CFrame.lookAt(V(-.42*math.max(0,1-t/.55),4,9),V(0,1.8,0))
    else
        camera.CFrame = CFrame.lookAt(V(1.1,3.25,7.5), V(-.7,1.8,0))
    end
    if t >= .18 and not switched then
        switched = true
        small:Stop(.12)
        large:Play(.12, 1)
    end
    -- Independent lid and jaw motion. The lid eases in and out over a blink.
    local blink = math.max(0,1-math.abs(t-.83)/.08)
    eye.Position = V(-2+eyeLean(math.max(0,t-.18)),3.02,.57)
    links[1].CFrame = C(-.45-.14*math.sin(t*3),1.9,-.5)
    eye.Size = V(.65,.15-.13*blink,.05)
    if t >= .43 and not checkedRig then
        checkedRig = true
        assert((links[3].Position-target.Position).Magnitude < .38, "IK tip left socket")
        assert(jaw.Position.Y < head.Position.Y-.47, "Jaw blend did not reach its open pose")
    end
    if not fired then
        local u = math.clamp((t-.47)/.41,0,1)
        local hit = scanStrike(V(2.45,3-3*u^2,0))
        if hit then
            fired = t
            emitter.Position = hit.Position
            sound:Play()
            dust:Emit(20)
            for i,p in fragments do
                p.Anchored = false
                p:ApplyImpulse(V((i-3)*.5,1.5+i*.12,-.4) * p.Mass)
            end
        end
    end
    if t >= 1.42 and not reply then
        reply = true
        response:Play()
    end
    light.Brightness = if fired then 5*math.exp(-12*(t-fired)) else 0
end)
