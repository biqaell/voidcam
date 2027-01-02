-- Replay input against an authoritative simulation on Voidcam's virtual clock.
-- A transport queue models fixed delay. State snapshots contain player positions.
local Session = {}
Session.__index = Session

function Session.new(latency, move, publish)
    assert(latency>=0 and latency<=5)
    return setmetatable({
        latency=latency,move=move,publish=publish,
        players={},messages={},nextSerial=0,clock=0,
    },Session)
end

function Session:join(name, position)
    assert(not self.players[name], "Player name already exists")
    self.players[name]={position=position,input=Vector3.zero,last=0}
end

function Session:leave(name)
    self.players[name]=nil
    -- A later join with the same name must not receive the departed player's inputs.
    for i=#self.messages,1,-1 do
        if self.messages[i].name==name then
            table.remove(self.messages,i)
        end
    end
end

function Session:input(name, direction, at)
    assert(self.players[name],"Unknown player")
    assert(at>=self.clock and at<math.huge)
    assert(direction.Magnitude<math.huge)
    self.nextSerial+=1
    table.insert(self.messages,{
        name=name,due=at+self.latency,serial=self.nextSerial,
        input=if direction.Magnitude>1 then direction.Unit else direction,
    })
end

function Session:step(now)
    assert(now>=self.clock and now<math.huge)
    local function advance(to)
        local dt=to-self.clock
        if dt>0 then
            for name,player in self.players do
                player.position=self.move(name,player.position,player.input,dt)
            end
            self.clock=to
        end
    end
    table.sort(self.messages,function(a,b)
        return a.due<b.due or (a.due==b.due and a.serial<b.serial)
    end)
    local applied=0
    for i,message in self.messages do
        if message.due>now then break end
        advance(message.due)
        local player=self.players[message.name]
        if player and message.serial>player.last then
            player.input,player.last=message.input,message.serial
        end
        applied=i
    end
    if applied>0 then
        local remaining={}
        for i=applied+1,#self.messages do
            table.insert(remaining,self.messages[i])
        end
        self.messages=remaining
    end
    advance(now)
    if self.publish then
        local snapshot={}
        for name,player in self.players do
            snapshot[name]=player.position
        end
        self.publish(snapshot)
    end
end

return Session
