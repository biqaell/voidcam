-- Inline Expanded Terrain, VXFG v2. Layout reference:
-- https://github.com/Intelfy-Co/rbx-headless/blob/main/src/voxelgrid.rs
return function(entries, materialNames, accept)
    local active = 0
    for key, data in entries do
        local level, x, y, z = string.match(key, "^L(%d+);(-?%d+),(-?%d+),(-?%d+);N4$")
        assert(level and tonumber(level) >= 3, "Unsupported Expanded Terrain entry key")
        if tonumber(level) > 3 then continue end -- Coarser copies of the same terrain.
        local cx, cy, cz = tonumber(x), tonumber(y), tonumber(z)
        assert(math.max(math.abs(cx), math.abs(cy), math.abs(cz)) <= 16384, "Expanded Terrain chunk is out of range")
        assert(string.sub(data,1,6) == "VXFG"..string.char(2,0), "Unsupported Expanded Terrain version")
        local at = 14
        local function bytes(count)
            assert(at+count-1 <= #data, "Truncated Expanded Terrain payload")
            local start = at
            at += count
            return start
        end
        local function byte()
            return string.byte(data,bytes(1))
        end
        local names = {}
        local nameCount = byte()
        for i = 0, nameCount-1 do
            local len = byte()
            local first = bytes(len)
            names[i] = string.sub(data,first,first+len-1)
        end
        local nodes = {}
        while at <= #data do
            local nodeLevel, nx, ny, nz, count = string.byte(data, bytes(5), at-1)
            local channels = {}
            for _ = 1, count do
                local kind, index, format, bricks = string.byte(data, bytes(4), at-1)
                local width = math.floor(format/8)
                local first, indices
                if format == 1 and bricks == 0 then
                    bricks = 1
                    first = bytes(8)
                else
                    assert(format%8 == 0 and width >= 1 and width <= 8 and bricks > 0, "Unknown Expanded Terrain encoding")
                    first = bytes(8*bricks)
                    indices = bytes(64*width)
                end
                if kind == 0 then
                    assert(nodeLevel == 3 and index%4 == 0, "Invalid Expanded Terrain node channel")
                    local name = names[index/4]
                    assert(name and not channels[name], "Unknown or duplicate Expanded Terrain channel")
                    channels[name] = {first, indices, width, bricks}
                else
                    assert(kind == 2, "Unsupported Expanded Terrain channel kind")
                end
            end
            if not next(channels) then continue end
            assert(nx < 8 and ny < 8 and nz < 8, "Expanded Terrain node outside its chunk")
            local node = (nx*8+ny)*8+nz
            assert(not nodes[node], "Duplicate Expanded Terrain node")
            nodes[node] = true
            local function brick(channel, place)
                if not channel then return nil end
                local first, indices, width, countBricks = table.unpack(channel,1,4)
                if not indices then return first end
                local bit = place*width
                local i = indices+math.floor(bit/8)
                local word = string.byte(data,i)
                if bit%8+width > 8 then word += 256*string.byte(data,i+1) end
                local slot = bit32.extract(word,bit%8,width)
                assert(slot < countBricks, "Missing Expanded Terrain brick")
                return first+slot*8
            end
            local baseX, baseY, baseZ = cx*128+nx*16, cy*128+ny*16, cz*128+nz*16
            for place = 0, 511 do
                local mat = brick(channels.SolidMaterial,place)
                local solid = brick(channels.SolidOccupancy,place)
                local water = brick(channels.LiquidOccupancy,place)
                for cell = 0, 7 do
                    local slot = if mat then string.byte(data,mat+cell) else 0
                    local liquid = if water then string.byte(data,water+cell) else 0
                    if slot == 0 and liquid == 0 then continue end
                    local amount
                    if slot == 0 then
                        slot = 1
                        amount = if liquid == 255 then 1 else liquid/256
                    else
                        amount = ((if solid then string.byte(data,solid+cell) else 0)+1)/256
                    end
                    local name = materialNames[slot+1]
                    assert(name, "Custom Expanded Terrain material slots are unsupported")
                    active += 1
                    assert(active <= 131072, "Expanded Terrain exceeds the occupied voxel budget")
                    accept(
                        baseX+2*math.floor(place/8)%16+math.floor(cell/4),
                        baseY+2*math.floor(place/64)+math.floor(cell/2)%2,
                        baseZ+2*(place%8)+cell%2,
                        Enum.Material[name], amount
                    )
                end
            end
        end
    end
end
