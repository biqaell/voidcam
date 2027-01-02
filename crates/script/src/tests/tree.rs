use super::*;

#[test]
fn identity_and_tree() {
    pass(
        r#"
        local m = Instance.new("Model", workspace)
        local p = Instance.new("Part")
        p.Name = "Leg"
        p.Parent = m
        assert(typeof(p) == "Instance" and p.ClassName == "Part" and tostring(p) == "Leg")
        assert(m.Leg == p and m:FindFirstChild("Leg") == p and workspace:FindFirstChild("Leg") == nil)
        assert(workspace:FindFirstChild("Leg", true) == p and ({ [p] = 1 })[m.Leg] == 1)
        collectgarbage("count")
        assert(p:IsA("BasePart") and p:IsA("Instance") and not p:IsA("Model"))
        assert(m:FindFirstChildOfClass("Part") == p and m:FindFirstChildWhichIsA("BasePart") == p)
        assert(p:FindFirstAncestor("Model") == m and p:FindFirstAncestorOfClass("Workspace") == workspace)
        assert(p:FindFirstAncestorWhichIsA("PVInstance") == m)
        assert(p:IsDescendantOf(workspace) and workspace:IsAncestorOf(p) and p:GetFullName() == "Workspace.Model.Leg")
        assert(#workspace:GetDescendants() == 4 and #m:GetChildren() == 1)
        assert(workspace.Terrain:IsA("Terrain"))
        assert(game.Workspace == workspace and game:GetService("Workspace") == workspace and game.Lighting:IsA("Lighting"))
        assert(workspace.CurrentCamera.ClassName == "Camera" and workspace.CurrentCamera.FieldOfView == 70)
        assert(workspace.CurrentCamera.ViewportSize == Vector2.new(1280, 720))
        local ok, e = pcall(function() m.Parent = p end)
        assert(not ok, "cycle")
        assert(not pcall(function() workspace.Parent = nil end) and not pcall(function() workspace:Destroy() end))
        local ok, e = pcall(function() return p.Tangan end)
        assert(not ok and string.find(e, "'Tangan' is not a property", 1, true), e)
        assert(not pcall(Instance.new, "Workspace") and not pcall(Instance.new, "BasePart"))
        local ok, e = pcall(function() p.Destroy() end)
        assert(not ok and string.find(e, "with a colon", 1, true), e)
        m:ClearAllChildren()
        assert(#m:GetChildren() == 0 and p.Parent == nil)
        "#,
    );
}

#[test]
fn defaults_and_validation() {
    pass(
        r#"
        local p = Instance.new("Part")
        assert(p.Size == Vector3.new(4, 1.2, 2) and p.Transparency == 0 and p.Anchored == false)
        assert(p.Material == Enum.Material.Plastic and p.Shape == Enum.PartType.Block and p.CastShadow == true)
        assert(p.Color == Color3.fromRGB(163, 162, 165) and p.BrickColor.Name == "Medium stone grey")
        p.BrickColor = BrickColor.new("Bright red")
        assert(p.Color == Color3.fromRGB(196, 40, 28))
        p.Roughness, p.Emissive, p.EmissiveStrength = 0.2, Color3.new(1, 0, 0), 5
        assert(p.Roughness == 0.2 and p.Metalness == nil)
        p.Roughness = nil
        assert(p.Roughness == nil)
        local e = Instance.new("ParticleEmitter")
        assert(e.Rate == 20 and e.Lifetime == NumberRange.new(5, 10) and e.Size.Keypoints[1].Value == 1)
        local function fails(f, text)
            local ok, m = pcall(f)
            assert(not ok and string.find(m, text, 1, true), tostring(m))
        end
        fails(function() p.Transparency = "x" end, "Part.Transparency: needs number, got string")
        fails(function() p.Anchored = 1 end, "needs boolean")
        fails(function() p.ClassName = "x" end, "read-only")
        fails(function() p.Transparensi = 1 end, "Did you mean 'Transparency'")
        fails(function() p.Touched = 1 end, "signal")
        fails(function() p.CustomPhysicalProperties = nil end, "follow Material")
        p:ApplyImpulse(Vector3.yAxis * p.Mass * 3)
        assert((p.Velocity - Vector3.new(0, 3, 0)).Magnitude < 1e-4 and p.Velocity == p.AssemblyLinearVelocity)
        fails(function() Instance.new("Decal").Texture = "not/there.png" end, "not found")
        fails(function() Instance.new("Decal").Texture = "../../secret.png" end, "outside the project folder")
        fails(function() game:GetService("TwenService") end, "'TweenService'")
        local l = Instance.new("TextLabel")
        l.Text = 5
        assert(l.Text == "5")
        local w = Instance.new("Motor6D")
        w.Part0 = p
        assert(w.Part0 == p and w.Part1 == nil)
        w.Part0 = nil
        assert(w.Part0 == nil)
        "#,
    );
}

#[test]
fn online_assets_warn_once() {
    let out = output(
        "local d = Instance.new('Decal') d.Texture = 'rbxassetid://1' d.Texture = 'rbxassetid://2' d.Texture = 'rbxassetid://1' assert(d.Texture == 'rbxassetid://1')",
    );
    assert_eq!(out.len(), 2);
}

#[test]
fn derived_properties() {
    pass(
        r#"
        local function near(a, b) return (a - b).Magnitude < 1e-3 end
        local p = Instance.new("Part")
        p.Orientation = Vector3.new(10, 20, 30)
        p.Position = Vector3.new(1, 2, 3)
        assert(near(p.Orientation, Vector3.new(10, 20, 30)) and p.CFrame.Position == Vector3.new(1, 2, 3))
        p.CFrame = CFrame.new(0, 5, 0) * CFrame.Angles(0, math.pi / 2, 0)
        assert(p.Position == Vector3.new(0, 5, 0) and near(p.Orientation, Vector3.new(0, 90, 0)))
        local a = Instance.new("Attachment", p)
        a.Position = Vector3.new(0, 0, -1)
        assert(near(a.WorldPosition, Vector3.new(-1, 5, 0)))
        a.WorldPosition = Vector3.new(2, 5, 0)
        assert(near(a.Position, Vector3.new(0, 0, 2)) and near(a.WorldAxis, -Vector3.zAxis))
        a.Axis = Vector3.yAxis
        assert(near(a.CFrame.RightVector, Vector3.yAxis))
        local b = Instance.new("Bone", p)
        local c = Instance.new("Bone", b)
        b.CFrame, b.Transform, c.CFrame = CFrame.new(0, 1, 0), CFrame.new(0, 1, 0), CFrame.new(0, 1, 0)
        assert(near(c.WorldPosition, Vector3.new(0, 8, 0)) and near(b.WorldPosition, Vector3.new(0, 6, 0)))
        assert(near(b.TransformedWorldCFrame.Position, Vector3.new(0, 7, 0)))
        local light = game:GetService("Lighting")
        light.ClockTime = 6.5
        assert(light.TimeOfDay == "06:30:00")
        light.TimeOfDay = "18:15:00"
        assert(light.ClockTime == 18.25 and light:GetMinutesAfterMidnight() == 1095)
        local gui = Instance.new("ScreenGui", game:GetService("StarterGui"))
        local f = Instance.new("Frame", gui)
        f.Size, f.Position, f.AnchorPoint = UDim2.new(0.5, 10, 0, 100), UDim2.fromScale(0.5, 0.5), Vector2.new(0.5, 0)
        assert(f.AbsoluteSize == Vector2.new(650, 100) and f.AbsolutePosition == Vector2.new(315, 360))
        local v, seen = workspace.CurrentCamera:WorldToViewportPoint(workspace.CurrentCamera.CFrame * Vector3.new(0, 0, -10))
        assert(seen and near(v, Vector3.new(640, 360, 10)))
        "#,
    );
}

#[test]
fn clone_remaps_references() {
    pass(
        r#"
        local m = Instance.new("Model")
        local a, b, outside = Instance.new("Part", m), Instance.new("Part", m), Instance.new("Part")
        a.Name, b.Name = "A", "B"
        local w = Instance.new("Motor6D", a)
        w.Part0, w.Part1, m.PrimaryPart = a, b, a
        local v = Instance.new("ObjectValue", a)
        v.Value = outside
        a:SetAttribute("x", 5)
        b.Archivable = false
        local c = m:Clone()
        assert(c.Parent == nil and c ~= m and c.PrimaryPart == c.A and c.A ~= a and c.A.Motor6D.Part0 == c.A)
        assert(c:FindFirstChild("B") == nil and c.A.Motor6D.Part1 == b and c.A.Value.Value == outside and c.A:GetAttribute("x") == 5)
        c.A.Size = Vector3.one
        assert(a.Size ~= Vector3.one and b:Clone() == nil)
        "#,
    );
}

#[test]
fn destroy_and_collect() {
    let mut s = pass(
        r#"
        local p = Instance.new("Part", workspace)
        local kid = Instance.new("Decal", p)
        local fired = 0
        p.Destroying:Connect(function() fired += 1 end)
        local link = p.Changed:Connect(print)
        p:Destroy()
        p:Destroy()
        assert(p.Parent == nil and kid.Parent == nil and not link.Connected)
        p.Transparency = 1 -- must not raise an error, as in Roblox
        assert(p.Transparency == 1)
        local ok, e = pcall(function() p.Parent = workspace end)
        assert(not ok and string.find(e, "destroyed", 1, true), e)
        task.wait()
        assert(fired == 1)
        for i = 1, 20 do
            local x = Instance.new("Part", workspace)
            game:GetService("Debris"):AddItem(x, 0.1)
        end
        task.wait(0.2)
        assert(#workspace:GetChildren() == 2 and workspace.Terrain.Parent == workspace)
        "#,
    );
    s.rt.lua.gc_collect().unwrap();
    s.rt.lua.gc_collect().unwrap();
    s.steps(1).unwrap();
    assert!(
        s.rt.state.dying.borrow().is_empty(),
        "the destroyed instance is still stored"
    );
}

#[test]
fn signals() {
    let out = output(
        r#"
        local p = Instance.new("Part")
        p.Changed:Connect(function(n) print("changed", n) end)
        p:GetPropertyChangedSignal("Position"):Connect(function() print("position") end)
        p.Transparency = 0.5
        p.Transparency = 0.5
        task.wait()
        p.Position = Vector3.one
        task.wait()
        local n = Instance.new("NumberValue")
        n.Changed:Once(function(v) print("value", v) end)
        n.Value = 3
        n.Value = 4
        task.wait()
        workspace.ChildAdded:Connect(function(c) print("child", c.Name) end)
        workspace.DescendantAdded:Connect(function(c) print("descendant", c.Name) end)
        Instance.new("Decal", p)
        p.Parent = workspace
        task.wait()
        p.AttributeChanged:Connect(function(n) print("attribute", n) end)
        p:GetAttributeChangedSignal("hp"):Connect(function() print("hp", p:GetAttribute("hp")) end)
        p:SetAttribute("hp", 5)
        p:SetAttribute("hp", 5)
        local c = p.ChildRemoved:Connect(function() print("must not happen") end)
        p.Decal.Parent = nil
        c:Disconnect()
        assert(not c.Connected)
        "#,
    );
    let want = [
        "changed Transparency",
        "changed CFrame",
        "position",
        "changed Position",
        "changed Orientation",
        "changed Rotation",
        "value 3",
        "changed Parent",
        "child Part",
        "descendant Part",
        "descendant Decal",
        "hp 5",
        "attribute hp",
    ];
    let mut sorted = (out.clone(), want.map(String::from).to_vec());
    sorted.0.sort();
    sorted.1.sort();
    assert_eq!(sorted.0, sorted.1, "{out:#?}");
}

#[test]
fn wait_and_bindables() {
    pass(
        r#"
        local e = Instance.new("BindableEvent")
        task.delay(0.5, function() e:Fire(1, nil, "x") end)
        local a, b, c = e.Event:Wait()
        assert(a == 1 and b == nil and c == "x" and math.abs(time() - 0.5) < 1e-6)
        local f = Instance.new("BindableFunction")
        f.OnInvoke = function(n) task.wait(0.1) return n * 2 end
        assert(f:Invoke(4) == 8)
        task.delay(0.2, function() Instance.new("Folder", workspace).Name = "Later" end)
        assert(workspace:WaitForChild("Later").Name == "Later" and workspace:WaitForChild("Nothing", 0.1) == nil)
        workspace:SetAttribute("done", true)
        "#,
    );
}

#[test]
fn attributes_and_tags() {
    pass(
        r#"
        local C = game:GetService("CollectionService")
        local p = Instance.new("Part")
        p:SetAttribute("c", CFrame.new(1, 2, 3))
        p:SetAttribute("s", "x")
        p:SetAttribute("s", nil)
        assert(p:GetAttribute("c") == CFrame.new(1, 2, 3) and p:GetAttribute("s") == nil)
        assert(next(p:GetAttributes()) == "c" and not pcall(p.SetAttribute, p, "t", {}))
        local entered, left = 0, 0
        C:GetInstanceAddedSignal("api"):Connect(function(x) assert(x == p) entered += 1 end)
        C:GetInstanceRemovedSignal("api"):Connect(function() left += 1 end)
        C:AddTag(p, "api")
        assert(p:HasTag("api") and #C:GetTagged("api") == 0)
        p.Parent = workspace
        assert(C:GetTagged("api")[1] == p)
        task.wait()
        assert(entered == 1)
        p:RemoveTag("api")
        task.wait()
        assert(left == 1 and #p:GetTags() == 0)
        "#,
    );
}

#[test]
fn pivots() {
    pass(
        r#"
        local function near(a, b) return (a - b).Magnitude < 1e-3 end
        local m = Instance.new("Model", workspace)
        local a, b = Instance.new("Part", m), Instance.new("Part", m)
        a.Size, b.Size = Vector3.new(2, 2, 2), Vector3.new(2, 2, 2)
        b.Position = Vector3.new(4, 0, 0)
        local c, size = m:GetBoundingBox()
        assert(near(c.Position, Vector3.new(2, 0, 0)) and near(size, Vector3.new(6, 2, 2)))
        m.PrimaryPart = a
        m:PivotTo(CFrame.new(0, 10, 0) * CFrame.Angles(0, math.pi / 2, 0))
        assert(near(a.Position, Vector3.new(0, 10, 0)) and near(b.Position, Vector3.new(0, 10, -4)))
        for _ = 1, 1000 do m:PivotTo(m:GetPivot() * CFrame.Angles(0, 0.01, 0)) end
        assert(math.abs((a.Position - b.Position).Magnitude - 4) < 1e-2)
        m:PivotTo(CFrame.new())
        m:ScaleTo(2)
        assert(near(b.Position, Vector3.new(8, 0, 0)) and near(a.Size, Vector3.new(4, 4, 4)) and m:GetScale() == 2)
        m:ScaleTo(1)
        assert(near(b.Position, Vector3.new(4, 0, 0)))
        a:PivotTo(CFrame.new(1, 1, 1))
        assert(a:GetPivot() == CFrame.new(1, 1, 1))
        local wheel = Instance.new("Part", a)
        wheel.Position = Vector3.new(1, 1, 3)
        a:PivotTo(CFrame.new(5, 5, 5))
        assert(near(wheel.Position, Vector3.new(5, 5, 7)))
        workspace.CurrentCamera:PivotTo(CFrame.new(0, 50, 0))
        assert(workspace.CurrentCamera.CFrame.Position == Vector3.new(0, 50, 0))
        assert(workspace.CurrentCamera:GetPivot() == CFrame.new(0, 50, 0))
        "#,
    );
}

#[test]
fn unsupported_values_are_not_silent() {
    let out = output(
        r#"
        local function fails(f, text)
            local ok, e = pcall(f)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails(function() return Instance.new("Sound").PlaybackLoudness end, "Timeline:Call")
        fails(function() return Instance.new("Part").AssemblyRootPart end, "is not computed")
        local model = Instance.new("Model")
        local h = Instance.new("Humanoid", model)
        assert(h.RootPart == nil)
        local root = Instance.new("Part", model)
        root.Name = "HumanoidRootPart"
        assert(h.RootPart == root)
        assert(game.Lighting.GlobalShadows == true and game.Lighting.ClockTime == 14)
        workspace.CurrentCamera.ProjectionType = Enum.ProjectionType.Perspective
        workspace.CurrentCamera.ProjectionType = Enum.ProjectionType.Orthographic
        Instance.new("Decal").Unlit = true
        "#,
    );
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("Camera.ProjectionType has no effect"));

    // From a file: only what differs from the defaults.
    let mut s = Stage::new();
    {
        let dom = &mut s.shared().dom;
        let ws = dom.service("Workspace");
        for name in ["", "BrickPart"] {
            let part = dom.create("Part");
            dom.set(part, "MaterialVariant", Value::String(name.into()));
            dom.set_parent(part, Some(ws)).unwrap();
        }
    }
    s.rt.run_dom_scripts().unwrap();
    let out = s.rt.take_output();
    assert!(
        out.len() == 1 && out[0].contains("MaterialVariant"),
        "{out:?}"
    );
}

#[test]
fn everyday_roblox_code() {
    let out = output(
        r#"
        local Players, RS = game:GetService("Players"), game:GetService("ReplicatedStorage")
        assert(Players.LocalPlayer == nil and #Players:GetPlayers() == 0 and RS:IsA("ReplicatedStorage"))
        game:GetService("ContentProvider"):PreloadAsync({ workspace })
        assert(game:GetService("SoundService").ClassName == "SoundService")
        for _, v in { Vector3.one, CFrame.new(), Color3.new(), UDim.new(), UDim2.new(), NumberRange.new(1), TweenInfo.new(), Random.new(), BrickColor.new("White"), Rect.new(0, 0, 1, 1), workspace.Changed, Enum.Material, Enum } do
            assert(typeof(v) ~= "userdata" and typeof(v) ~= "table" and typeof(v) ~= "vector", tostring(v))
        end
        local model = Instance.new("Model", workspace)
        local root, arm = Instance.new("Part", model), Instance.new("Part", model)
        local joint = Instance.new("Motor6D", root)
        joint.Part0, joint.Part1, joint.C0 = root, arm, CFrame.new(0, 1, 0)
        joint.Transform = CFrame.Angles(0, 1, 0)
        assert(joint.Transform:FuzzyEq(CFrame.Angles(0, 1, 0)) and joint.C1 == CFrame.identity)
        local ik = Instance.new("IKControl", Instance.new("AnimationController", model))
        ik.Type, ik.EndEffector, ik.Target, ik.ChainRoot, ik.Weight = Enum.IKControlType.Position, arm, root, root, 0.5
        assert(ik.EndEffector == arm and ik.Enabled)
        -- Mass follows material and shape, the same as physics computes.
        arm.Size, arm.Material = Vector3.new(2, 2, 2), Enum.Material.Metal
        assert(math.abs(arm.Mass - 62.8) < 1e-2, arm.Mass)
        arm.Shape = Enum.PartType.Cylinder
        assert(math.abs(arm:GetMass() - 62.8 * math.pi / 4) < 1e-2)
        local function fails(text, f)
            local ok, e = pcall(f)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails("PhysicalProperties is not supported yet", function() return PhysicalProperties.new(1, 1, 1) end)
        "#,
    );
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn raycast() {
    pass(
        r#"
        local group = Instance.new("Model", workspace)
        local a = Instance.new("Part", group)
        local b = Instance.new("Part", workspace)
        a.Size, b.Size = Vector3.new(2, 8, 2), Vector3.one * 2
        a.CFrame = CFrame.new(5, 0, 0) * CFrame.Angles(0, 0, math.pi/4)
        a.Material = Enum.Material.Metal
        b.Position = Vector3.new(10, 0, 0)
        local function cast(length, params)
            return workspace:Raycast(Vector3.zero, Vector3.xAxis * length, params)
        end
        assert(not cast(0) and not cast(-10) and not cast(3))
        local hit = cast(10)
        assert(typeof(hit) == "RaycastResult" and hit.Instance == a and hit.Material == a.Material)
        assert(math.abs(hit.Distance - (5 - math.sqrt(2))) < 1e-5)
        assert((hit.Position - Vector3.xAxis * hit.Distance).Magnitude < 1e-5)
        assert((hit.Normal - Vector3.new(-1,-1,0).Unit).Magnitude < 1e-5)
        local p = RaycastParams.new()
        assert(typeof(p) == "RaycastParams" and p.FilterType == Enum.RaycastFilterType.Exclude)
        p.FilterDescendantsInstances = { group }
        assert(cast(9,p).Instance == b and cast(9,p).Material == b.Material)
        p:AddToFilter(b)
        assert(not cast(20,p) and #p.FilterDescendantsInstances == 2)
        p.FilterType = Enum.RaycastFilterType.Include
        p.FilterDescendantsInstances = {}
        assert(not cast(20,p))
        p:AddToFilter({group})
        assert(cast(20,p).Instance == a)
        a.CanCollide = false
        assert(cast(20,p).Instance == a)
        p.RespectCanCollide = true
        assert(not cast(20,p))
        a.CanQuery = false
        assert(cast(20).Instance == b)
        a.CanQuery = true
        a.Position = Vector3.new(0, 0, 0)
        assert(cast(20).Instance == b and hit.Material == Enum.Material.Metal)
        b.Parent = nil
        assert(not cast(20))
        "#,
    );
}

#[test]
fn spatial_queries() {
    pass(
        r#"
local v=Vector3.new
local a=Instance.new("Part",workspace)
a.Anchored=true
a.Size=v(2,2,2)
a.CFrame=CFrame.new(5,0,0)
local b=Instance.new("Part",workspace)
b.Anchored=true
b.Size=v(2,2,2)
b.CFrame=CFrame.new()
local d=v(10,0,0)
local o=OverlapParams.new()
assert(typeof(o)=="OverlapParams")
o:AddToFilter(b)
assert(#workspace:GetPartBoundsInRadius(v(3,2,0),1.3,o)==0)
assert(#workspace:GetPartBoundsInRadius(v(3,2,0),1.5,o)==1)
assert(#workspace:GetPartBoundsInBox(CFrame.Angles(0,0,math.pi/2),v(1,9,1),o)==1)
assert(#workspace:GetPartsInPart(b)==0)
local r=RaycastParams.new()
r:AddToFilter(b)
for _,hit in {workspace:Blockcast(CFrame.new(),b.Size,d,r),workspace:Spherecast(Vector3.zero,1,d,r),workspace:Shapecast(b,d)} do
    assert(hit.Instance==a and math.abs(hit.Distance-3)<.001 and hit.Normal.X<-.99)
end
assert(workspace:Shapecast(b,d).Instance==a)
assert(workspace:Blockcast(CFrame.new(),b.Size,d,r).Instance==a)
assert(workspace:Spherecast(v(0,1.6,0),1,d,r).Distance>3.1)
assert(not workspace:Spherecast(v(0,1.8,1.8),1,d,r))
b.CFrame=a.CFrame
assert(workspace:GetPartsInPart(b)[1]==a)
o.FilterDescendantsInstances={}
o.MaxParts=1
assert(#workspace:GetPartBoundsInRadius(a.Position,2,o)==1)
        "#,
    );
}
