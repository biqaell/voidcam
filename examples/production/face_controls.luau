-- Map named acting controls to the imported glTF channel order.
-- Speaker and expression layers can overlap without resetting each other's channels.
return function(part, channels)
    local count = assert(part:GetAttribute("MorphCount"), "MeshPart has no shape keys")
    for name,index in channels do
        assert(type(name)=="string" and type(index)=="number"
            and index%1==0 and index>=1 and index<=count,"Invalid face channel")
    end
    return function(speech, expression)
        local weights = table.create(count,0)
        for _, layer in {speech, expression} do
            for name, value in layer do
                local index = assert(channels[name], "Unknown face control "..name)
                assert(type(value)=="number" and value==value,"Invalid face weight")
                weights[index] += value
            end
        end
        for index,value in weights do
            part:SetAttribute("Morph"..index,math.clamp(value,0,1))
        end
    end
end
