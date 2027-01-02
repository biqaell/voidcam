-- Editable voxel chunks for film sets. Coordinates are zero-based, bounds half-open.
local V,C = Vector3.new,CFrame.new
local field = {}

local faces = {
    {V(-1,0,0),{V(0,0,0),V(0,0,1),V(0,1,1),V(0,1,0)}},
    {V(1,0,0),{V(1,0,0),V(1,1,0),V(1,1,1),V(1,0,1)}},
    {V(0,-1,0),{V(0,0,0),V(1,0,0),V(1,0,1),V(0,0,1)}},
    {V(0,1,0),{V(0,1,0),V(0,1,1),V(1,1,1),V(1,1,0)}},
    {V(0,0,-1),{V(0,0,0),V(0,1,0),V(1,1,0),V(1,0,0)}},
    {V(0,0,1),{V(0,0,1),V(1,0,1),V(1,1,1),V(0,1,1)}},
}

function field.new(parent, origin, step, size, material, queryCells)
    assert(step>0 and step<1000)
    for _,n in {size.X,size.Y,size.Z} do assert(n%1==0 and n>=1 and n<=32) end
    assert(size.X*size.Y*size.Z<=8192)
    local occupied, dirty = {}, true
    local active, colliderRoot
    local function key(x,y,z)
        if x>=0 and y>=0 and z>=0 and x<size.X and y<size.Y and z<size.Z then
            return (x*size.Y+y)*size.Z+z
        end
    end
    local function exists(x,y,z)
        local at=key(x,y,z)
        return at~=nil and occupied[at]==true
    end
    local chunk = {}
    function chunk.fill(minimum,maximum,solid)
        assert(typeof(solid)=="boolean")
        for _,p in {minimum,maximum} do
            assert(p.X%1==0 and p.Y%1==0 and p.Z%1==0)
            assert(p.X>=0 and p.Y>=0 and p.Z>=0 and p.X<=size.X and p.Y<=size.Y and p.Z<=size.Z)
        end
        assert(minimum.X<maximum.X and minimum.Y<maximum.Y and minimum.Z<maximum.Z)
        for x=minimum.X,maximum.X-1 do
            for y=minimum.Y,maximum.Y-1 do
                for z=minimum.Z,maximum.Z-1 do
                    local at=key(x,y,z)
                    if (occupied[at]==true)~=solid then
                        occupied[at]=if solid then true else nil
                        dirty=true
                    end
                end
            end
        end
    end
    function chunk.rebuild()
        if not dirty then return active end
        local vertices,polygons={},{}
        for x=0,size.X-1 do
            for y=0,size.Y-1 do
                for z=0,size.Z-1 do
                    if not exists(x,y,z) then continue end
                    local cell=V(x,y,z)
                    for _,face in faces do
                        local d=face[1]
                        if exists(x+d.X,y+d.Y,z+d.Z) then continue end
                        local base=#vertices
                        for _,corner in face[2] do
                            table.insert(vertices,origin+(cell+corner)*step)
                        end
                        table.insert(polygons,{base,base+1,base+2,base+3})
                    end
                end
            end
        end
        local surface
        if #polygons>0 then
            surface=Mesh.FromPolygons(vertices,polygons):ToPart()
            surface.Name="VoxelSurface"
            surface.Material=material or Enum.Material.Rock
            surface.Anchored,surface.CanCollide=true,false
            if queryCells or material == Enum.Material.Water then surface.CanQuery = false end
        end
        local collision=Instance.new("Model")
        collision.Name="VoxelColliders"
        for x=0,size.X-1 do
            for z=0,size.Z-1 do
                local first
                for y=0,size.Y do
                    if exists(x,y,z) then
                        first=first or y
                    elseif first~=nil then
                        local box=Instance.new("Part",collision)
                        box.Size=V(1,y-first,1)*step
                        box.CFrame=C(origin+V(x+.5,(first+y)*.5,z+.5)*step)
                        box.Anchored,box.Transparency,box.CastShadow,box.CanQuery=true,1,false,false
                        box.Material=material or Enum.Material.Rock
                        box.CanQuery = queryCells == true or material == Enum.Material.Water
                        box.CanCollide = material ~= Enum.Material.Water
                        first=nil
                    end
                end
            end
        end
        if active then active:Destroy() end
        if colliderRoot then colliderRoot:Destroy() end
        active,colliderRoot=surface,collision
        if surface then surface.Parent=parent end
        collision.Parent=parent
        dirty=false
        return active
    end
    return chunk
end

return field
