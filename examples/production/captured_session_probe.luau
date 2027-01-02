local log=require("./captured_input")
assert(#log>0 and #log<=30000)
local origin=log[1][1]
local tail=log[#log][1]-origin
assert(tail>=0 and tail<=600)
Stage.Duration=tail+.5
local V=Vector3.new
local world=Instance.new("Part",workspace)
world.Name,world.Anchored,world.Size,world.Position="Input floor",true,V(19,.25,19),V(0,-.125,0)
world.Color=Color3.fromRGB(62,71,84)
local actors={}
local function simulate(_,position,direction,dt)
    local p=position+direction*dt*4
    return V(math.clamp(p.X,-8,8),position.Y,math.clamp(p.Z,-8,8))
end
local session=require("./local_session").new(0,simulate,function(state)
    for name,position in state do actors[name].Position=position end
end)
local index=1
local function replay(now)
    while index<=#log and log[index][1]-origin<=now do
        local at,name,x,z,action=table.unpack(log[index])
        local tick=at-origin
        session:step(tick)
        if action=="leave" then
            if actors[name] then actors[name]:Destroy() end
            actors[name]=nil
            session:leave(name)
        else
            if not actors[name] then
                local actor=Instance.new("Part",workspace)
                actor.Name,actor.Anchored,actor.Size=name,true,V(.8,1.2,.8)
                actor.Color=if next(actors) then Color3.fromRGB(96,160,207) else Color3.fromRGB(238,164,89)
                actors[name]=actor
                session:join(name,V(0,.6,0))
            end
            session:input(name,V(x,0,z),tick)
        end
        index+=1
    end
    session:step(now)
end
game:GetService("RunService"):BindToRenderStep("CapturedInput",1,function() replay(time()) end)
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(9,8,10),V(0,0,0))
