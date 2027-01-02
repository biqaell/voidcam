Stage.Duration=2
local V,C=Vector3.new,CFrame.new
local terrain=assert(workspace.Terrain)
assert(terrain:IsA("Terrain"))
assert(not workspace:Raycast(V(0,10,0),V(0,-20,0)),"An empty Terrain is not a collider")
terrain:FillBlock(C(0,2,0),V(24,4,24),Enum.Material.Rock)
terrain:FillBlock(C(0,6,0),V(16,4,16),Enum.Material.Slate)
local query=RaycastParams.new()
query.ExactMeshes=true
query.FilterType=Enum.RaycastFilterType.Include
query.FilterDescendantsInstances={terrain}
local function top(x,z)
    return workspace:Raycast(V(x,20,z),V(0,-30,0),query)
end
local first=assert(top(2,2))
assert(math.abs(first.Position.Y-8)<.01 and first.Instance==terrain and first.Material==Enum.Material.Slate)
local line=Timeline.new()
line:Call(.6,function()
    terrain:FillBall(V(2,6,2),2.5,Enum.Material.Air)
    local lower=assert(top(2,2))
    assert(math.abs(lower.Position.Y-4)<.01 and lower.Material==Enum.Material.Rock)
    assert(math.abs(top(-2,2).Position.Y-8)<.01)
end)
line:Call(1.25,function()
    terrain:Clear()
    assert(not top(2,2))
    terrain:FillBlock(CFrame.Angles(0,math.rad(45),0)*C(0,2,0),V(18,4,8),Enum.Material.Grass)
    assert(top(2,2).Material==Enum.Material.Grass)
end)
line:Play()
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(25,25,34),V(0,4,0))
