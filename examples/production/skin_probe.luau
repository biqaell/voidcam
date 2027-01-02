-- The deformed left edge moves up and outside the bind-pose box.
Stage.Duration = 1
local V, C = Vector3.new, CFrame.new
local model = Stage:Import("skin.gltf")
model.Parent = workspace
local flex = assert(model:FindFirstChild("Flex",true))
assert(flex:IsA("Bone"))
local query = RaycastParams.new()
query.ExactMeshes = true
query.FilterType = Enum.RaycastFilterType.Include
query.FilterDescendantsInstances = {assert(model:FindFirstChild("Banner",true))}
local function ray(x,y)
    return workspace:Raycast(V(x,y,3),V(0,0,-6),query)
end
assert(ray(-.8,.5),"Expected rest surface")
assert(not ray(-.8,1.5),"Expected empty space above the bind pose")
flex.Transform = C(0,1.3,0)
assert(not ray(-.8,.5),"Previous pose must stop blocking the ray")
local hit = assert(ray(-.8,1.5),"Expected deformed surface outside the bind bounds")
assert(hit.Instance:IsA("MeshPart") and math.abs(hit.Distance-3)<.001)
assert(hit.Normal.Z>.99)
assert(ray(.85,.5),"Opposite edge remains in place")

local lamp = Instance.new("PointLight")
local marker = Instance.new("Part",workspace)
marker.Anchored,marker.CanQuery,marker.CanCollide = true,false,false
marker.Shape,marker.Size,marker.Position = Enum.PartType.Ball,V(.09,.09,.09),hit.Position+V(0,0,.02)
marker.Material = Enum.Material.Neon
lamp.Parent,lamp.Range,lamp.Brightness = marker,2,.6
workspace.CurrentCamera.CFrame = CFrame.lookAt(V(2.6,2.1,5),V(0,1,0))
