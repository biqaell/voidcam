Stage.Duration=2
local V,C=Vector3.new,CFrame.new
local torso=Mesh.Block(V(.95,1.25,.55))
torso:Transform(V(0,2.53,0))
local function box(size,x,y,z)
    torso:Join(Mesh.Block(size),C(x,y,z))
end
box(V(.68,.65,.58),0,3.67,0)
for _,side in {-1,1} do
    box(V(1.65,.34,.38),side*1.3,3.08,0)
    box(V(.4,1.94,.47),side*.3,1.02,0)
    box(V(.43,.23,.67),side*.3,.115,-.09)
end
local actor,bones=require("./humanoid_rig")(torso)
actor.Name,actor.Anchored,actor.Parent="T-pose fit",true,workspace
actor.Color=Color3.fromRGB(218,160,87)
local query=RaycastParams.new()
query.FilterType=Enum.RaycastFilterType.Include
query.FilterDescendantsInstances={actor}
query.ExactMeshes=true
local function test(y)
    return workspace:Raycast(V(1.64,y,4),V(0,0,-8),query)
end
assert(test(3.08),"Rest arm surface")
assert(not test(3.82),"Open space above the rest arm")
bones.LeftUpperArm.Transform=CFrame.Angles(0,0,.67)
assert(not test(3.08),"Posed arm leaves the rest silhouette")
assert(test(3.82),"Inferred shoulder affects the weighted arm")
local line=Timeline.new()
line:Keys(bones.LeftUpperArm,"Transform",{
    {0,CFrame.Angles(0,0,.67),"Sine"},
    {.8,CFrame.identity,"Sine"},
    {1.7,CFrame.Angles(0,0,.67)}
})
line:Play()
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(4,3.4,9),V(0,2,0))
