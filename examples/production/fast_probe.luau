-- A quarter-stud panel can fall wholly between two 30 Hz sample positions.
Stage.Duration = 1
local V, C = Vector3.new, CFrame.new
local obstacle = Instance.new("Part",workspace)
obstacle.Name = "ThinPanel"
obstacle.Size = V(.24,3,2)
obstacle.CFrame = C(0,2,0)*CFrame.Angles(0,.31,0)
obstacle.Anchored = true
local probe = Instance.new("Part",workspace)
probe.Name = "Probe"
probe.Size,probe.Position,probe.Anchored = V(.4,.4,.4),V(-12,2,0),true
probe.CanQuery = false
local params = RaycastParams.new()
params.FilterType = Enum.RaycastFilterType.Include
params.FilterDescendantsInstances = {obstacle}
local box = assert(workspace:Blockcast(probe.CFrame,probe.Size,V(24,0,0),params))
local sphere = assert(workspace:Spherecast(probe.Position,.2,V(24,0,0),params))
local shape = assert(workspace:Shapecast(probe,V(24,0,0),params))
assert(box.Instance==obstacle and sphere.Instance==obstacle and shape.Instance==obstacle)
assert(math.abs(box.Distance-shape.Distance)<.0001)
assert(sphere.Distance>11.4 and sphere.Distance<11.85 and sphere.Normal.X<-.9)
assert(not workspace:Spherecast(V(-12,4,0),.2,V(24,0,0),params))
local overlaps = OverlapParams.new()
overlaps.FilterType = Enum.RaycastFilterType.Include
overlaps.FilterDescendantsInstances = {obstacle}
assert(#workspace:GetPartBoundsInRadius(V(-12,2,0),.2,overlaps)==0)
assert(#workspace:GetPartBoundsInRadius(V(12,2,0),.2,overlaps)==0)
assert(#workspace:GetPartsInPart(probe,overlaps)==0)
probe.CFrame=C(0,2,0)
assert(workspace:GetPartsInPart(probe,overlaps)[1]==obstacle)

local watch = require("./contact").watch(probe, overlaps)
local entered, exited = watch()
assert(entered[1]==obstacle and #exited==0)
entered, exited = watch()
assert(#entered==0 and #exited==0)
probe.CFrame=C(12,2,0)
entered, exited = watch()
assert(#entered==0 and exited[1]==obstacle)
entered, exited = watch()
assert(#entered==0 and #exited==0)
