use super::*;

const MODEL: &[u8] = br#"<roblox version="4">
<Item class="Model" referent="A"><Properties><string name="Name">Chair</string></Properties>
 <Item class="Part" referent="B"><Properties><string name="Name">Seat</string><bool name="Anchored">true</bool></Properties></Item>
</Item></roblox>"#;

const TWO: &[u8] = br#"<roblox version="4">
<Item class="Part" referent="A"><Properties><string name="Name">One</string></Properties></Item>
<Item class="Part" referent="B"><Properties><string name="Name">Two</string></Properties></Item></roblox>"#;

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0, 5, 0, 1, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0, 0,
    0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn import_and_textures() {
    let files: &[(&str, &[u8])] = &[
        ("assets/chair.rbxmx", MODEL),
        ("two.rbxmx", TWO),
        ("a.png", PNG),
        ("rbx_logo.png", PNG),
        ("city.rbxl", b"<roblox"),
        ("bom.luau", "\u{feff}return 7".as_bytes()),
    ];
    let f = Folder::new("import", files);
    let mut s = f.stage();
    s.run(
        r#"
        local m = Stage:Import("assets/chair.rbxmx")
        assert(m.ClassName == "Model" and m.Name == "Chair" and m.Parent == nil and m.Seat.Anchored)
        local d = Stage:Import("two.rbxmx")
        assert(d.ClassName == "Model" and d.Name == "two" and d.One and d.Two)
        for path, text in { ["../secret.luau"] = "outside the project folder", ["nothing.glb"] = "not found", ["assets"] = "folder", ["city.rbxl"] = "place", ["a.png"] = "Supported" } do
            local ok, e = pcall(Stage.Import, Stage, path)
            assert(not ok and string.find(e, text, 1, true), e)
        end
        local decal = Instance.new("Decal", m.Seat)
        decal.Texture = "a.png"
        assert(decal.Texture == "a.png")
        -- The same file as data, then as color.
        local skin = Instance.new("SurfaceAppearance")
        skin.RoughnessMap = "rbx_logo.png"
        skin.ColorMap = "rbx_logo.png"
        skin.NormalMap = "a.png"
        skin.EmissiveMaskContent = "a.png"
        assert(require("bom") == 7)
        "#,
    )
    .unwrap();
    let shared = s.shared();
    let image = &shared.assets.images["a.png"];
    assert_eq!((image.width, image.height, image.srgb), (1, 1, true));
    for (prop, text, srgb) in [
        ("ColorMap", "rbx_logo.png", true),
        ("RoughnessMap", "rbx_logo.png", false),
        ("NormalMap", "a.png", false),
        ("Texture", "a.png", true),
    ] {
        let key = shared.assets.image_for(prop, text).unwrap();
        assert_eq!(shared.assets.images[key].srgb, srgb, "{prop}");
    }
}

#[test]
fn modeling() {
    let s = pass(
        r##"
        local function near(a, b) return (a - b).Magnitude < 1e-3 end
        local m = Mesh.Block(Vector3.new(2, 2, 2))
        assert(typeof(m) == "Mesh" and m.FaceCount == 6 and m.PointCount == 8 and m.IsClosed)
        local top = m:Faces({ Normal = Vector3.yAxis })
        assert(#top == 1 and near(m:Face(top[1]).Center, Vector3.yAxis))
        local cap = m:Extrude(top, 1)
        m:TagFaces("roof", cap)
        assert(#m:Faces("roof") == 1)
        local p = m:ToPart()
        assert(p.ClassName == "MeshPart" and near(p.Size, Vector3.new(2, 3, 2)) and near(p.Position, Vector3.new(0, 0.5, 0)))
        p.Name, p.Parent = "Box", workspace
        local bevelled = m:Clone()
        assert(#bevelled:Bevel({ Sharper = 30 }, 0.1, 2) > 0 and bevelled.FaceCount > m.FaceCount)
        bevelled:Shade(40)
        bevelled:UvUnwrap()
        bevelled:PaintFaces("roof", Color3.new(1, 0, 0))
        -- A new shape, with the mesh origin staying in place.
        p.CFrame = CFrame.new(0, 5.5, 0)
        m:DeleteFaces("roof")
        m:Solidify(0.1)
        m:Transform(Vector3.zero, Vector3.new(1, 2, 1))
        m:UpdatePart(p)
        assert(near(p.Size, Vector3.new(2, 6, 2)) and near(p.Position, Vector3.new(0, 6, 0)), p.Position)
        local ball = Instance.new("Part")
        ball.Shape, ball.Size = Enum.PartType.Ball, Vector3.new(4, 4, 4)
        local low, high = Mesh.fromPart(ball):Bounds()
        assert(near(high - low, Vector3.new(4, 4, 4)))
        local hole = Mesh.Block(Vector3.new(4, 4, 4))
        hole:Boolean(Mesh.Cylinder(1, 6, 16), "Difference")
        assert(hole.Volume < 64 - 11 and hole.IsClosed)
        local ring = Mesh.Sweep({ Vector2.new(0.1, 0), Vector2.new(0, 0.1), Vector2.new(-0.1, 0) }, Mesh.CatmullRom({ Vector3.zero, Vector3.yAxis, Vector3.one }), { Twist = 90 })
        assert(ring.IsClosed)
        local function fails(text, f, ...)
            local ok, e = pcall(f, ...)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails("'Bevel'", function() m:Bevell() end)
        fails("'Normal'", m.Faces, m, { Normla = Vector3.yAxis })
        fails("Caps", Mesh.Sweep, {}, {}, { Cap = true })
        fails("twice", hole.Boolean, hole, hole)
        fails("Choices", hole.Bend, hole, "Q", "X", 10)
        assert(not pcall(m.Extrude, m, {}, 1))
        assert(not pcall(m.Extrude, m, { 99999 }, 1))
        assert(not pcall(Mesh.Ball, -1))
        "##,
    );
    let shared = s.shared();
    assert!(shared.assets.meshes.contains_key("edit:1"));
}

#[test]
fn skinned_mesh() {
    let s = pass(
        r#"
        local m = Mesh.Cylinder(0.5, 4, 12)
        m:Subdivide(nil, 1)
        local a, b = Instance.new("Bone"), Instance.new("Bone")
        a.Name, b.Name, a.CFrame, b.CFrame, b.Parent = "A", "B", CFrame.new(0, -2, 0), CFrame.new(0, 2, 0), a
        m:WeightsByDistance(nil, { { Vector3.new(0, -2, 0), Vector3.zero }, { Vector3.zero, Vector3.new(0, 2, 0) } })
        local part = m:ToPart({ a, b })
        assert(part:GetAttribute("Joints") == "A\nB" and a.Parent == part and b.Parent == a)
        assert(b:GetAttribute("InverseBind"):FuzzyEq(CFrame.new()) and a:GetAttribute("InverseBind").Y == 2)
        assert(not pcall(m.ToPart, m, { a, a }))
        "#,
    );
    let shared = s.shared();
    let mesh = shared.assets.meshes.values().next().unwrap();
    assert!(
        mesh.vertices
            .iter()
            .all(|v| (v.weights.element_sum() - 1.0).abs() < 1e-3)
    );
}

#[test]
fn scaling_a_rig() {
    pass(
        r#"
        local function near(a, b) return (a - b).Magnitude < 1e-3 end
        local model = Instance.new("Model", workspace)
        local mesh = Mesh.Cylinder(0.5, 4, 8)
        local a, b = Instance.new("Bone"), Instance.new("Bone")
        a.Name, b.Name, a.CFrame, b.CFrame, b.Parent = "A", "B", CFrame.new(0, -2, 0), CFrame.new(0, 2, 0) * CFrame.Angles(0.4, 0, 0), a
        local part = mesh:ToPart({ a, b })
        part.CFrame, part.Parent, model.PrimaryPart = CFrame.new(1, 5, 0), model, part
        -- Bones without InverseBind use their rest pose.
        b:SetAttribute("InverseBind", nil)
        local tl = Timeline.new()
        tl:Key(b, "Transform", 0, CFrame.new(0, 1, 0)):Key(b, "Transform", 1, CFrame.new(0, 2, 0)):Marker(0.5, "Tanda")
        local anim = tl:ToAnimation("Gerak")
        local early = Instance.new("AnimationController", model):LoadAnimation(anim)
        assert(early.AnimationId == anim.AnimationId)
        model:ScaleTo(3)
        -- The same mesh vertex must appear 3x farther from the pivot.
        for _, bone in { a, b } do
            local v = Vector3.new(0.5, 1, 0.2)
            assert(near(bone.WorldCFrame * (bone:GetAttribute("InverseBind") * v), Vector3.new(1, 5, 0) + v * 3), bone.Name)
        end
        local late = model.AnimationController:LoadAnimation(anim)
        assert(early.AnimationId == late.AnimationId and early.AnimationId ~= anim.AnimationId and late.Length == 1)
        print(late.AnimationId)
        local tanda = 0
        late:GetMarkerReachedSignal("Tanda"):Connect(function() tanda += 1 end)
        late:Play()
        task.wait(0.8)
        assert(tanda == 1)
        model:ScaleTo(1)
        assert(early.AnimationId == anim.AnimationId and near(b.CFrame.Position, Vector3.new(0, 2, 0)))
        print("done")
        "#,
    );
    let mut s = Stage::new();
    s.run(
        r#"
        local m = Instance.new("Model", workspace)
        local j = Instance.new("Motor6D", m)
        m:ScaleTo(2)
        local tl = Timeline.new()
        tl:Key(j, "Transform", 0, CFrame.new(0, 1, 0)):Key(j, "Transform", 1, CFrame.new(0, 2, 0))
        print(Instance.new("AnimationController", m):LoadAnimation(tl:ToAnimation("a:b")).AnimationId)
        "#,
    )
    .unwrap();
    let key = s.rt.take_output().remove(0);
    assert_eq!(key, "clip:a:b:1@x2");
    let shared = s.shared();
    let clip = &shared.assets.clips[key.as_str()];
    let moves = clip
        .tracks
        .iter()
        .find(|t| t.channel == panggung_core::Channel::Translation)
        .unwrap();
    assert_eq!(
        (moves.values[0].y, moves.values.last().unwrap().y),
        (2.0, 4.0)
    );
}

#[test]
fn synth_sounds() {
    let f = Folder::new("synth", &[("a.wav", b"")]);
    let mut s = f.stage();
    s.run(
        r#"
        local spec = {
            Seed = 3,
            Reverb = { Mix = 0.3, Decay = 0.2 },
            Layers = {
                { Wave = "Saw", Frequency = { 200, 50 }, Duration = 0.2, Volume = 0.8, Attack = 0.01, Release = 0.1 },
                { Wave = "Noise", Start = 0.1, Duration = 0.1, Pan = -0.5, Filter = { Pass = "Band", Cutoff = { 500, 3000 }, Resonance = 2 } },
            },
        }
        local path = Synth.Save("Explosion_1", spec)
        assert(path == "synth/Explosion_1.wav" and Synth.Save("explosion_1", spec) == "synth/explosion_1.wav")
        local x = Instance.new("Sound", workspace)
        x.SoundId = path
        assert(math.abs(x.TimeLength - 0.4) < 1e-3, x.TimeLength)
        x:Play()
        local function fails(text, name, spec)
            local ok, e = pcall(Synth.Save, name, spec)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        local function one(layer) return { Layers = { layer } } end
        fails("already used", "explosion_1", one({}))
        for _, name in { "../x", "a/b", "C:x", "", "a.wav", "a\\b" } do fails("sound name", name, one({})) end
        fails("Use a dot", Synth, "x")
        fails("1 to 64 layers", "b", {})
        fails("'Frequency'", "b", one({ Frequnecy = 5 }))
        fails("layer 1: Wave: Unknown 'Sin'", "b", one({ Wave = "Sin" }))
        fails("layer 1: Filter: Cutoff: needs number", "b", one({ Filter = { Cutoff = "x" } }))
        fails("duration", "b", one({ Duration = -1 }))
        local ok, e
        for i = 1, 100 do
            ok, e = pcall(Synth.Save, "many" .. i, one({ Duration = 1 }))
            if not ok then break end
        end
        assert(string.find(e, "exceed 1 MB", 1, true), e)
        print("done")
        "#,
    )
    .unwrap();
    assert_eq!(s.rt.take_output(), ["done"]);
    assert_eq!(s.shared().sounds.len(), 1);
    // Run again: the old file is overwritten without an error.
    f.stage()
        .run("Synth.Save('Explosion_1', { Layers = { {} } })")
        .unwrap();
}

#[test]
fn mesh_edited_every_frame_does_not_pile_up() {
    let s = pass(
        r#"
        local mesh = Mesh.Block(Vector3.one)
        local part = mesh:ToPart()
        part.Parent = workspace
        local copy = part:Clone()
        game:GetService("RunService").Heartbeat:Connect(function()
            mesh:Transform(Vector3.new(0, 0.1, 0))
            mesh:UpdatePart(part)
        end)
    "#,
    );
    // One for the part, another still used by its clone.
    assert_eq!(s.shared().assets.meshes.len(), 2);
}

/// A destroyed part releases its mesh too; large garbage does not wait for Luau's GC.
#[test]
fn destroyed_parts_release_their_mesh() {
    let s = pass(
        r#"
        local mesh = Mesh.Plane(Vector2.new(10, 10), Vector2.new(12, 12))
        local part = mesh:ToPart()
        game:GetService("RunService").Heartbeat:Connect(function()
            for _ = 1, 3 do
                part:Destroy()
                part = mesh:Clone():ToPart()
                part.Parent = workspace
            end
        end)
    "#,
    );
    let count = s.shared().assets.meshes.len();
    assert!(count < 90, "{count} of 183 meshes are still stored");
}

#[test]
fn from_part_refuses_shapes_it_cannot_read() {
    pass(
        r#"
        local function fails(part, text)
            local ok, e = pcall(Mesh.fromPart, part)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails(Instance.new("TrussPart"), "TrussPart")
        local part = Instance.new("Part")
        assert(Mesh.fromPart(part).FaceCount >= 6)
        Instance.new("SpecialMesh", part)
        fails(part, "SpecialMesh")
        "#,
    );
}
