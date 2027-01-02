-- Editable Terrain at Roblox's four-stud resolution with a block surface preview.
return function(field, decodeExpanded)
    local V = Vector3.new
    local CHUNK, RESOLUTION = 8, 4
    local SPAN = CHUNK * RESOLUTION
    local CELL = V(1, 1, 1)
    local AIR, WATER = Enum.Material.Air, Enum.Material.Water
    local materials = {
        "Air", "Water", "Grass", "Slate", "Concrete", "Brick", "Sand", "WoodPlanks", "Rock",
        "Glacier", "Snow", "Sandstone", "Mud", "Basalt", "Ground", "CrackedLava", "Asphalt",
        "Cobblestone", "Ice", "LeafyGrass", "Salt", "Limestone", "Pavement",
    }
    local slots = {}
    for i, name in materials do slots[name] = i-1 end
    local EMPTY = table.freeze({AIR,0,0})
    local state = setmetatable({}, {__mode="k"})
    local methods = {}

    local function storage(terrain)
        local world = state[terrain]
        if not world then
            local holder = Instance.new("Model", terrain)
            holder.Name = "VoidcamTerrain"
            world = {holder=holder, chunks={}, cells={}}
            state[terrain] = world
        end
        return world
    end

    local function key(x, y, z)
        return ("%d,%d,%d"):format(x, y, z)
    end

    local function bounds(low, high, resolution)
        local start = V(math.floor(low.X/resolution), math.floor(low.Y/resolution), math.floor(low.Z/resolution))
        local finish = V(math.ceil(high.X/resolution), math.ceil(high.Y/resolution), math.ceil(high.Z/resolution))
        local size = finish - start
        assert(size.X*size.Y*size.Z <= 32768 and start.Magnitude < 100000 and finish.Magnitude < 100000,
            "Terrain operation exceeds the voxel budget")
        return start, finish
    end

    local function checkMaterial(material)
        assert(typeof(material) == "EnumItem" and material.EnumType == Enum.Material, "Expected Terrain material")
    end

    local function shown(cell)
        if cell[1] ~= AIR and cell[2] >= .5 then return cell[1] end
        if cell[3] >= .5 then return WATER end
        return AIR
    end

    local function setCell(world, x, y, z, material, amount, changed, liquid)
        local id = key(x, y, z)
        local old = world.cells[id] or EMPTY
        liquid = liquid or 0
        if material == WATER then
            material, amount, liquid = AIR, 0, amount
        elseif material == AIR then
            amount = 0
        elseif amount == 1 then
            liquid = 0
        end
        local cell = {material, amount, liquid}
        world.cells[id] = if material == AIR and liquid == 0 then nil else cell
        local oldSurface, newSurface = shown(old), shown(cell)
        if oldSurface == newSurface then return end
        local cx, cy, cz = math.floor(x/CHUNK), math.floor(y/CHUNK), math.floor(z/CHUNK)
        local at = key(cx, cy, cz)
        local pools = world.chunks[at]
        if not pools then
            pools = {}
            world.chunks[at] = pools
        end
        local localCell = V(x-cx*CHUNK, y-cy*CHUNK, z-cz*CHUNK)
        if oldSurface ~= AIR then
            local chunk = pools[oldSurface.Name]
            chunk.fill(localCell, localCell+CELL, false)
            changed[chunk] = true
        end
        if newSurface ~= AIR then
            local chunk = pools[newSurface.Name]
            if not chunk then
                chunk = field.new(world.holder, V(cx, cy, cz)*SPAN, RESOLUTION, V(CHUNK, CHUNK, CHUNK), newSurface, true)
                pools[newSurface.Name] = chunk
            end
            chunk.fill(localCell, localCell+CELL, true)
            changed[chunk] = true
        end
    end

    local function rebuild(changed)
        for chunk in changed do chunk.rebuild() end
    end

    local function filled(terrain, low, high, material, contains)
        checkMaterial(material)
        local start, finish = bounds(low, high, RESOLUTION)
        local world, changed = storage(terrain), {}
        for x = start.X, finish.X-1 do
            for y = start.Y, finish.Y-1 do
                for z = start.Z, finish.Z-1 do
                    if contains(V(x+.5,y+.5,z+.5)*RESOLUTION) then
                        setCell(world, x, y, z, material, 1, changed)
                    end
                end
            end
        end
        rebuild(changed)
    end

    local function regionBounds(region, resolution)
        assert(resolution == RESOLUTION, "Terrain resolution must be 4 studs")
        assert(typeof(region) == "Region3", "Expected Region3")
        local half = region.Size*.5
        local low, high = region.CFrame.Position-half, region.CFrame.Position+half
        for _, point in {low, high} do
            assert(point.X%4 == 0 and point.Y%4 == 0 and point.Z%4 == 0, "Expand the Region3 to the 4-stud grid first")
        end
        local start, finish = bounds(low, high, resolution)
        assert(start.X < finish.X and start.Y < finish.Y and start.Z < finish.Z, "Expected a non-empty Terrain region")
        return start, finish
    end

    local function samples(world, start, finish, sample)
        local values = {}
        for x = start.X, finish.X-1 do
            local plane = {}
            table.insert(values, plane)
            for y = start.Y, finish.Y-1 do
                local row = {}
                table.insert(plane, row)
                for z = start.Z, finish.Z-1 do
                    local cell = world and world.cells[key(x,y,z)] or EMPTY
                    table.insert(row, sample(cell))
                end
            end
        end
        return values
    end

    local function legacyMaterial(cell)
        if cell[2] > 0 then return cell[1] end
        return if cell[3] > 0 then WATER else AIR
    end

    local function legacyOccupancy(cell)
        return if cell[2] > 0 then cell[2] else cell[3]
    end

    function methods:ReadVoxels(region, resolution)
        local start, finish = regionBounds(region, resolution)
        local world = state[self]
        return samples(world,start,finish,legacyMaterial), samples(world,start,finish,legacyOccupancy)
    end

    local function array(values, length)
        assert(type(values) == "table" and #values == length, "Voxel array size must match the region")
    end

    local function checkAmount(value)
        assert(type(value) == "number" and value >= 0 and value <= 1, "Expected occupancy from 0 to 1")
    end

    local function checkSolid(value)
        checkMaterial(value)
        assert(value ~= WATER, "Write water using LiquidOccupancy")
    end

    local function checkSlot(value)
        assert(type(value) == "number" and value ~= 1 and materials[value+1], "Expected a configured solid material slot")
    end

    local function validate(values, size, check)
        array(values, size.X)
        for x = 1, size.X do
            array(values[x], size.Y)
            for y = 1, size.Y do
                local row = values[x][y]
                array(row, size.Z)
                for z = 1, size.Z do check(row[z]) end
            end
        end
    end

    local function write(terrain, start, finish, material, amount, liquid, index)
        local world, changed = storage(terrain), {}
        local size = finish - start
        for x = 1, size.X do
            for y = 1, size.Y do
                for z = 1, size.Z do
                    local wx,wy,wz = start.X+x-1, start.Y+y-1, start.Z+z-1
                    local old = world.cells[key(wx,wy,wz)] or EMPTY
                    local kind = if material then material[x][y][z] else old[1]
                    if index then kind = Enum.Material[materials[index[x][y][z]+1]] end
                    local solid = if amount then amount[x][y][z] else old[2]
                    local water = if liquid then liquid[x][y][z] elseif liquid == false then 0 else old[3]
                    setCell(world,wx,wy,wz,kind,solid,changed,water)
                end
            end
        end
        rebuild(changed)
    end

    function methods:WriteVoxels(region, resolution, material, occupancy)
        local start, finish = regionBounds(region, resolution)
        local size = finish - start
        validate(material,size,checkMaterial)
        validate(occupancy,size,checkAmount)
        write(self,start,finish,material,occupancy,false,nil)
    end

    local readers = {
        SolidMaterial=function(cell) return cell[1] end,
        SolidOccupancy=function(cell) return cell[2] end,
        LiquidOccupancy=function(cell) return cell[3] end,
        SolidMaterialIndex=function(cell) return slots[cell[1].Name] or 0 end,
    }

    function methods:ReadVoxelChannels(region,resolution,channelIds)
        local start, finish = regionBounds(region,resolution)
        assert(type(channelIds) == "table", "Expected an array of Terrain channel names")
        local result = {Size=finish-start}
        for _, id in channelIds do
            local reader = readers[id]
            assert(reader, "Unsupported Terrain channel")
            result[id] = samples(state[self],start,finish,reader)
        end
        return result
    end

    function methods:WriteVoxelChannels(region,resolution,channels)
        local start, finish = regionBounds(region,resolution)
        assert(type(channels) == "table", "Expected Terrain channel arrays")
        assert(not (channels.SolidMaterial and channels.SolidMaterialIndex), "Specify one solid material channel")
        local size = finish-start
        for id, checker in {
            SolidMaterial=checkSolid, SolidMaterialIndex=checkSlot,
            SolidOccupancy=checkAmount, LiquidOccupancy=checkAmount,
        } do
            if channels[id] ~= nil then validate(channels[id],size,checker) end
        end
        for id in channels do assert(id == "Size" or readers[id], "Unsupported Terrain channel") end
        write(self,start,finish,channels.SolidMaterial,channels.SolidOccupancy,channels.LiquidOccupancy,channels.SolidMaterialIndex)
    end

    function methods:FillRegion(region,resolution,material)
        local start,finish = regionBounds(region,resolution)
        checkMaterial(material)
        filled(self,start*resolution,finish*resolution,material,function() return true end)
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

    -- Layout verified against a Studio place. X is the fastest-varying voxel axis.
    local function importGrid(terrain, data)
        assert(string.sub(data, 1, 2) == string.char(1, 5), "Unsupported legacy SmoothGrid version or chunk size")
        local at, cx, cy, cz, active = 3, 0, 0, 0, 0
        local seen, runs = {}, {}
        local function byte()
            local value = string.byte(data, at)
            assert(value, "Truncated SmoothGrid run")
            at += 1
            return value
        end
        while at <= #data do
            assert(at+11 <= #data, "Truncated SmoothGrid chunk offset")
            local function delta(axis)
                local p = at+axis
                local value = string.byte(data,p)*16777216 + string.byte(data,p+3)*65536
                    + string.byte(data,p+6)*256 + string.byte(data,p+9)
                return if value >= 2147483648 then value-4294967296 else value
            end
            cx, cy, cz = cx+delta(0), cy+delta(1), cz+delta(2)
            at += 12
            local id = key(cx,cy,cz)
            assert(not seen[id] and math.max(math.abs(cx),math.abs(cy),math.abs(cz)) < 65536, "Invalid SmoothGrid chunk")
            seen[id] = true
            local index = 0
            while index < 32768 do
                local flag = byte()
                local name = materials[flag%64+1]
                assert(name, "Unknown SmoothGrid material")
                local amount = if bit32.btest(flag,64) then (byte()+1)/256 else 1
                local extra, liquid = 0, 0
                if bit32.btest(flag,128) then
                    extra = byte()
                    if extra == 0 then liquid = (byte()+1)/256 end
                end
                local stop = index+extra+1
                assert(stop <= 32768, "SmoothGrid run crosses a chunk boundary")
                if name ~= "Air" or liquid > 0 then
                    active += extra+1
                    assert(active <= 131072, "SmoothGrid exceeds the occupied voxel budget")
                    table.insert(runs, {cx,cy,cz,index,stop,Enum.Material[name],amount,liquid})
                end
                index = stop
            end
        end
        local world, changed = storage(terrain), {}
        for _, run in runs do
            local x,y,z,first,stop,material,amount,liquid = table.unpack(run)
            for i = first, stop-1 do
                setCell(world, x*32+i%32, y*32+math.floor(i/1024), z*32+math.floor(i/32)%32, material, amount, changed, liquid)
            end
        end
        rebuild(changed)
    end
    local function loadGrid(terrain, data)
        if type(data) == "string" then
            importGrid(terrain, data)
            return
        end
        local cells = {}
        decodeExpanded(data, materials, function(...)
            table.insert(cells, {...})
        end)
        local world, changed = storage(terrain), {}
        for _, cell in cells do
            setCell(world, cell[1], cell[2], cell[3], cell[4], cell[5], changed, cell[6])
        end
        rebuild(changed)
    end

    return methods, loadGrid
end
