-- A finite local subset of the Terrain API for authored scenes.
return function(field)
    local V = Vector3.new
    local CHUNK, RESOLUTION = 8, 4
    local SPAN = CHUNK*RESOLUTION
    local state = setmetatable({}, {__mode="k"})
    local methods = {}

    local function storage(terrain)
        local world=state[terrain]
        if not world then
            local holder=Instance.new("Model",terrain)
            holder.Name="VoidcamTerrain"
            world={holder=holder,chunks={}}
            state[terrain]=world
        end
        return world
    end

    local function filled(terrain,low,high,material,contains)
        assert(typeof(material)=="EnumItem" and material.EnumType==Enum.Material,"Expected Terrain material")
        local start=V(math.floor(low.X/RESOLUTION),math.floor(low.Y/RESOLUTION),math.floor(low.Z/RESOLUTION))
        local finish=V(math.ceil(high.X/RESOLUTION),math.ceil(high.Y/RESOLUTION),math.ceil(high.Z/RESOLUTION))
        local bounds=finish-start
        assert(bounds.X*bounds.Y*bounds.Z<=32768 and start.Magnitude<100000 and finish.Magnitude<100000,
            "Terrain operation exceeds the voxel budget")
        local world=storage(terrain)
        local materialName=material.Name
        local changed={}
        for x=start.X,finish.X-1 do
            for y=start.Y,finish.Y-1 do
                for z=start.Z,finish.Z-1 do
                    if not contains(V(x+.5,y+.5,z+.5)*RESOLUTION) then continue end
                    local cx,cy,cz=math.floor(x/CHUNK),math.floor(y/CHUNK),math.floor(z/CHUNK)
                    local key=("%d,%d,%d"):format(cx,cy,cz)
                    local pools=world.chunks[key]
                    if not pools then
                        if material==Enum.Material.Air then continue end
                        pools={}
                        world.chunks[key]=pools
                    end
                    local cell=V(x-cx*CHUNK,y-cy*CHUNK,z-cz*CHUNK)
                    for kind,chunk in pools do
                        if kind~=materialName then
                            chunk.fill(cell,cell+V(1,1,1),false)
                            changed[chunk]=true
                        end
                    end
                    if material~=Enum.Material.Air then
                        local chunk=pools[materialName]
                        if not chunk then
                            chunk=field.new(world.holder,V(cx,cy,cz)*SPAN,RESOLUTION,V(CHUNK,CHUNK,CHUNK),material)
                            pools[materialName]=chunk
                        end
                        chunk.fill(cell,cell+V(1,1,1),true)
                        changed[chunk]=true
                    end
                end
            end
        end
        for chunk in changed do chunk.rebuild() end
    end

    function methods:FillBlock(frame,size,material)
        assert(size.X>0 and size.Y>0 and size.Z>0,"Expected positive Terrain block dimensions")
        local half=size*.5
        local x,y,z=frame.RightVector,frame.UpVector,-frame.LookVector
        local function extent(component)
            return math.abs(x[component])*half.X+math.abs(y[component])*half.Y+math.abs(z[component])*half.Z
        end
        local radius=V(extent("X"),extent("Y"),extent("Z"))
        filled(self,frame.Position-radius,frame.Position+radius,material,function(p)
            local q=frame:PointToObjectSpace(p)
            return math.abs(q.X)<half.X and math.abs(q.Y)<half.Y and math.abs(q.Z)<half.Z
        end)
    end

    function methods:FillBall(center,radius,material)
        assert(radius>0 and radius<10000,"Expected positive Terrain radius")
        local span=V(radius,radius,radius)
        filled(self,center-span,center+span,material,function(p)
            return (p-center).Magnitude<radius
        end)
    end

    function methods:Clear()
        local world=state[self]
        if world then world.holder:Destroy() end
        state[self]=nil
    end

    return methods
end
