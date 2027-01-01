-- Match value and velocity at a control change, then settle to the new target.
-- Useful for gaze, lip controls and other scalar channels. Call with elapsed time.
local M = {}

function M.switch(value, velocity, target, seconds)
    assert(seconds>0, "Transition needs a positive duration")
    return function(elapsed)
        if elapsed<=0 then return value end
        if elapsed>=seconds then return target end
        local u=elapsed/seconds
        local rest=1-u
        return target+(value-target)*rest*rest*(1+2*u)+velocity*seconds*u*rest*rest
    end
end

return M
