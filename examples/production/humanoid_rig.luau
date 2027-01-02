-- Fit a compact biped skeleton to a centred Y-up T-pose.
-- Supply measured landmarks to override the bounding-box estimates.
local V,C = Vector3.new,CFrame.new
return function(mesh, landmarks)
    local low,high=mesh:Bounds()
    local h,w=high.Y-low.Y,high.X-low.X
    assert(h>.01 and w>=h*.7,"Expected an upright biped in a T-pose")
    local centre=(low+high)*.5
    local given=landmarks or {}
    local function point(name,x,y,z)
        return given[name] or V(centre.X+w*x,low.Y+h*y,centre.Z+h*(z or 0))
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
        local shoulder=point(side.."Shoulder",sign*.13,.76)
        local elbow=point(side.."Elbow",sign*.29,.76)
        local wrist=point(side.."Wrist",sign*.44,.76)
        link(side.."UpperArm","Chest",shoulder,elbow)
        link(side.."Forearm",side.."UpperArm",elbow,wrist)
        link(side.."Hand",side.."Forearm",wrist,point(side.."Fingers",sign*.495,.76))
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
