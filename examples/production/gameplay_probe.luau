Stage.Duration=2
local V=Vector3.new
local session=require("./local_session")
local function move(_,position,input,dt)
    local nextPosition=position+input*dt*4
    return V(math.clamp(nextPosition.X,-3,3),position.Y,math.clamp(nextPosition.Z,-2,2))
end
local function timeline(replay)
    replay:join("Amber",V(-2,.6,-1))
    replay:join("Blue",V(2,.6,1))
    replay:input("Amber",V(1,0,0),0)
    replay:input("Blue",V(-1,0,0),0)
    replay:input("Amber",V(0,0,1),.55)
    replay:input("Blue",V(0,0,-1),.55)
    replay:input("Amber",V(0,0,0),1.1)
    replay:input("Blue",V(0,0,0),1.1)
end
local coarse = session.new(.1,move)
local fine = session.new(.1,move)
timeline(coarse)
timeline(fine)
coarse:step(.09)
assert(coarse.players.Amber.position.X==-2)
coarse:step(1.3)
for i=1,130 do fine:step(i/100) end
assert((coarse.players.Amber.position-fine.players.Amber.position).Magnitude<.0001)
assert((coarse.players.Blue.position-fine.players.Blue.position).Magnitude<.0001)
assert(math.abs(coarse.players.Amber.position.X-.2)<.0001)
coarse:input("Blue",V(1,0,0),1.4)
coarse:leave("Blue")
coarse:join("Blue",Vector3.zero)
coarse:step(2)
assert(coarse.players.Blue.position==Vector3.zero)

local floor=Instance.new("Part",workspace)
floor.Size,floor.Position,floor.Anchored=V(8,.25,6),V(0,-.125,0),true
floor.Color=Color3.fromRGB(59,67,82)
local markers={}
for name,color in {Amber=Color3.fromRGB(238,163,75),Blue=Color3.fromRGB(76,153,207)} do
    local part=Instance.new("Part",workspace)
    part.Name,part.Anchored,part.Size,part.Color=name,true,V(.65,1.2,.65),color
    markers[name]=part
end
local live=session.new(.1,move,function(snapshot)
    for name,position in snapshot do markers[name].Position=position end
end)
timeline(live)
game:GetService("RunService"):BindToRenderStep("SessionReplay",1,function()
    live:step(time())
end)
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(6,6,10),V(0,.2,0))
