Stage.Duration=2
local V=Vector3.new
local parent=Instance.new("Model",workspace)
local chunk=require("./voxel_field").new(parent,V(-2,0,-2),1,V(4,4,4),Enum.Material.Rock)
chunk.fill(V(0,0,0),V(4,3,4),true)
local options=RaycastParams.new()
options.FilterType=Enum.RaycastFilterType.Include
options.ExactMeshes=true
local initial=chunk.rebuild()
assert(chunk.rebuild()==initial,"Steady chunks reuse the same mesh")
local function top(x,z)
    local surface=assert(chunk.rebuild())
    options.FilterDescendantsInstances={surface}
    return assert(workspace:Raycast(V(x,6,z),V(0,-8,0),options)).Position.Y
end
assert(math.abs(top(.5,.5)-3)<.001)
local ball=Instance.new("Part",workspace)
ball.Shape,ball.Material=Enum.PartType.Ball,Enum.Material.Slate
ball.Size,ball.Position=V(.55,.55,.55),V(.5,4,.5)
workspace.Gravity=38
local line=Timeline.new()
line:Call(.6,function()
    assert(ball.Position.Y>2.95,"Rigid collider supports the ball before excavation")
    chunk.fill(V(2,1,2),V(3,3,3),false)
    assert(chunk.rebuild()~=initial)
    assert(math.abs(top(.5,.5)-1)<.001)
    assert(math.abs(top(-.5,.5)-3)<.001)
end)
line:Call(1.6,function()
    assert(ball.Position.Y<1.7 and ball.Position.Y>1.18,"Ball settles on the excavated floor")
end)
line:Play()
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(6,7,8),V(0,1.5,0))
