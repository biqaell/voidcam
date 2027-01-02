Stage.Duration=2
local V,C=Vector3.new,CFrame.new
local body=Mesh.Block(V(.95,1.25,.55))
body:Transform(V(0,2.53,0))
body:Join(Mesh.Block(V(.68,.65,.58)),C(0,3.67,0))
for _,side in {-1,1} do
    body:Join(Mesh.Block(V(1.42,.32,.34)),C(side*1.09,2.65,0)*CFrame.Angles(0,0,-side*.69))
    body:Join(Mesh.Block(V(.4,1.94,.47)),C(side*.3,1.02,0))
    body:Join(Mesh.Block(V(.43,.23,.67)),C(side*.3,.115,-.09))
end
local actor,bones=require("./humanoid_rig")(body)
actor.Name,actor.Anchored,actor.Parent="A-pose fit",true,workspace
actor.Color=Color3.fromRGB(128,193,212)
local query=RaycastParams.new()
query.FilterType=Enum.RaycastFilterType.Include
query.FilterDescendantsInstances={actor}
query.ExactMeshes=true
local function hit(x,y)
    return workspace:Raycast(V(x,y,4),V(0,0,-8),query)
end
assert(hit(1.4,2.4) and not hit(1.4,3.3),"Rest arms angle down")
bones.LeftUpperArm.Transform=CFrame.Angles(0,0,.94)
assert(not hit(1.4,2.4) and hit(1.4,3.3),"A-pose shoulder lifts the near hand")
assert(hit(-1.4,2.4) and not hit(-1.4,3.3),"The other hand stays in place")
local line=Timeline.new()
line:Keys(bones.LeftUpperArm,"Transform",{
    {0,CFrame.Angles(0,0,.94),"Sine"},{.8,CFrame.identity,"Sine"},{1.7,CFrame.Angles(0,0,.94)}
})
line:Play()
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(4,3.4,9),V(0,2,0))
