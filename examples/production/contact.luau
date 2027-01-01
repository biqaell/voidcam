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

return M
