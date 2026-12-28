use super::*;
use crate::testing::Temp;

fn run(source: &str) -> Checked {
    let temp = Temp::new();
    check(&temp.scene(source), Settings::default(), None, |_, _| {}).unwrap()
}

fn kinds(c: &Checked) -> Vec<&str> {
    let mut all: Vec<_> = c.problems.iter().map(|p| p.kind).collect();
    all.sort_unstable();
    all.dedup();
    all
}

const STAGE: &str = r#"
Stage.Duration = 2
local function part(name, position, size, parent)
    local p = Instance.new("Part")
    p.Name, p.Size, p.Anchored = name, size, true
    p.CFrame = CFrame.new(position)
    p.Parent = parent or workspace
    return p
end
local camera = workspace.CurrentCamera
camera.CFrame = CFrame.lookAt(Vector3.new(0, 8, 25), Vector3.new(0, 2, 0))
part("Floor", Vector3.new(0, -0.5, 0), Vector3.new(60, 1, 60))
"#;

fn stage(rest: &str) -> Checked {
    run(&format!("{STAGE}{rest}"))
}

#[test]
fn healthy_scene_has_no_problems() {
    let c = stage(
        r#"
        local box = part("Box", Vector3.new(-5, 1, 0), Vector3.new(2, 2, 2))
        game:GetService("TweenService"):Create(box, TweenInfo.new(1), { Position = Vector3.new(5, 1, 0) }):Play()
        local ball = part("Ball", Vector3.new(0, 6, 3), Vector3.new(2, 2, 2))
        ball.Shape, ball.Anchored = Enum.PartType.Ball, false
        "#,
    );
    assert!(c.ok() && c.problems.is_empty(), "{}", c.text());
    assert!(c.finished && c.frames == 60 && c.parts == 3);
    assert_eq!(
        (c.json()["max"]["draws"].as_u64(), c.json()["ok"].as_bool()),
        (Some(3), Some(true))
    );
}

#[test]
fn finds_sinking_jumping_and_falling() {
    let c = stage(
        r#"
        local avatar = Instance.new("Model")
        avatar.Name = "Budi"
        Instance.new("Humanoid", avatar)
        avatar.PrimaryPart = part("HumanoidRootPart", Vector3.new(0, 1.5, 0), Vector3.new(2, 4, 1), avatar)
        avatar.Parent = workspace
        local box = part("Box", Vector3.new(-5, 2, 0), Vector3.new(2, 2, 2))
        task.delay(1, function() box.Position = Vector3.new(5, 2, 0) end)
        local lost = part("Rock", Vector3.new(80, 5, -20), Vector3.new(2, 2, 2))
        lost.Anchored = false
        "#,
    );
    assert_eq!(
        kinds(&c),
        ["falling", "jump", "off-screen", "through-floor"],
        "{}",
        c.text()
    );
    let sunk = c
        .problems
        .iter()
        .find(|p| p.kind == "through-floor")
        .unwrap();
    assert!(
        sunk.message
            .contains("Workspace.Budi sinks 0.50 studs into Workspace.Floor"),
        "{}",
        sunk.message
    );
    let jump = c.problems.iter().find(|p| p.kind == "jump").unwrap();
    assert!(jump.message.contains("10.0 studs") && (jump.time - 1.0).abs() < 0.05);
    assert_eq!(c.characters, [("Workspace.Budi".to_string(), 1.0)]);
}

#[test]
fn finds_darkness_blocked_camera_and_cuts() {
    let c = stage(
        r#"
        local light = game:GetService("Lighting")
        light.ClockTime, light.Brightness = 0, 0
        light.Ambient, light.OutdoorAmbient = Color3.new(), Color3.new()
        local wall = part("Wall", Vector3.new(200, 0, 0), Vector3.new(10, 10, 10))
        task.delay(1, function()
            camera.CFrame = CFrame.lookAt(Vector3.new(200, 0, 0), Vector3.new(0, 0, 0))
        end)
        "#,
    );
    assert_eq!(kinds(&c), ["camera-inside-object", "dark"], "{}", c.text());
    assert_eq!(c.cuts.len(), 1);
}

#[test]
fn reports_errors_and_endless_or_empty_scenes() {
    let c = run("Stage.Duration = 0.5\nlocal x = nil\nprint(x.y)");
    assert!(!c.ok() && c.log.errors[0].message.starts_with("main.luau:3:"));
    assert_eq!(kinds(&c), ["empty-screen"]);
    let c = run("print('diam')");
    assert!(!c.finished && kinds(&c).contains(&"never-finishes"));
}
