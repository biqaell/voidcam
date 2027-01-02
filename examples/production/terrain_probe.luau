Stage.Duration = 1
local heightfield = require("./heightfield")
local V = Vector3.new
local land = Instance.new("Model",workspace)
land.Name = "SculptedGround"
local function hill(x,z)
    return 1.7*math.exp(-.09*(x*x+z*z))
end
heightfield.patch(land,-6,-3,6,12,hill)
heightfield.patch(land,0,-3,6,12,hill)
local sample = heightfield.heightSample(land,7,15)
local peak = assert(sample(0,0))
assert(math.abs(peak.Position.Y-hill(0,0))<.001)
local slope = assert(sample(2,1))
assert(math.abs(slope.Position.Y-hill(2,1))<.001)
assert(slope.Normal.X>.1 and slope.Normal.Y>.8)
assert(not sample(7,0),"Outside the terrain patches")
local mark = Instance.new("Part",workspace)
mark.Anchored,mark.Size,mark.Position = true,V(.19,.17,.32),slope.Position+V(0,.09,0)
mark.Material = Enum.Material.Neon
workspace.CurrentCamera.CFrame = CFrame.lookAt(V(6,5,8),V(0,.7,0))
game:GetService("RunService"):BindToRenderStep("InspectGround",1,function()
    local x = -2+4*time()
    local hit = assert(sample(x,1),"Height sampling must remain continuous across patches")
    local up = hit.Normal
    local forward = (V(1,0,0)-up*up.X).Unit
    local position = hit.Position+up*.085
    mark.CFrame = CFrame.lookAt(position,position+forward,up)
end)
