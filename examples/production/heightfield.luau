-- Build a local terrain patch from a function in world X and Z.
-- Use heightSample for exact contact with the visible triangles.
local M = {}
local V = Vector3.new

function M.patch(parent, x, z, span, divisions, height)
    assert(span > 0 and span < 10000 and divisions%1 == 0
        and divisions >= 1 and divisions <= 64, "Invalid terrain patch dimensions")
    local vertices, triangles = {}, {}
    local stride = divisions+1
    for row = 0, divisions do
        for column = 0, divisions do
            local px,pz = x+span*column/divisions,z+span*row/divisions
            local y = height(px,pz)
            assert(y == y and math.abs(y) < 10000, "Invalid terrain height")
            table.insert(vertices,V(px,y,pz))
        end
    end
    for row = 0, divisions-1 do
        for column = 0, divisions-1 do
            local a = row*stride+column
            table.insert(triangles,{a,a+stride,a+1})
            table.insert(triangles,{a+1,a+stride,a+stride+1})
        end
    end
    local geometry = Mesh.FromPolygons(vertices,triangles)
    geometry:Shade(180)
    local part = geometry:ToPart()
    part.Name,part.Anchored,part.CanCollide = "GroundPatch",true,false
    part.Material,part.Parent = Enum.Material.Rock,parent
    return part
end

function M.heightSample(ground, top, depth)
    local filter = RaycastParams.new()
    filter.ExactMeshes = true
    filter.FilterType = Enum.RaycastFilterType.Include
    filter.FilterDescendantsInstances = {ground}
    return function(x,z)
        return workspace:Raycast(V(x,top,z),V(0,-depth,0),filter)
    end
end

return M
