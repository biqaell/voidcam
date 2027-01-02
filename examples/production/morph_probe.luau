-- One weighted shape key and one independent bone motion on a shared mesh.
Stage.Duration = 2
local V, C = Vector3.new, CFrame.new
local model = Stage:Import("morph.gltf")
model.Parent = workspace
local face = assert(model:FindFirstChild("Banner",true))
assert(face:GetAttribute("MorphCount")==2 and face:GetAttribute("Morph1")==.25)
local params = RaycastParams.new()
params.ExactMeshes = true
params.FilterType = Enum.RaycastFilterType.Include
params.FilterDescendantsInstances = {face}
local function hit(x,y)
    return workspace:Raycast(V(x,y,4),V(0,0,-8),params)
end
assert(hit(0,1.08) and not hit(0,1.45))
local flex = assert(model:FindFirstChild("Flex",true))
local act = require("./face_controls")(face,{RaiseBrow=1,OpenJaw=2})
local function checkPose(active)
    act({OpenJaw=if active then 1 else 0},{RaiseBrow=if active then 1 else 0})
    flex.Transform = if active then C(0,.24,0) else CFrame.identity
    assert((hit(0,1.45)~=nil)==active)
    assert(hit(.75,.32),"Base surface always remains")
    assert((hit(.75,-.18)~=nil)==active,"Jaw changes the lower silhouette")
end
checkPose(false)
local line=Timeline.new()
line:Call(.55,function() checkPose(true) end)
line:Call(1.55,function() checkPose(false) end)
line:Play()
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(0,1,5),V(0,1,0))
workspace.CurrentCamera.FieldOfView=38
