Stage.Duration=2
local V=Vector3.new
local U,K,S=Enum.UserInputType,Enum.KeyCode,Enum.UserInputState
assert(K.Unknown==K.None and K:FromValue(0)==K.None)
local input=game:GetService("UserInputService")
local players=game:GetService("Players")
local remote=Instance.new("RemoteEvent",game:GetService("ReplicatedStorage"))
local left=Instance.new("Part",workspace)
local right=Instance.new("Part",workspace)
left.Name,left.Anchored,left.Position,left.Color="Amber",true,V(-2,.5,0),Color3.fromRGB(230,149,62)
right.Name,right.Anchored,right.Position,right.Color="Blue",true,V(2,.5,0),Color3.fromRGB(72,158,232)
local floor=Instance.new("Part",workspace)
floor.Anchored,floor.Size,floor.Position=true,V(12,.2,8),V(0,-.2,0)
floor.Color=Color3.fromRGB(60,67,82)
workspace.CurrentCamera.CFrame=CFrame.lookAt(V(6,5,9),V(0,0,0))

local added,removed,ack,changes=0,0,0,0
players.PlayerAdded:Connect(function(player)
    assert(player:IsA("Player") and players:GetPlayerByUserId(player.UserId)==player)
    added+=1
end)
players.PlayerRemoving:Connect(function(player)
    assert(player.Name=="Blue")
    removed+=1
end)
local amber=Stage:AddTestPlayer("Amber",-1,true)
local blue=Stage:AddTestPlayer("Blue",-2)
assert(players.LocalPlayer==amber and #players:GetPlayers()==2)
local character=Instance.new("Model",workspace)
character.Name="AmberCharacter"
left.Parent=character
amber.Character=character
assert(players:GetPlayerFromCharacter(character)==amber)

remote.OnServerEvent:Connect(function(who, step)
    assert((who==amber or who==blue) and step>=0 and step<=1)
    local actor=if who==amber then left else right
    actor.Position+=V(0,0,step)
    remote:FireClient(who,step)
end)
remote.OnClientEvent:Connect(function(step)
    assert(step==1 or step==0)
    ack+=1
end)
input.LastInputTypeChanged:Connect(function(kind)
    assert(kind==U.Keyboard or kind==U.MouseMovement or kind==U.Gamepad1)
    changes+=1
end)
input.InputBegan:Connect(function(event,processed)
    assert(event:IsA("InputObject") and event.UserInputState==S.Begin)
    assert(not processed and event.KeyCode==K.D and input:IsKeyDown(K.D))
    remote:FireServer(1)
end)
input.InputEnded:Connect(function(event,processed)
    assert(event.UserInputState==S.End and not processed and not input:IsKeyDown(K.D))
end)
input.InputChanged:Connect(function(event,processed)
    if event.UserInputType==U.MouseMovement then
        assert(processed and input:GetMouseLocation()==Vector2.new(12,24))
        assert(event.Delta==V(4,9,0))
    else
        assert(event.UserInputType==U.Gamepad1 and not processed)
        local state=input:GetGamepadState(U.Gamepad1)
        assert(#state==1 and state[1].KeyCode==K.Thumbstick1 and state[1].Position==V(.5,.75,0))
        Stage:ReceiveTestRemote(blue,remote,1)
    end
end)
Stage:QueueInput(.14,U.Keyboard,K.D,S.Begin)
Stage:QueueInput(.32,U.Keyboard,K.D,S.End)
Stage:QueueInput(.5,U.MouseMovement,K.None,S.Change,V(12,24,0),V(4,9,0),true)
Stage:QueueInput(.7,U.Gamepad1,K.Thumbstick1,S.Change,V(.5,.75,0))
task.delay(.9,function()
    assert(added==2 and changes==3 and ack==1)
    assert(left.Position.Z==1 and right.Position.Z==1)
    remote:FireAllClients(0)
    Stage:RemoveTestPlayer(blue)
end)
task.delay(1.2,function()
    assert(removed==1 and #players:GetPlayers()==1 and ack==2)
    assert(not players:GetPlayerByUserId(-2) and input:GetLastInputType()==U.Gamepad1)
    print("Native input events and local player remotes passed")
end)
