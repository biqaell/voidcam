-- One scene VM can rehearse a server and one selected local player's view.
local R = ...
local function players() return R.service("Players") end
local byName, byId = {}, {}
local count = 0
local localPlayer
local P, Remote = {}, {}

function P:GetPlayers()
    local list = {}
    for _, player in byName do table.insert(list,player) end
    table.sort(list,function(a,b) return a.UserId < b.UserId end)
    return list
end

function P:GetPlayerByUserId(userId)
    return byId[userId]
end

function P:GetPlayerFromCharacter(character)
    if not character then return nil end
    for _, player in byName do
        if player.Character == character then return player end
    end
    return nil
end

local function add(name,userId,isLocal)
    assert(type(name)=="string" and name:match("^[%w_]+$") and #name<=20,"Invalid test player name")
    assert(type(userId)=="number" and userId%1==0 and math.abs(userId)<=2147483647 and userId~=0,"Invalid test user ID")
    assert(not byName[name] and not byId[userId] and count<16,"No available slot for that test player")
    assert(isLocal==nil or type(isLocal)=="boolean","Expected boolean local player flag")
    assert(not isLocal or not localPlayer,"Stage already has a local test player")
    local player = R.makePlayer(players(),name,userId,isLocal==true)
    byName[name],byId[userId] = player,player
    count += 1
    if isLocal then localPlayer=player end
    R.fire(players(),"PlayerAdded",player)
    return player
end

local function contains(player)
    return typeof(player)=="Instance" and player:IsA("Player") and byId[player.UserId]==player
end

local function remove(player)
    assert(contains(player),"Expected a joined test player")
    R.fire(players(),"PlayerRemoving",player)
    byId[player.UserId] = nil
    for name, registered in byName do
        if registered == player then byName[name] = nil break end
    end
    count -= 1
    if localPlayer==player then
        localPlayer=nil
        R.clearLocalPlayer(players())
    end
    -- Signal listeners can still inspect the player on this frame.
    task.defer(function() player:Destroy() end)
end

local function inbound(player,event,...)
    assert(contains(player),"Expected a joined test player")
    assert(typeof(event)=="Instance" and event:IsA("RemoteEvent"),"Expected a RemoteEvent")
    R.fire(event,"OnServerEvent",player,...)
end

function Remote:FireServer(...)
    assert(localPlayer,"Create a local test player before using FireServer")
    inbound(localPlayer,self,...)
end

function Remote:FireClient(player,...)
    assert(contains(player),"Expected a joined test player")
    if player==localPlayer then R.fire(self,"OnClientEvent",...) end
end

function Remote:FireAllClients(...)
    if localPlayer then R.fire(self,"OnClientEvent",...) end
end

return P, Remote, add, remove, inbound
