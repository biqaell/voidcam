-- Queue recorded input on the same clock as the scene.
local R = ...
local function service() return R.service("UserInputService") end
local mouse = Vector2.zero
local pressed, pads = {}, {}
local lastType = Enum.UserInputType.None
local M = {}

function M:IsKeyDown(key)
    assert(typeof(key) == "EnumItem" and key.EnumType == Enum.KeyCode, "Expected KeyCode")
    return pressed[key] == true
end

function M:GetMouseLocation()
    return mouse
end

function M:GetLastInputType()
    return lastType
end

function M:GetGamepadState(device)
    assert(typeof(device) == "EnumItem" and device.EnumType == Enum.UserInputType and
        device.Name:match("^Gamepad[1-8]$"), "Expected Gamepad1 through Gamepad8")
    local result = {}
    for _, input in pads[device] or {} do table.insert(result,input) end
    table.sort(result,function(a,b) return a.KeyCode.Value < b.KeyCode.Value end)
    return result
end

local events = {Begin="InputBegan", Change="InputChanged", End="InputEnded", Cancel="InputEnded"}
local queued = 0
local function queue(at, device, key, phase, position, delta, processed)
    assert(type(at) == "number" and at >= time() and at <= 600, "Input cue must be in the scene clock range")
    assert(typeof(device) == "EnumItem" and device.EnumType == Enum.UserInputType, "Expected UserInputType")
    assert(typeof(key) == "EnumItem" and key.EnumType == Enum.KeyCode, "Expected KeyCode")
    assert(typeof(phase) == "EnumItem" and phase.EnumType == Enum.UserInputState and events[phase.Name], "Invalid input phase")
    assert(queued < 30000, "Input cue budget exceeded")
    position, delta = position or Vector3.zero, delta or Vector3.zero
    assert(typeof(position)=="Vector3" and position.Magnitude < math.huge, "Expected finite input position")
    assert(typeof(delta)=="Vector3" and delta.Magnitude < math.huge, "Expected finite input delta")
    assert(processed == nil or type(processed) == "boolean", "Expected boolean gameProcessedEvent")
    queued += 1

    task.delay(at-time(),function()
        queued -= 1
        local ending = phase.Name == "End" or phase.Name == "Cancel"
        local input = R.inputObject(device,key,phase,position,delta)
        if device == Enum.UserInputType.Keyboard then
            pressed[key] = if ending then nil else true
        elseif device.Name:match("^Mouse") then
            mouse = Vector2.new(position.X,position.Y)
        elseif device.Name:match("^Gamepad[1-8]$") then
            local pad = pads[device] or {}
            pads[device] = pad
            pad[key] = if ending then nil else input
        end
        if lastType ~= device then
            lastType = device
            R.fire(service(),"LastInputTypeChanged",device)
        end
        R.fire(service(),events[phase.Name],input,processed or false)
    end)
end

return M, queue
