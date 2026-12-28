use super::*;

#[test]
fn vectors() {
    pass(
        r#"
        local v = Vector3.new(1, 2, 2)
        assert(typeof(v) == "Vector3" and v.X == 1 and v.Magnitude == 3 and v == Vector3.new(1, 2, 2))
        assert((v * 2).Y == 4 and (2 * v).Z == 4 and (v / 2).X == 0.5 and (-v).X == -1)
        assert(v:Dot(Vector3.xAxis) == 1 and Vector3.xAxis:Cross(Vector3.yAxis) == Vector3.zAxis)
        assert(v:Lerp(Vector3.zero, 0.5) == v / 2 and tostring(Vector3.one) == "1, 1, 1")
        assert(v.Unit:FuzzyEq(v / 3) and Vector3.fromNormalId(Enum.NormalId.Top) == Vector3.yAxis)
        assert(math.abs(Vector3.xAxis:Angle(Vector3.yAxis) - math.pi / 2) < 1e-6)
        assert(not pcall(function() return v.Foo end))
        local a = Vector2.new(3, 4)
        assert(a.Magnitude == 5 and a * 2 == Vector2.new(6, 8) and 2 * a == a + a and a - a == Vector2.zero)
        assert(typeof(a) == "Vector2" and a:Sign() == Vector2.one and Vector2.zero:Sign() == Vector2.zero)
        "#,
    );
}

#[test]
fn vector_axis_by_name() {
    pass(
        r#"
        local v, total = Vector3.new(1, 2, 3), 0
        for _, axis in { "X", "Y", "Z", "x", "y", "z" } do total += v[axis] end
        assert(total == 12)
        for i, axis in { "X", "Y", "Z" } do assert(v[axis] == i) end
        assert(not pcall(function() local k = "W" return v[k] end))
        local i = TweenInfo.new(1, nil, nil, math.huge, true)
        assert(i.RepeatCount == -1 and TweenInfo.new(1, nil, nil, 2).RepeatCount == 2)
        assert(not pcall(TweenInfo.new, 1, nil, nil, 0 / 0))
        "#,
    );
}

#[test]
fn cframes() {
    pass(
        r#"
        local function near(a, b, e) return (a - b).Magnitude < (e or 1e-4) end
        local c = CFrame.new(1, 2, 3) * CFrame.Angles(0, math.rad(90), 0)
        assert(typeof(c) == "CFrame" and c.Position == Vector3.new(1, 2, 3))
        assert(near(c.LookVector, -Vector3.xAxis) and near(c.RightVector, -Vector3.zAxis) and near(c.UpVector, Vector3.yAxis))
        assert(near((c * c:Inverse()).Position, Vector3.zero) and (c * c:Inverse()):FuzzyEq(CFrame.identity))
        assert(near(c * Vector3.new(0, 0, -1), Vector3.new(0, 2, 3)))
        assert(near(c:PointToWorldSpace(Vector3.zAxis), Vector3.new(2, 2, 3)) and near(c:PointToObjectSpace(c.Position), Vector3.zero))
        assert(near(c:VectorToObjectSpace(c:VectorToWorldSpace(Vector3.one)), Vector3.one))
        assert((c + Vector3.xAxis).X == 2 and (c - Vector3.xAxis).X == 0)
        assert(CFrame.lookAt(Vector3.zero, Vector3.new(0, 0, -5)):FuzzyEq(CFrame.identity))
        assert(near(CFrame.lookAt(Vector3.zero, Vector3.new(0, 9, 0)).LookVector, Vector3.yAxis))
        assert(CFrame.new(Vector3.one, Vector3.one) == CFrame.new(1, 1, 1))
        assert(CFrame.new(0, 0, 0, 0, 0, 0, 1) == CFrame.new())
        local n = { c:GetComponents() }
        assert(#n == 12 and CFrame.new(table.unpack(n)) == c)
        -- First row of the matrix: R00, R01, R02
        assert(math.abs(n[6] - 1) < 1e-6 and math.abs(n[10] + 1) < 1e-6)
        for _, order in Enum.RotationOrder:GetEnumItems() do
            local x, y, z = CFrame.fromEulerAngles(0.3, -0.5, 0.7, order):ToEulerAngles(order)
            assert(near(Vector3.new(x, y, z), Vector3.new(0.3, -0.5, 0.7)), order.Name)
        end
        local x, y, z = CFrame.fromOrientation(0.3, -0.5, 0.7):ToOrientation()
        assert(near(Vector3.new(x, y, z), Vector3.new(0.3, -0.5, 0.7)))
        assert(CFrame.fromOrientation(0.3, -0.5, 0.7):FuzzyEq(CFrame.Angles(0, -0.5, 0) * CFrame.Angles(0.3, 0, 0) * CFrame.Angles(0, 0, 0.7)))
        assert(CFrame.Angles(0.3, -0.5, 0.7):FuzzyEq(CFrame.Angles(0.3, 0, 0) * CFrame.Angles(0, -0.5, 0) * CFrame.Angles(0, 0, 0.7)))
        local axis, angle = CFrame.fromAxisAngle(Vector3.yAxis, 1):ToAxisAngle()
        assert(near(axis, Vector3.yAxis) and math.abs(angle - 1) < 1e-5)
        assert(CFrame.new():Lerp(CFrame.new(2, 0, 0) * CFrame.Angles(0, 1, 0), 0.5):FuzzyEq(CFrame.new(1, 0, 0) * CFrame.Angles(0, 0.5, 0)))
        local m = CFrame.fromMatrix(Vector3.one, Vector3.xAxis, Vector3.yAxis)
        assert(m == CFrame.new(1, 1, 1) and c:ToObjectSpace(c):FuzzyEq(CFrame.identity) and c:ToWorldSpace(CFrame.identity) == c)
        local ok, e = pcall(function() return c * 5 end)
        assert(not ok and string.find(e, "CFrame or Vector3", 1, true), e)
        "#,
    );
}

#[test]
fn colors_dims_and_sequences() {
    pass(
        r##"
        assert(Color3.fromRGB(255, 0, 0) == Color3.new(1, 0, 0) and Color3.fromHex("#F80") == Color3.fromRGB(255, 136, 0))
        assert(Color3.fromHSV(1 / 3, 1, 1) == Color3.new(0, 1, 0) and Color3.new(1, 0.5, 0):ToHex() == "FF8000")
        local h, s, v = Color3.new(0, 0, 1):ToHSV()
        assert(math.abs(h - 2 / 3) < 1e-6 and s == 1 and v == 1)
        assert(Color3.new():Lerp(Color3.new(1, 1, 1), 0.25).R == 0.25)
        assert(not pcall(Color3.fromHex, "zz"))
        local u = UDim2.new(0.5, 10, 1, -5)
        assert(u.X.Scale == 0.5 and u.Y.Offset == -5 and u + UDim2.fromOffset(1, 1) == UDim2.new(0.5, 11, 1, -4))
        assert(UDim2.new(UDim.new(1, 2), UDim.new(3, 4)) == UDim2.new(1, 2, 3, 4) and tostring(u) == "{0.5, 10}, {1, -5}")
        local n = NumberSequence.new({ NumberSequenceKeypoint.new(0, 1), NumberSequenceKeypoint.new(1, 0, 0.1) })
        assert(#n.Keypoints == 2 and n.Keypoints[2].Envelope > 0 and NumberSequence.new(3).Keypoints[1].Value == 3)
        assert(not pcall(NumberSequence.new, { NumberSequenceKeypoint.new(0, 1) }))
        assert(not pcall(NumberSequence.new, { NumberSequenceKeypoint.new(0.1, 1), NumberSequenceKeypoint.new(1, 1) }))
        assert(ColorSequence.new(Color3.new(1, 1, 1)).Keypoints[2].Time == 1)
        assert(NumberRange.new(2).Max == 2 and not pcall(NumberRange.new, 2, 1))
        assert(BrickColor.new("Bright red").Color == Color3.fromRGB(196, 40, 28) and BrickColor.new("Bright red").Name == "Bright red")
        local i = TweenInfo.new(2, Enum.EasingStyle.Back)
        assert(i.Time == 2 and i.EasingDirection == Enum.EasingDirection.Out and i.RepeatCount == 0)
        local r = Random.new(7)
        local copy = r:Clone()
        for _ = 1, 200 do
            local k = r:NextInteger(-2, 2)
            assert(k >= -2 and k <= 2 and k == copy:NextInteger(-2, 2))
            local f = r:NextNumber(5, 6)
            assert(f >= 5 and f < 6)
            copy:NextNumber()
        end
        assert(math.abs(r:NextUnitVector().Magnitude - 1) < 1e-5)
        "##,
    );
}

#[test]
fn fonts_and_rects() {
    let s = pass(
        r#"
        local l = Instance.new("TextLabel", workspace)
        l.FontFace = Font.new("rbxasset://fonts/families/GothamSSm.json", Enum.FontWeight.Bold, Enum.FontStyle.Italic)
        assert(l.FontFace.Weight == Enum.FontWeight.Bold and l.FontFace.Style == Enum.FontStyle.Italic and l.Font == Enum.Font.Unknown)
        assert(typeof(l.FontFace) == "Font" and Font.fromEnum(Enum.Font.GothamBold) == Font.new("Gotham", Enum.FontWeight.Bold))
        local i = Instance.new("ImageLabel", workspace)
        assert(i.SliceCenter == Rect.new(0, 0, 0, 0))
        i.SliceCenter = Rect.new(Vector2.new(1, 2), Vector2.new(3, 4.5))
        assert(i.SliceCenter.Max == Vector2.new(3, 4.5) and i.SliceCenter.Width == 2)
        "#,
    );
    let shared = s.shared();
    let ws = shared
        .dom
        .child_of_class(shared.dom.root(), "Workspace")
        .unwrap();
    let label = shared.dom.child_of_class(ws, "TextLabel").unwrap();
    assert_eq!(
        shared.dom.text(label, "FontFace"),
        "rbxasset://fonts/families/GothamSSm.json, Bold, Italic"
    );
    let image = shared.dom.child_of_class(ws, "ImageLabel").unwrap();
    assert_eq!(shared.dom.text(image, "SliceCenter"), "1, 2, 3, 4.5");
}

#[test]
fn enums() {
    pass(
        r#"
        assert(Enum.Material.Neon == Enum.Material.Neon and Enum.Material.Neon ~= Enum.Material.Plastic)
        assert(typeof(Enum.Material.Neon) == "EnumItem" and tostring(Enum.Material.Neon) == "Enum.Material.Neon")
        assert(Enum.Material.Neon.EnumType == Enum.Material and #Enum.EasingDirection:GetEnumItems() == 3)
        local t = { [Enum.Material.Neon] = 1 }
        local p = Instance.new("Part")
        p.Material = "Neon"
        assert(t[p.Material] == 1)
        p.Material = Enum.Material.Wood.Value
        assert(p.Material == Enum.Material.Wood)
        local ok, e = pcall(function() p.Material = Enum.EasingStyle.Sine end)
        assert(not ok and string.find(e, "needs Enum.Material", 1, true), e)
        local ok, e = pcall(function() return Enum.Material.Neno end)
        assert(not ok and string.find(e, "'Neon'", 1, true), e)
        local ok, e = pcall(function() return Enum.Materil end)
        assert(not ok and string.find(e, "'Material'", 1, true), e)
        "#,
    );
}

#[test]
fn easing_is_exact_at_both_ends() {
    for style in [
        "Linear",
        "Sine",
        "Back",
        "Quad",
        "Quart",
        "Quint",
        "Bounce",
        "Elastic",
        "Exponential",
        "Circular",
        "Cubic",
    ] {
        for direction in ["In", "Out", "InOut"] {
            let f = |t| ease::ease(style, direction, t).unwrap();
            assert_eq!((f(0.0), f(1.0)), (0.0, 1.0), "{style} {direction}");
            // The curve is continuous, also in the middle of InOut.
            for i in 0..1000 {
                let (a, b) = (f(i as f64 / 1000.0), f((i + 1) as f64 / 1000.0));
                assert!((a - b).abs() < 0.05, "{style} {direction} jumps at {i}");
            }
        }
        let half = ease::ease(style, "InOut", 0.5).unwrap();
        assert!((half - 0.5).abs() < 1e-9, "{style}");
    }
    assert!((ease::ease("Elastic", "Out", 0.075).unwrap() - 1.0).abs() < 1e-9);
    assert!(ease::ease("Bezier", "In", 0.5).is_none());
}
