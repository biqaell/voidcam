-- Fit a compact biped skeleton to an upright Y-up T-pose or open A-pose.
-- Supply measured landmarks to override the bounding-box estimates.
local V,C = Vector3.new,CFrame.new
return function(mesh, landmarks)
    local low,high=mesh:Bounds()
    local h,w=high.Y-low.Y,high.X-low.X
    assert(h>.01 and w>.01,"Expected a non-empty upright biped")
    local centre=(low+high)*.5
    local given=landmarks or {}
    local function point(name,x,y,z)
        return given[name] or V(centre.X+w*x,low.Y+h*y,centre.Z+h*(z or 0))
    end
    local tipSamples={Left={},Right={}}
    local needsTips=not(given.LeftFingers and given.RightFingers)
    if needsTips then
        assert(w>=h*.42,"Fitting needs an open rest pose or both hand-tip landmarks")
        for _,index in mesh:Points() do
            local pos=mesh:Point(index)
            local side=if pos.X>centre.X then "Left" else "Right"
            if math.abs(pos.X-centre.X)>=w*.465 then
                table.insert(tipSamples[side],pos)
            end
        end
    end
    local function tip(side)
        if given[side.."Fingers"] then return given[side.."Fingers"] end
        local samples=tipSamples[side]
        local sum=V(0,0,0)
        for _,pos in samples do sum+=pos end
        assert(#samples>0,"Missing hand tip: "..side)
        local average=sum/#samples
        assert(average.Y>=low.Y+h*.35 and average.Y<=low.Y+h*.91,
            "Hands must be clear of the legs and head or use manual landmarks")
        return average
    end
    local bones,spans,starts,byName={},{},{},{}
    local function link(name,parent,a,b)
        assert((b-a).Magnitude>.001,"Collapsed bone: "..name)
        local bone=Instance.new("Bone")
        bone.Name,bone.Parent=name,byName[parent]
        bone.CFrame=C(a-(starts[parent] or V(0,0,0)))
        table.insert(bones,bone)
        table.insert(spans,{a,b})
        starts[name],byName[name]=a,bone
    end
    local pelvis=point("Pelvis",0,.49)
    local chest=point("Chest",0,.7)
    local neck=point("Neck",0,.83)
    link("Pelvis","",pelvis,chest)
    link("Chest","Pelvis",chest,neck)
    link("Head","Chest",neck,point("Crown",0,.98))
    for _,side in {"Left","Right"} do
        local sign=if side=="Left" then 1 else -1
        local shoulder=given[side.."Shoulder"] or V(centre.X+sign*math.max(w*.13,h*.105),low.Y+h*.76,centre.Z)
        local fingers=tip(side)
        local elbow=given[side.."Elbow"] or shoulder:Lerp(fingers,.44)
        local wrist=given[side.."Wrist"] or shoulder:Lerp(fingers,.85)
        link(side.."UpperArm","Chest",shoulder,elbow)
        link(side.."Forearm",side.."UpperArm",elbow,wrist)
        link(side.."Hand",side.."Forearm",wrist,fingers)
        local hip=point(side.."Hip",sign*.068,.49)
        local knee=point(side.."Knee",sign*.07,.25)
        local ankle=point(side.."Ankle",sign*.071,.052)
        link(side.."Thigh","Pelvis",hip,knee)
        link(side.."Shin",side.."Thigh",knee,ankle)
        link(side.."Foot",side.."Shin",ankle,point(side.."Toe",sign*.071,.025,-.075))
    end
    local src=mesh:Clone()
    src:WeightsByDistance(nil,spans,7)
    return src:ToPart(bones),byName
end
