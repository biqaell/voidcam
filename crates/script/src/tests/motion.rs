use super::*;

fn wav(seconds: u32) -> Vec<u8> {
    let data = 8000 * seconds;
    let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    b.extend([16, 0, 0, 0, 1, 0, 1, 0]);
    b.extend(8000u32.to_le_bytes());
    b.extend(8000u32.to_le_bytes());
    b.extend([1, 0, 8, 0]);
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    b.resize(b.len() + data as usize, 128);
    b
}

#[test]
fn task_library() {
    let out = output(
        r#"
        task.defer(print, "defer")
        task.spawn(function(...) print("spawn", ...) task.wait(0.1) print("again") end, 1, 2)
        print("main")
        local t = task.delay(0.2, print, "cancelled")
        task.cancel(t)
        task.delay(0.3, print, "defer", 3)
        local waited = task.wait(0.5)
        assert(math.abs(waited - 0.5) < 1e-6, waited)
        assert(wait(0.1) > 0.0999)
        spawn(function() print("old") end)
        local co = coroutine.wrap(function() task.wait(0.1) print("coroutine") end)
        co()
        "#,
    );
    assert_eq!(
        out,
        [
            "spawn 1 2",
            "main",
            "defer",
            "again",
            "defer 3",
            "old",
            "coroutine"
        ]
    );
}

#[test]
fn one_wait_is_one_frame() {
    pass(
        r#"
        task.wait() -- wait for the first frame
        local start = time()
        for i = 1, 10 do task.wait() end
        assert(math.abs(time() - start - 10 / 30) < 1e-6)
        "#,
    );
}

#[test]
fn frame_order() {
    let mut s = Stage::new();
    s.run(
        r#"
        local R = game:GetService("RunService")
        for _, n in { "Heartbeat", "PreRender", "RenderStepped", "PreSimulation", "PostSimulation", "PreAnimation" } do
            R[n]:Connect(function(dt) assert(math.abs(dt - 1 / 30) < 1e-9) print(n) end)
        end
        R.Stepped:Connect(function(t, dt) assert(t == time() and dt > 0) print("Stepped") end)
        R:BindToRenderStep("b", Enum.RenderPriority.Last.Value, function() print("last") end)
        R:BindToRenderStep("a", Enum.RenderPriority.Camera, function() print("camera") end)
        assert(R:IsStudio() and R:IsRunning())
        "#,
    )
    .unwrap();
    s.steps(1).unwrap();
    let want = [
        "PreAnimation",
        "PreSimulation",
        "Stepped",
        "PostSimulation",
        "Heartbeat",
        "camera",
        "last",
        "PreRender",
        "RenderStepped",
    ];
    assert_eq!(s.rt.take_output(), want);
    s.run("game:GetService('RunService'):UnbindFromRenderStep('a')")
        .unwrap();
    s.steps(1).unwrap();
    assert!(!s.rt.take_output().contains(&"camera".to_string()));
}

#[test]
fn tweens() {
    pass(
        r#"
        local T = game:GetService("TweenService")
        local p = Instance.new("Part")
        local t = T:Create(p, TweenInfo.new(1, Enum.EasingStyle.Linear), { Transparency = 1, Position = Vector3.new(0, 10, 0), Color = Color3.new() })
        assert(t.Instance == p and t.TweenInfo.Time == 1 and t.PlaybackState == Enum.PlaybackState.Begin)
        t:Play()
        task.wait(0.5)
        assert(math.abs(p.Transparency - 0.5) < 1e-3 and math.abs(p.Position.Y - 5) < 1e-3, p.Transparency)
        assert(t.PlaybackState == Enum.PlaybackState.Playing)
        assert(t.Completed:Wait() == Enum.PlaybackState.Completed)
        assert(p.Transparency == 1 and p.Position == Vector3.new(0, 10, 0) and math.abs(time() - 1) < 1e-6)
        -- A new tween on the same property cancels the old one.
        local a = T:Create(p, TweenInfo.new(1), { Transparency = 0 })
        local hasil
        a.Completed:Connect(function(s) hasil = s end)
        a:Play()
        T:Create(p, TweenInfo.new(0.1), { Transparency = 0.25 }):Play()
        task.wait(0.2)
        assert(hasil == Enum.PlaybackState.Cancelled and p.Transparency == 0.25)
        local d = T:Create(p, TweenInfo.new(0.1, Enum.EasingStyle.Sine, Enum.EasingDirection.In, 1, true, 0.1), { Transparency = 1 })
        d:Play()
        task.wait(0.05)
        assert(d.PlaybackState == Enum.PlaybackState.Delayed and p.Transparency == 0.25)
        local start = time()
        d.Completed:Wait()
        assert(math.abs(p.Transparency - 0.25) < 1e-6 and time() - start < 0.55)
        assert(math.abs(T:GetValue(0.5, Enum.EasingStyle.Quad, Enum.EasingDirection.In) - 0.25) < 1e-9)
        local function fails(goals, text)
            local ok, e = pcall(T.Create, T, p, TweenInfo.new(1), goals)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails({ Transparancy = 1 }, "'Transparency'")
        fails({ Position = 5 }, "needs Vector3")
        fails({ Anchored = true }, "cannot be animated")
        "#,
    );
}

/// A `Play()` that ends immediately still leaves a chance to listen to `Completed`.
#[test]
fn instant_tween_and_timeline_can_be_awaited() {
    let mut s = pass(
        r#"
        local p = Instance.new("Part")
        local t = game:GetService("TweenService"):Create(p, TweenInfo.new(0), { Transparency = 1 })
        t:Play()
        assert(p.Transparency == 1)
        assert(t.Completed:Wait() == Enum.PlaybackState.Completed)
        local calls = 0
        local tl = Timeline.new():Call(0, function() calls += 1 end)
        tl:Play()
        assert(calls == 1)
        tl.Completed:Wait()
        assert(calls == 1 and not tl.Playing)
        print("done")
        "#,
    );
    assert_eq!(s.rt.take_output(), ["done"]);
}

#[test]
fn finished_tweens_are_forgotten() {
    let s = pass(
        r#"
        local p = Instance.new("Part")
        for i = 1, 20 do
            local t = game:GetService("TweenService"):Create(p, TweenInfo.new(0.05), { Transparency = i % 2 })
            t.Completed:Connect(function() end)
            t:Play()
            t.Completed:Wait()
        end
        "#,
    );
    s.rt.lua.gc_collect().unwrap();
    s.rt.state.sweep().unwrap();
    let left = s
        .shared()
        .dom
        .iter()
        .filter(|(_, i)| i.class == "Tween")
        .count();
    assert_eq!(left, 0);
}

#[test]
fn timeline_speed_changes_without_jumping() {
    pass(
        r#"
        local v, calls = Instance.new("NumberValue"), 0
        local tl = Timeline.new()
        tl:Key(v, "Value", 0, 0, "Linear"):Key(v, "Value", 10, 10)
        tl:Call(0.5, function() calls += 1 end)
        tl:Play()
        task.wait(1)
        tl.Speed = 0.5
        task.wait(0.5)
        assert(math.abs(v.Value - 1.25) < 0.03 and calls == 1, v.Value)
        tl.Speed = 4
        task.wait(0.25)
        assert(math.abs(v.Value - 2.25) < 0.15, v.Value)
        "#,
    );
}

#[test]
fn tween_pause_and_repeat() {
    pass(
        r#"
        local T = game:GetService("TweenService")
        local v = Instance.new("NumberValue")
        local t = T:Create(v, TweenInfo.new(1, Enum.EasingStyle.Linear), { Value = 10 })
        t:Play()
        task.wait(0.3)
        t:Pause()
        local at = v.Value
        assert(math.abs(at - 3) < 1e-2 and t.PlaybackState == Enum.PlaybackState.Paused)
        task.wait(0.3)
        assert(v.Value == at)
        t:Play()
        task.wait(0.2)
        assert(math.abs(v.Value - 5) < 1e-2, v.Value)
        t:Cancel()
        task.wait(0.2)
        assert(math.abs(v.Value - 5) < 1e-2)
        v.Value = 0
        local r = T:Create(v, TweenInfo.new(0.2, Enum.EasingStyle.Linear, Enum.EasingDirection.Out, -1, true), { Value = 1 })
        r:Play()
        local top = 0
        for _ = 1, 20 do task.wait() top = math.max(top, v.Value) end
        assert(top > 0.95 and r.PlaybackState == Enum.PlaybackState.Playing)
        "#,
    );
}

#[test]
fn timeline_curves() {
    pass(
        r#"
        local p, q = Instance.new("Part"), Instance.new("Part")
        local tl = Timeline.new()
        tl:Key(p, "Position", 1, Vector3.new(10, 0, 0)):Key(p, "Position", 0, Vector3.zero):Key(p, "Position", 0.5, Vector3.new(10, 0, 0))
        tl:Keys(p, "Transparency", { { 0, 0, "Constant" }, { 0.5, 1, "Linear" }, { 1, 0 } })
        tl:Key(q, "Position", 0, Vector3.zero, { 0.5, 0, 0.5, 1 }):Key(q, "Position", 1, Vector3.xAxis)
        tl:Key(q, "Transparency", 0, 0, { Overshoot = 3 }):Key(q, "Transparency", 1, 1)
        tl:Key(p, "Material", 0, Enum.Material.Wood):Key(p, "Material", 0.5, Enum.Material.Neon)
        tl:Drive(q, "Size", function(t) return Vector3.one * (1 + t) end)
        assert(tl.Length == 1 and tl:At(p, "Transparency", 0.49) == 0 and tl:At(p, "Transparency", 0.75) == 0.5)
        assert(math.abs(tl:At(q, "Position", 0.5).X - 0.5) < 1e-6 and tl:At(q, "Position", 0.2).X < 0.2)
        assert(tl:At(q, "Transparency", 0.5) > 1)
        for i = 0, 100 do
            local x = tl:At(p, "Position", i / 100).X
            assert(x >= 0 and x <= 10 + 1e-5, "auto must not overshoot") -- f32 precision
        end
        tl:Seek(0.5)
        assert(p.Position.X == 10 and p.Material == Enum.Material.Neon and q.Size == Vector3.one * 1.5)
        tl:Seek(0.25)
        local x = p.Position.X
        tl:Seek(0.9):Seek(0.25)
        assert(p.Position.X == x and p.Material == Enum.Material.Wood)
        local calls = 0
        tl:Call(0, function() calls += 1 end):Call(0.5, function() calls += 10 end):Call(1, function() calls += 100 end)
        tl:Play()
        assert(calls == 1)
        tl.Completed:Wait()
        assert(calls == 111 and math.abs(time() - 1) < 1e-6 and not tl.Playing and p.Position.X == 10)
        local loop_line = Timeline.new({ Looped = true, Speed = 2 })
        local n = 0
        loop_line:Key(p, "Transparency", 0, 0, "Linear"):Key(p, "Transparency", 0.5, 1):Call(0.25, function() n += 1 end):Play()
        task.wait(0.875)
        assert(n == 3 or n == 4, n)
        loop_line:Stop()
        local function fails(text, f, ...)
            local ok, e = pcall(f, ...)
            assert(not ok and string.find(e, text, 1, true), tostring(e))
        end
        fails("value type differs", tl.Key, tl, p, "Position", 2, 5)
        fails("'Positon'", tl.Key, tl, p, "Positon", 2, 5)
        fails("x1 and x2", tl.Key, tl, p, "Position", 2, Vector3.zero, { 2, 0, 0, 1 })
        fails("starting at 0", tl.Key, tl, p, "Position", -1, Vector3.zero)
        fails("with a colon", tl.Seek, 1)
        "#,
    );
}

#[test]
fn timeline_turns_the_short_way() {
    pass(
        r#"
        local p = Instance.new("Part")
        local tl = Timeline.new()
        for i = 0, 8 do
            tl:Key(p, "CFrame", i, CFrame.Angles(0, i * math.pi / 2, 0))
            tl:Key(p, "PivotOffset", i, CFrame.Angles(0, i * math.pi / 2, 0), "Linear")
        end
        for i = 0, 79 do
            for _, name in { "CFrame", "PivotOffset" } do
                local turn = tl:At(p, name, i / 10):AngleBetween(tl:At(p, name, (i + 1) / 10))
                assert(turn < 0.3, name .. turn)
            end
        end
        "#,
    );
}

#[test]
fn animation_tracks() {
    let mut s = Stage::new();
    s.run(
        r#"
        local rig = Instance.new("Model", workspace)
        local j = Instance.new("Motor6D", rig)
        j.Name = "Shoulder"
        local tl = Timeline.new()
        tl:Key(j, "Transform", 0, CFrame.new(), "Linear"):Key(j, "Transform", 1, CFrame.new(0, 2, 0)):Marker(0.5, "Hit", "left")
        local controller = Instance.new("AnimationController", rig)
        local track = controller:LoadAnimation(tl:ToAnimation("Hit"))
        assert(track.Length == 1 and track.Parent.ClassName == "Animator" and not track.IsPlaying)
        local hit, stopped, ended
        track:GetMarkerReachedSignal("Hit"):Connect(function(v) hit = v .. string.format("%.2f", time()) end)
        track.Stopped:Connect(function() stopped = time() end)
        track.Ended:Connect(function() ended = time() end)
        track:Play(0.2)
        assert(track.IsPlaying and track.WeightCurrent == 0)
        task.wait(0.1)
        assert(math.abs(track.WeightCurrent - 0.5) < 0.01 and math.abs(track.TimePosition - 0.1) < 1e-6, track.WeightCurrent)
        track:AdjustSpeed(2)
        assert(#controller:GetPlayingAnimationTracks() == 1)
        task.wait(0.2)
        assert(track.WeightCurrent == 1 and math.abs(track.TimePosition - 0.5) < 1e-5)
        task.wait(0.4)
        assert(not track.IsPlaying and hit == "left0.30" and stopped and ended > stopped, tostring(hit))
        track.Looped = true
        track:Play(0)
        task.wait(1.1)
        assert(track.IsPlaying and math.abs(track.TimePosition - 0.1) < 1e-4)
        track:Stop(0)
        "#,
    )
    .unwrap();
    s.steps(20).unwrap();
    {
        let shared = s.shared();
        let clip = shared.assets.clips.values().next().unwrap();
        assert_eq!(
            (
                clip.duration,
                clip.tracks.len(),
                clip.tracks[0].target.as_str()
            ),
            (1.0, 2, "Shoulder")
        );
        assert!((clip.tracks[0].values[30].y - 1.0).abs() < 1e-5);
    }
    s.steps(50).unwrap();
}

#[test]
fn keyframe_sequences() {
    pass(
        r#"
        local seq = Instance.new("KeyframeSequence")
        for i, y in { 0, 3 } do
            local k = Instance.new("Keyframe", seq)
            k.Time = i - 1
            local root = Instance.new("Pose", k)
            root.Name, root.Weight = "Root", 0
            local pose = Instance.new("Pose", root)
            pose.Name, pose.CFrame, pose.Weight = "Arm", CFrame.new(0, y, 0), 1
        end
        local a = Instance.new("Animation")
        a.AnimationId = game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(seq)
        local h = Instance.new("Humanoid")
        assert(h:LoadAnimation(a).Length == 1)
        assert(not pcall(function() a.AnimationId = "wrong" end))
        "#,
    );
}

#[test]
fn keyframe_sequences_keep_easing_loop_and_priority() {
    let s = pass(
        r#"
        local seq = Instance.new("KeyframeSequence")
        seq.Loop, seq.Priority = true, Enum.AnimationPriority.Movement
        for i, style in { "Constant", "Bounce", "Linear" } do
            local k = Instance.new("Keyframe", seq)
            k.Time = i - 1
            local pose = Instance.new("Pose", k)
            pose.Name, pose.CFrame, pose.Weight = "Arm", CFrame.new(0, i, 0), 1
            pose.EasingStyle = Enum.PoseEasingStyle[style]
            pose.EasingDirection = Enum.PoseEasingDirection.Out
        end
        local a = Instance.new("Animation")
        a.AnimationId = game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(seq)
        local h = Instance.new("Humanoid", workspace)
        local played = 0
        h.AnimationPlayed:Connect(function() played += 1 end)
        local track = h:LoadAnimation(a)
        assert(track.Looped and track.Priority == Enum.AnimationPriority.Movement)
        track:Play()
        task.wait()
        assert(played == 1)
        "#,
    );
    let shared = s.shared();
    let clip = shared.assets.clips.values().next().unwrap();
    let (times, values) = (&clip.tracks[0].times, &clip.tracks[0].values);
    // Constant: stays at 1 until just before second 1. Bounce: sampled 60 times.
    assert!(times[1] > 0.99 && values[1].y == 1.0 && values[2].y == 2.0);
    assert_eq!(times.len(), 2 + 60 + 1);
    assert!(
        values[3..60].windows(2).any(|w| w[1].y < w[0].y),
        "bouncing"
    );
}

#[test]
fn sound_loops_loads_and_starts_from_place() {
    let f = Folder::new("cycle", &[("a.wav", &wav(1))]);
    let mut s = f.stage();
    s.run(
        r#"
        local a = Instance.new("Sound", workspace)
        local loops, loaded = 0, false
        a.DidLoop:Connect(function() loops += 1 end)
        task.spawn(function() a.Loaded:Wait() loaded = true end)
        task.wait(0.1)
        assert(not loaded)
        a.SoundId, a.Looped, a.PlaybackSpeed = "a.wav", true, 2
        a:Play()
        task.wait(1.1)
        a.Volume = 0.1
        task.wait(0.5)
        assert(loaded and loops == 3, loops)
        print("done")
        "#,
    )
    .unwrap();
    s.steps(61).unwrap();
    assert_eq!(s.rt.take_output(), ["done"]);

    let mut s = f.stage();
    {
        let dom = &mut s.shared().dom;
        for (file, playing) in [("a.wav", true), ("a.wav", false), ("hilang.wav", true)] {
            let sound = dom.create("Sound");
            dom.set(sound, "SoundId", Value::String(file.into()));
            dom.set(sound, "Playing", Value::Bool(playing));
            let place = dom.service("SoundService");
            dom.set_parent(sound, Some(place)).unwrap();
        }
    }
    s.rt.run_dom_scripts().unwrap();
    assert_eq!(s.shared().sounds.len(), 1);
    assert!(s.rt.take_output()[0].contains("hilang.wav"));
}

#[test]
fn sound_cues() {
    let f = Folder::new("sound", &[("a.wav", &wav(1)), ("b.wav", &wav(1))]);
    let mut s = f.stage();
    s.run(
        r#"
        local a = Instance.new("Sound", workspace)
        a.SoundId = "a.wav"
        a:Play()
        a.Volume = 0.8
        assert(a.TimeLength == 1 and a.IsPlaying)
        local ended
        a.Ended:Connect(function() ended = time() end)
        task.wait(0.5)
        assert(math.abs(a.TimePosition - 0.5) < 1e-6)
        a.Volume = 0.2
        task.wait(0.6)
        assert(not a.IsPlaying and math.abs(ended - 1) < 1e-6)
        local b = Instance.new("Sound")
        b.SoundId, b.Looped, b.PlaybackSpeed, b.TimePosition = "b.wav", true, 2, 0.25
        b:Play()
        task.wait(0.2)
        b:Pause()
        task.wait(0.1)
        b:Resume()
        task.wait(0.1)
        b:Destroy()
        "#,
    )
    .unwrap();
    s.steps(61).unwrap();
    let shared = s.shared();
    let cues: Vec<_> = shared
        .sounds
        .iter()
        .map(|c| {
            let r = |v: f64| (v * 100.0).round() / 100.0;
            (
                r(c.start),
                c.stop.map(r),
                r(c.offset),
                r(c.volume as f64),
                c.speed,
                c.looped,
            )
        })
        .collect();
    assert_eq!(cues[0], (0.0, Some(0.5), 0.0, 0.8, 1.0, false));
    assert_eq!(cues[1], (0.5, None, 0.5, 0.2, 1.0, false));
    assert_eq!(cues[2], (1.1, Some(1.3), 0.25, 0.5, 2.0, true));
    assert_eq!(cues[3], (1.4, Some(1.5), 0.65, 0.5, 2.0, true));
    assert_eq!(cues.len(), 4);
}

#[test]
fn effects_are_handed_to_the_simulator() {
    let s = pass(
        r#"
        local e = Instance.new("ParticleEmitter", workspace)
        e:Emit(5)
        e:Emit(2.7)
        Instance.new("Trail", workspace):Clear()
        "#,
    );
    let shared = s.shared();
    let ws = shared
        .dom
        .child_of_class(shared.dom.root(), "Workspace")
        .unwrap();
    let (e, t) = (
        shared.dom.child_of_class(ws, "ParticleEmitter").unwrap(),
        shared.dom.child_of_class(ws, "Trail").unwrap(),
    );
    assert_eq!(shared.dom.number(e, "_Emit", 0.0), 7.0);
    assert!(shared.dom.bool(t, "_Clear", false));
}
