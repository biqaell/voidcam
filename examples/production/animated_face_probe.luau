Stage.Duration = 3
local V,C = Vector3.new,CFrame
local model = Stage:Import("animated_face.gltf")
model.Parent = workspace
local face = assert(model:FindFirstChild("Banner",true))
assert(face:GetAttribute("Morph1")==0,"Node weights override mesh defaults")
local controller = model:FindFirstChildOfClass("AnimationController")
local animator = controller.Animator
local acting = assert(face:FindFirstChildOfClass("FaceControls"))
local expression = animator:LoadAnimation(controller.Expression)
local hold = animator:LoadAnimation(controller.Hold)
local accent = animator:LoadAnimation(controller.Accent)
local options = RaycastParams.new()
options.ExactMeshes = true
options.FilterType = Enum.RaycastFilterType.Include
options.FilterDescendantsInstances = {face}
local function surface(x,y)
    return workspace:Raycast(V(x,y,3),V(0,0,-6),options)
end
local function weight(i)
    return face:GetAttribute("Morph"..i)
end
local function close(a,b)
    assert(math.abs(a-b)<.02, ("Expected %.3f, got %.3f"):format(b,a))
end
local function freeze(track, at, influence)
    track:Play(0,influence or 1,0)
    track.TimePosition = at
end
freeze(expression,.25)
local line = Timeline.new()
line:Call(.3,function()
    close(weight(1),.5)
    close(weight(2),0)
    assert(surface(0,1.34))
    expression:Stop(0)
    freeze(hold,.75)
end)
line:Call(.8,function()
    close(weight(1),1)
    close(weight(2),0)
    hold:Stop(0)
    freeze(expression,.75)
    accent.Priority = Enum.AnimationPriority.Action2
    freeze(accent,.75,.5)
end)
line:Call(1.3,function()
    close(weight(1),.6)
    close(weight(2),.35)
    assert(surface(.75,-.06))
    expression:Stop(0)
    accent:Stop(0)
end)
line:Call(2,function()
    close(weight(1),0)
    close(weight(2),0)
    assert(not surface(0,1.34))
end)
line:Call(2.2,function()
    acting.JawDrop = 1
    acting.LeftBrowLowerer = .7
    assert(surface(.75,-.18),"Native jaw control maps to the target name")
    assert(surface(0,1.45),"Native brow control enlarges the silhouette")
end)
line:Call(2.65,function()
    acting.JawDrop,acting.LeftBrowLowerer=0,0
    assert(not surface(.75,-.18))
end)
line:Play()
workspace.CurrentCamera.CFrame = C.lookAt(V(0,1,5),V(0,1,0))
