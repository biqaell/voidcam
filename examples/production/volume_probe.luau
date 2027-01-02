Stage.Duration = 1
local V,C = Vector3.new,CFrame
local model=Stage:Import("marker.gltf")
model:PivotTo(C.new(0,1,0)*C.Angles(0,.35,.17))
model.Parent=workspace
local face = model:FindFirstChildWhichIsA("MeshPart",true)
local options=RaycastParams.new()
options.FilterType=Enum.RaycastFilterType.Include
options.FilterDescendantsInstances={face}
local travel=face.CFrame.LookVector*4
local function origin(x,y)
    return face.CFrame:PointToWorldSpace(V(x*face.Size.X,y*face.Size.Y,0))-travel*.5
end
local tip=origin(0,-.18)
local gap=origin(.43,.41)
assert(workspace:Spherecast(gap,.025,travel,options),"Default finds the bounding volume")
options.ExactMeshes=true
assert(not workspace:Spherecast(gap,.025,travel,options),"Sphere passes through the empty corner")
assert(not workspace:Blockcast(C.new(gap)*face.CFrame.Rotation,V(.04,.04,.04),travel,options),
    "Box passes through the empty corner")
local ball=assert(workspace:Spherecast(tip,.06,travel,options))
assert(math.abs(ball.Distance-1.94)<.002 and ball.Normal:Dot(travel.Unit)<-.99)
local box=assert(workspace:Blockcast(C.new(tip)*face.CFrame.Rotation,V(.08,.08,.12),travel,options))
assert(math.abs(box.Distance-ball.Distance)<.002 and box.Normal:Dot(travel.Unit)<-.99)
local edge=assert(workspace:Spherecast(origin(0,-.6),.06,travel,options))
assert(edge.Distance>ball.Distance and edge.Distance<2, "Sphere finds a rounded edge")
assert(not workspace:Spherecast(ball.Position,.06,travel,options),"Initial overlap is skipped")
local probe=Instance.new("Part",workspace)
probe.Shape,probe.Size,probe.Position=Enum.PartType.Ball,V(.12,.12,.12),tip
probe.CanCollide,probe.CanQuery,probe.Anchored=false,false,true
local swept=assert(workspace:Shapecast(probe,travel,options))
assert(math.abs(swept.Distance-ball.Distance)<.002)
probe.Position=swept.Position+swept.Normal*.061
workspace.CurrentCamera.CFrame=C.lookAt(V(.5,1.7,3),V(0,1.1,0))
workspace.CurrentCamera.FieldOfView=29
