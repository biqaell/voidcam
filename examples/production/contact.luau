-- Follow an authored path until the first volume hit. Use one instance per cue.
-- The filter should exclude the probe and list the set pieces eligible for impact.
local M = {}

function M.once(probe, radius, filter)
    local previous = probe.Position
    local hitOnce = false
    return function(nextPosition)
        if hitOnce then return nil end
        local delta = nextPosition-previous
        if delta.Magnitude<1e-6 then return nil end
        local hit = workspace:Spherecast(previous,radius,delta,filter)
        if hit then
            probe.Position = previous+delta.Unit*hit.Distance
            hitOnce = true
        else
            probe.Position = nextPosition
            previous = nextPosition
        end
        return hit
    end
end

-- Report enter and exit once per pair. Call after moving the probe each step.
-- A fast crossing still needs a sweep if neither endpoint overlaps.
function M.watch(probe, options)
    local previous = {}
    local wasInside = {}
    return function()
        local inside = {}
        local entered, exited = {}, {}
        local hits = workspace:GetPartsInPart(probe,options)
        for i, part in hits do
            inside[part] = true
            if not wasInside[part] then
                table.insert(entered,part)
            end
        end
        for i, part in previous do
            if not inside[part] then
                table.insert(exited,part)
            end
        end
        previous,wasInside = hits,inside
        return entered,exited
    end
end

return M
