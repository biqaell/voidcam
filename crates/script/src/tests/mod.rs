use super::*;

mod assets;
mod data;
mod motion;
mod tree;

const FPS: u32 = 30;

struct Stage {
    rt: Runtime,
    frame: u32,
}

impl Stage {
    fn new() -> Self {
        Self::at(PathBuf::from("."))
    }

    fn at(folder: PathBuf) -> Self {
        let shared = Shared {
            dom: Dom::default(),
            assets: Assets::default(),
            sounds: vec![],
            folder,
        };
        let options = Options {
            fps: FPS,
            size: (1280, 720),
        };
        Self {
            rt: Runtime::new(Rc::new(RefCell::new(shared)), options).unwrap(),
            frame: 0,
        }
    }

    fn run(&mut self, source: &str) -> Result<()> {
        self.rt.run("main.luau", source)
    }

    /// Advance `count` frames; the first frame is at second 0.
    fn steps(&mut self, count: u32) -> Result<bool> {
        let mut going = true;
        for _ in 0..count {
            going = self
                .rt
                .step(self.frame as f64 / FPS as f64, 1.0 / FPS as f64)?;
            self.frame += 1;
        }
        Ok(going)
    }

    fn shared(&self) -> std::cell::RefMut<'_, Shared> {
        self.rt.state.shared.borrow_mut()
    }
}

/// Run a script and then 2 seconds of the scene; all checks are inside the script.
fn pass(source: &str) -> Stage {
    let mut s = Stage::new();
    s.run(source).unwrap_or_else(|e| panic!("{e}"));
    s.steps(61).unwrap_or_else(|e| panic!("{e}"));
    s
}

/// This script must fail; the result is its error message.
fn error(source: &str) -> String {
    let mut s = Stage::new();
    match s.run(source) {
        Err(e) => e.0,
        Ok(()) => s.steps(61).expect_err("the script should have failed").0,
    }
}

/// Make sure the last `print` in the script is reached; guards against tests that silently do not
/// finish.
fn output(source: &str) -> Vec<String> {
    pass(source).rt.take_output()
}

/// A temporary folder that is removed when done.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str, files: &[(&str, &[u8])]) -> Self {
        let root =
            std::env::temp_dir().join(format!("voidcam-script-{}-{name}", std::process::id()));
        for (path, content) in files {
            let path = root.join("project").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        std::fs::write(root.join("rahasia.luau"), "return 'leaked'").unwrap();
        Self(root)
    }
    fn stage(&self) -> Stage {
        Stage::at(self.0.join("project"))
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn errors_name_file_and_line() {
    assert_eq!(
        error("\n\nlocal x = nil\nprint(x.y)"),
        "main.luau:4: attempt to index nil with 'y'"
    );
    assert_eq!(error("\nerror('failed')"), "main.luau:2: failed");
    // Errors from Rust and from the prelude both point to the user's line.
    let e = error("local p = Instance.new('Part')\np.Sise = Vector3.one");
    assert!(
        e.starts_with("main.luau:2: 'Sise'") && e.contains("Did you mean 'Size'"),
        "{e}"
    );
    let e = error("\ntask.spawn(5)");
    assert!(
        e.starts_with("main.luau:2: task.spawn needs a function"),
        "{e}"
    );
    let e = error("local x = = 1");
    assert!(e.contains("main.luau:1:"), "{e}");
    let e = error("task.wait(0.5)\nerror('later')");
    assert_eq!(e, "main.luau:2: later");
}

#[test]
fn pcall_gives_strings() {
    pass(
        r#"
        local ok, e = pcall(function() Instance.new("Prat") end)
        assert(not ok and type(e) == "string", type(e))
        assert(string.find(e, "main.luau:2:", 1, true) and string.find(e, "'Part'", 1, true), e)
        local ok, e = pcall(function() task.wait(0.1) error({ code = 7 }) end)
        assert(not ok and e.code == 7)
        local ok, e = pcall(function() task.cancel(1) end)
        assert(string.find(e, "main.luau:7: task.cancel", 1, true), e)
        assert(xpcall(error, function(e) return e .. "!" end, "x", 0) == false)
        assert(select(2, xpcall(error, function(e) return e .. "!" end, "x", 0)) == "x!")
        local co = coroutine.create(function() local p = Instance.new("Part") p.Size = 1 end)
        local ok, e = coroutine.resume(co)
        assert(not ok and string.find(e, "Part.Size: needs Vector3, got number", 1, true), e)
        assert(select('#', pcall(function() return 1, nil, nil end)) == 4)
        "#,
    );
}

#[test]
fn one_failure_does_not_stop_others() {
    let mut s = Stage::new();
    s.run(
        r#"
        n = 0
        local R = game:GetService("RunService")
        R.Heartbeat:Connect(function() error("broken") end)
        R.Heartbeat:Connect(function() n += 1 workspace:SetAttribute("n", n) end)
        task.delay(0, function() error("also broken") end)
        "#,
    )
    .unwrap();
    let e = s.steps(1).unwrap_err().0;
    assert!(
        e.contains("main.luau:4: broken") && e.contains("main.luau:6: also broken"),
        "{e}"
    );
    for _ in 0..4 {
        assert_eq!(s.steps(1).unwrap_err().0, "main.luau:4: broken");
    }
    let shared = s.shared();
    let ws = shared
        .dom
        .child_of_class(shared.dom.root(), "Workspace")
        .unwrap();
    assert_eq!(shared.dom.get(ws).attributes["n"], Value::Number(5.0));
}

#[test]
fn endless_loops_are_stopped() {
    for source in [
        "while true do end",
        "while true do pcall(function() while true do end end) end",
        "local function f() end while true do f() end",
        "task.spawn(function() while true do end end)",
    ] {
        let mut s = Stage::new();
        s.rt.set_time_limit(Duration::from_millis(100));
        let e = s.run(source).unwrap_err().0;
        assert!(
            e.contains("endless") && e.starts_with("main.luau:1:"),
            "{source}: {e}"
        );
        // The runtime can still be used.
        s.run("assert(1 + 1 == 2)").unwrap();
    }
    let e = error("local function f() task.defer(f) end f()");
    assert!(e.contains("one frame"), "{e}");
}

#[test]
fn memory_is_limited() {
    let e = error("local t = {} while true do table.insert(t, string.rep('x', 1e6) .. #t) end");
    assert!(e.contains("Script memory is full"), "{e}");
    let e = error("while true do Instance.new('Folder') end");
    assert!(e.contains("Too many instances"), "{e}");
    let e = error("workspace.Name = string.rep('x', 2e6)");
    assert!(e.contains("1 MB"), "{e}");
}

#[test]
fn sandbox_has_no_way_out() {
    pass(
        r#"
        for _, name in { "io", "loadstring", "dofile", "loadfile", "package" } do
            assert(getfenv()[name] == nil, name)
        end
        assert(os.execute == nil and os.getenv == nil and os.remove == nil and debug.getregistry == nil)
        assert(not pcall(function() math.floor = nil end))
        assert(not pcall(function() Vector3.new = nil end))
        _G.x = 5
        shared.y = 6
        assert(_G.x == 5 and shared.y == 6)
        "#,
    );
}

#[test]
fn require_files_and_modules() {
    let f = Folder::new(
        "require",
        &[
            (
                "lib/a.luau",
                b"local b = require('./b') free = 1 return { b = b, n = 1, s = script.Name }",
            ),
            ("lib/b.luau", b"task.wait(0.1) return 'b'"),
            ("cycle.luau", b"return require('./cycle')"),
            ("empty.luau", b"local x = 1"),
            ("broken.luau", b"\nerror('bad content')"),
        ],
    );
    let mut s = f.stage();
    s.run(
        r#"
        local a = require("./lib/a")
        assert(a.b == "b" and a.s == "a" and free == nil)
        assert(require("lib/a.luau") == a)
        local function fails(path, text)
            local ok, e = pcall(require, path)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails("../rahasia", "outside the project folder")
        fails("lib/../../rahasia", "outside the project folder")
        fails("C:/Windows/win.ini", "outside the project folder")
        fails("/etc/passwd", "outside the project folder")
        fails("\\\\server\\x", "outside the project folder")
        fails("missing", "not found")
        fails("cycle", "melingkar")
        fails("empty", "exactly one value")
        fails("broken", "broken.luau:2: bad content")
        local m = Instance.new("ModuleScript")
        m.Source = "return { induk = script.Parent }"
        m.Parent = workspace
        assert(require(m).induk == workspace and require(m) == require(m))
        print("done")
        "#,
    )
    .unwrap();
    s.steps(10).unwrap();
    assert_eq!(s.rt.take_output(), ["done"]);
}

#[test]
fn place_scripts() {
    let mut s = Stage::new();
    {
        let dom = &mut s.shared().dom;
        let mut add = |class: &str, source: &str, place: &str, disabled| {
            let id = dom.create(class);
            dom.set(id, "Source", Value::String(source.into()));
            dom.set(id, "Disabled", Value::Bool(disabled));
            let place = dom.service(place);
            dom.set_parent(id, Some(place)).unwrap();
        };
        add(
            "Script",
            "print('one', script.Parent.Name)",
            "Workspace",
            false,
        );
        add("Script", "error('two')", "Workspace", false);
        add("LocalScript", "print('three')", "StarterGui", false);
        add("Script", "print('mati')", "Workspace", true);
        add("Script", "print('simpanan')", "ReplicatedStorage", false);
    }
    let e = s.rt.run_dom_scripts().unwrap_err().0;
    assert!(e.contains(":1: two"), "{e}");
    assert_eq!(s.rt.take_output(), ["one Workspace", "three"]);
}

/// Scripts inside a model start when the model enters the scene, each only once.
#[test]
fn scripts_start_when_they_enter_the_scene() {
    let out = output(
        r#"
        local store = game:GetService("ReplicatedStorage")
        local model = Instance.new("Model", store)
        local s = Instance.new("Script")
        s.Source = "print('run', script.Parent.Parent.Name) task.wait(0.1) print('resume')"
        s.Parent = model
        task.wait()
        print("before")
        model:Clone().Parent = workspace
        task.wait(0.2)
        model.Parent = workspace
        task.wait(0.2)
        model.Parent = store
        model.Parent = workspace
        local late = Instance.new("Script")
        late.Disabled, late.Source = true, "print('late')"
        late.Parent = workspace
        late.Disabled = false
        "#,
    );
    assert_eq!(
        out,
        [
            "before",
            "run Workspace",
            "resume",
            "run Workspace",
            "resume",
            "late"
        ]
    );
}

/// The compiler must not freeze global chains at their value when the code is loaded.
#[test]
fn global_chains_are_read_live() {
    pass(
        r#"
        workspace.CurrentCamera.CFrame = CFrame.new(0, 0, 0)
        for _ = 1, 10 do
            workspace.CurrentCamera.CFrame = workspace.CurrentCamera.CFrame * CFrame.new(0, 0, -1)
        end
        assert(workspace.CurrentCamera.CFrame.Position == Vector3.new(0, 0, -10))
        workspace.Gravity = 50
        assert(workspace.Gravity == 50)
        game.Lighting.ClockTime = 3
        assert(game.Lighting.ClockTime == 3)
        shared.value = 1
        local function read() return shared.value end
        shared.value = 2
        assert(read() == 2)
        local cam = Instance.new("Camera", workspace)
        workspace.CurrentCamera = cam
        assert(workspace.CurrentCamera == cam)
        script.Name = "lain"
        assert(script.Name == "lain")
        Stage.Duration = 9
        assert(Stage.Duration == 9)
        task.wait(0.5)
        assert(math.abs(Stage.Time - 0.5) < 1e-6)
        "#,
    );
}

#[test]
fn stuck_handlers_are_cut_off() {
    let mut s = Stage::new();
    s.rt.set_time_limit(Duration::from_millis(80));
    s.run(
        r#"
        local R = game:GetService("RunService")
        R.Heartbeat:Connect(function() while true do end end)
        R:BindToRenderStep("macet", 1, function() while true do pcall(function() end) end end)
        R.Heartbeat:Connect(function() print("hidup") end)
        "#,
    )
    .unwrap();
    assert!(s.steps(1).unwrap_err().0.contains("endless"));
    s.steps(20).unwrap();
    assert_eq!(s.rt.take_output().len(), 21);
    // The third one, in another way, ends the scene.
    s.run("task.spawn(function() while true do end end)")
        .unwrap_err();
    assert!(!s.steps(1).unwrap());
}

#[test]
fn stage_controls_length() {
    let mut s = Stage::new();
    s.run(
        r#"
        assert(Stage.FPS == 30 and Stage.Size == Vector2.new(1280, 720) and Stage.Time == 0 and Stage.Duration == nil)
        assert(not pcall(function() Stage.Duration = -1 end) and not pcall(function() Stage.Time = 1 end))
        Stage.Duration = 1
        assert(Stage.MotionBlur == nil)
        for _, bad in { 0, 65, 1.5, 0 / 0 } do
            assert(not pcall(function() Stage.MotionBlur = bad end))
        end
        Stage.MotionBlur = 6
        assert(Stage.MotionBlur == 6)
        task.delay(0.5, function() Stage.MotionBlur = nil end)
        "#,
    )
    .unwrap();
    assert_eq!(s.rt.motion_blur(), Some(6));
    let mut frames = 0;
    while s.steps(1).unwrap() {
        frames += 1;
    }
    assert_eq!((frames, s.rt.motion_blur()), (30, None));
    let mut s = Stage::new();
    s.run("task.wait(0.5) Stage:Finish()").unwrap();
    assert!(s.steps(15).unwrap());
    assert!(!s.steps(1).unwrap());
    assert!(!s.steps(1).unwrap());
}

#[test]
fn clocks_are_virtual_and_random_is_fixed() {
    let source = r#"
        assert(os.clock() == 0 and time() == 0 and os.date("%Y-%m-%d") == "2024-01-01")
        local t0 = tick()
        task.wait(1)
        assert(math.abs(tick() - t0 - 1) < 1e-6 and os.time() == 1704067201, os.time())
        print(math.random(), math.random(1, 100), Random.new():NextNumber(), Random.new(4):NextInteger(1, 9), math.noise(1.5, 2.5))
        print({} ~= nil)
    "#;
    let first = output(source);
    assert_eq!(first.len(), 2);
    assert_eq!(first, output(source));
}

#[test]
fn output_is_bounded() {
    let mut s = Stage::new();
    s.run(
        "for i = 1, 6000 do print(i, 'a', nil, true) end warn('x')
        game:GetService('RunService').Heartbeat:Connect(function() print('lagi') end)
        game:GetService('UserInputService').InputBegan:Connect(print)",
    )
    .unwrap();
    let out = s.rt.take_output();
    assert_eq!(
        (out.len(), out[0].as_str()),
        (MAX_OUTPUT + 2, "1 a nil true")
    );
    assert!(out[MAX_OUTPUT + 1].starts_with("[warning]"));
    // The limit is for the whole scene, not per frame.
    s.steps(5).unwrap();
    assert!(s.rt.take_output().is_empty());
}

#[test]
fn hostile_patterns_are_stopped() {
    let mut s = Stage::new();
    s.rt.set_time_limit(Duration::from_millis(100));
    let e = s
        .run("string.find(string.rep('a', 400), string.rep('a-', 40) .. 'b')")
        .unwrap_err()
        .0;
    assert!(e.contains("endless"), "{e}");
}
