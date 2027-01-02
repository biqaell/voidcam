-- Editable Terrain at Roblox's four-stud resolution with a block surface preview.
return function(field, decodeExpanded)
    local V = Vector3.new
    local CHUNK, RESOLUTION = 8, 4
    local SPAN = CHUNK * RESOLUTION
    local CELL = V(1, 1, 1)
    local AIR = Enum.Material.Air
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

    local function solid(material, amount)
        return material ~= AIR and amount >= .5
    end

    local function setCell(world, x, y, z, material, amount, changed)
        local id = key(x, y, z)
        local old = world.cells[id]
        if amount == 0 or material == AIR then
            material, amount = AIR, 0
            world.cells[id] = nil
        else
            world.cells[id] = {material, amount}
        end
        local oldShown = old and solid(old[1], old[2]) or false
        local newShown = solid(material, amount)
        if oldShown == newShown and (not oldShown or old[1] == material) then return end
        local cx, cy, cz = math.floor(x/CHUNK), math.floor(y/CHUNK), math.floor(z/CHUNK)
        local at = key(cx, cy, cz)
        local pools = world.chunks[at]
        if not pools then
            pools = {}
            world.chunks[at] = pools
        end
        local cell = V(x-cx*CHUNK, y-cy*CHUNK, z-cz*CHUNK)
        if oldShown then
            local chunk = pools[old[1].Name]
            chunk.fill(cell, cell+CELL, false)
            changed[chunk] = true
        end
        if newShown then
            local chunk = pools[material.Name]
            if not chunk then
                chunk = field.new(world.holder, V(cx, cy, cz)*SPAN, RESOLUTION, V(CHUNK, CHUNK, CHUNK), material, true)
                pools[material.Name] = chunk
            end
            chunk.fill(cell, cell+CELL, true)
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

    function methods:ReadVoxels(region, resolution)
        local start, finish = regionBounds(region, resolution)
        local world = state[self]
        local materials, occupancy = {}, {}
        for x = start.X, finish.X-1 do
            local materialPlane, amountPlane = {}, {}
            table.insert(materials, materialPlane)
            table.insert(occupancy, amountPlane)
            for y = start.Y, finish.Y-1 do
                local materialRow, amountRow = {}, {}
                table.insert(materialPlane, materialRow)
                table.insert(amountPlane, amountRow)
                for z = start.Z, finish.Z-1 do
                    local cell = world and world.cells[key(x, y, z)]
                    table.insert(materialRow, cell and cell[1] or AIR)
                    table.insert(amountRow, cell and cell[2] or 0)
                end
            end
        end
        return materials, occupancy
    end

    function methods:WriteVoxels(region, resolution, materials, occupancy)
        local start, finish = regionBounds(region, resolution)
        local size = finish - start
        local function array(values, length)
            assert(type(values) == "table" and #values == length, "Voxel array size must match the region")
        end
        array(materials, size.X)
        array(occupancy, size.X)
        -- Validate the entire input first. A bad row cannot partially edit the scene.
        for x = 1, size.X do
            array(materials[x], size.Y)
            array(occupancy[x], size.Y)
            for y = 1, size.Y do
                local materialRow, amountRow = materials[x][y], occupancy[x][y]
                array(materialRow, size.Z)
                array(amountRow, size.Z)
                for z = 1, size.Z do
                    checkMaterial(materialRow[z])
                    local amount = amountRow[z]
                    assert(type(amount) == "number" and amount >= 0 and amount <= 1, "Expected occupancy from 0 to 1")
                end
            end
        end
        local world, changed = storage(self), {}
        for x = 1, size.X do
            for y = 1, size.Y do
                for z = 1, size.Z do
                    setCell(world, start.X+x-1, start.Y+y-1, start.Z+z-1, materials[x][y][z], occupancy[x][y][z], changed)
                end
            end
        end
        rebuild(changed)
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

    local legacyMaterials = {
        "Air", "Water", "Grass", "Slate", "Concrete", "Brick", "Sand", "WoodPlanks", "Rock",
        "Glacier", "Snow", "Sandstone", "Mud", "Basalt", "Ground", "CrackedLava", "Asphalt",
        "Cobblestone", "Ice", "LeafyGrass", "Salt", "Limestone", "Pavement",
    }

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
                local name = legacyMaterials[flag%64+1]
                assert(name, "Unknown SmoothGrid material")
                local amount = if bit32.btest(flag,64) then (byte()+1)/256 else 1
                local extra = 0
                if bit32.btest(flag,128) then
                    extra = byte()
                    if extra == 0 then byte() end -- Additional liquid occupancy in a solid cell.
                end
                local stop = index+extra+1
                assert(stop <= 32768, "SmoothGrid run crosses a chunk boundary")
                if name ~= "Air" then
                    active += extra+1
                    assert(active <= 131072, "SmoothGrid exceeds the occupied voxel budget")
                    table.insert(runs, {cx,cy,cz,index,stop,Enum.Material[name],amount})
                end
                index = stop
            end
        end
        local world, changed = storage(terrain), {}
        for _, run in runs do
            local x,y,z,first,stop,material,amount = table.unpack(run)
            for i = first, stop-1 do
                setCell(world, x*32+i%32, y*32+math.floor(i/1024), z*32+math.floor(i/32)%32, material, amount, changed)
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
        decodeExpanded(data, legacyMaterials, function(...)
            table.insert(cells, {...})
        end)
        local world, changed = storage(terrain), {}
        for _, cell in cells do
            setCell(world, cell[1], cell[2], cell[3], cell[4], cell[5], changed)
        end
        rebuild(changed)
    end

    return methods, loadGrid
end
