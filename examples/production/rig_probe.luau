-- Procedural distance weights for an authored skeleton, useful for tails and hoses.
Stage.Duration = 1
local V, C = Vector3.new, CFrame.new
local geometry = Mesh.Capsule(.23,4,16,10)
local bones, spans = {}, {}
for i=1,3 do
    local y = -2+(i-1)*1.33
    local bone = Instance.new("Bone")
    bone.Name = "Link"..i
    bone.CFrame = C(0,if i==1 then y else 1.33,0)
    bone.Parent = bones[i-1]
    bones[i] = bone
    spans[i] = {V(0,y,0),V(0,y+1.33,0)}
end
geometry:WeightsByDistance(nil,spans)
local part=geometry:ToPart(bones)
part.Name,part.Anchored,part.Position,part.Parent = "WeightedHose",true,V(0,2,0),workspace
part.Material=Enum.Material.Metal
local options=RaycastParams.new()
options.ExactMeshes=true
options.FilterType=Enum.RaycastFilterType.Include
options.FilterDescendantsInstances={part}
assert(workspace:Raycast(V(0,3,2),V(0,0,-4),options))
local camera=workspace.CurrentCamera
camera.CFrame=CFrame.lookAt(V(3,2.9,7),V(0,2,0))
game:GetService("RunService"):BindToRenderStep("MoveWeightedMesh",1,function()
    for i,bone in bones do
        bone.Transform=CFrame.Angles(0,0,.25*math.sin(time()*4-i*.62))
    end
end)
