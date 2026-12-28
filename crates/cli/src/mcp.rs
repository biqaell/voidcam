//! MCP server over stdio: one JSON-RPC 2.0 message per line. stdout carries only the protocol.
//!
//! One thread reads stdin so that `ping` and cancellation are still served while the main thread
//! runs a long tool such as `record`.

use crate::project::Project;
use crate::record::{Look, Request};
use crate::scene::Settings;
use crate::{args, cancel, check, docs, record, tree};
use panggung_core::{Error, Result};
use serde_json::{Value as Json, json};
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

/// Newest first.
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_SHOTS: usize = 8;
/// Text limit for one reply, so it does not fill the AI's context.
const MAX_TEXT: usize = 100_000;

const INSTRUCTIONS: &str = "panggung plays Roblox-style Luau scripts without Roblox Studio and records them to MP4. Before writing a scene, call docs with the topics \"start\" and \"limits\". Workflow: write_file main.luau, check until clean, shot at a few points in time and look at the images, fix, and only then record. All paths are relative to the project folder.";

type Failure = (i64, String);

enum Work {
    Call { id: Json, params: Json },
    Quit,
}

#[derive(Default)]
struct Progress {
    running: Option<Json>,
    cancelled: HashSet<String>,
    quit: bool,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Progress>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn quit(&self) {
        self.lock().quit = true;
        cancel::ask(true);
    }

    /// Done while holding the lock so that a cancellation does not hit the next request.
    fn begin(&self, id: &Json) -> bool {
        let mut p = self.lock();
        if p.quit || p.cancelled.remove(&id.to_string()) {
            return false;
        }
        p.running = Some(id.clone());
        cancel::ask(false);
        true
    }

    /// True while the reply is still awaited.
    fn end(&self, id: &Json) -> bool {
        let mut p = self.lock();
        p.running = None;
        !p.cancelled.remove(&id.to_string())
    }

    fn cancel(&self, id: &Json) {
        let mut p = self.lock();
        p.cancelled.insert(id.to_string());
        if p.running.as_ref() == Some(id) {
            cancel::ask(true);
        }
    }
}

pub fn serve(folder: &Path) -> Result<()> {
    let project = Project::open(folder)?;
    let shared = Shared::default();
    let (tx, rx) = mpsc::channel();
    {
        let (shared, tx) = (shared.clone(), tx.clone());
        cancel::on_interrupt(move || {
            shared.quit();
            let _ = tx.send(Work::Quit);
        })?;
    }
    eprintln!("panggung mcp: project folder {}", project.root().display());
    {
        let shared = shared.clone();
        std::thread::spawn(move || {
            let mut input = std::io::stdin().lock();
            let mut line = vec![];
            while matches!(input.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                for answer in receive(&line, &shared, &tx) {
                    send(&answer);
                }
                line.clear();
            }
            // The client closed the connection.
            shared.quit();
            let _ = tx.send(Work::Quit);
        });
    }
    while let Ok(Work::Call { id, params }) = rx.recv() {
        if !shared.begin(&id) {
            continue;
        }
        let answer = answer(&project, &id, &params, &mut send);
        if shared.end(&id) {
            send(&answer);
        }
    }
    Ok(())
}

fn send(message: &Json) {
    let mut out = std::io::stdout().lock();
    // A client that has gone away shows up as a closed stdin.
    let _ = writeln!(out, "{message}").and_then(|()| out.flush());
}

fn error(id: &Json, (code, message): Failure) -> Json {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn result(id: &Json, result: Json) -> Json {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Process one line; replies that do not need a tool are returned immediately.
fn receive(line: &[u8], shared: &Shared, work: &mpsc::Sender<Work>) -> Vec<Json> {
    if line.trim_ascii().is_empty() {
        return vec![];
    }
    let Ok(message) = serde_json::from_slice::<Json>(line) else {
        return vec![error(&Json::Null, (-32700, "Invalid JSON".into()))];
    };
    match message {
        // Batches exist only in protocol 2025-03-26; the replies may be sent one by one.
        Json::Array(list) if !list.is_empty() => list
            .iter()
            .filter_map(|m| handle(m, shared, work))
            .collect(),
        other => handle(&other, shared, work).into_iter().collect(),
    }
}

fn handle(message: &Json, shared: &Shared, work: &mpsc::Sender<Work>) -> Option<Json> {
    let method = message["method"].as_str();
    let params = &message["params"];
    let id = match message.get("id") {
        Some(id) if id.is_string() || id.is_number() => id,
        None if method.is_some() => {
            if method == Some("notifications/cancelled") {
                shared.cancel(&params["requestId"]);
            }
            return None;
        }
        _ => return Some(error(&Json::Null, (-32600, "Invalid request".into()))),
    };
    let Some(method) = method else {
        // A reply to a request of ours; this server never asks anything.
        let reply = message.get("result").or(message.get("error"));
        return reply
            .is_none()
            .then(|| error(id, (-32600, "Request without a method".into())));
    };
    Some(match method {
        "initialize" => result(id, hello(params)),
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !tools().iter().any(|t| t["name"] == name) {
                return Some(error(id, (-32602, format!("There is no tool \"{name}\""))));
            }
            let call = Work::Call {
                id: id.clone(),
                params: params.clone(),
            };
            if work.send(call).is_ok() {
                return None;
            }
            error(id, (-32603, "The server is shutting down".into()))
        }
        other => error(id, (-32601, format!("There is no method \"{other}\""))),
    })
}

fn hello(params: &Json) -> Json {
    let wanted = params["protocolVersion"].as_str().unwrap_or_default();
    let version = PROTOCOLS
        .iter()
        .find(|p| **p == wanted)
        .unwrap_or(&PROTOCOLS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "panggung", "title": "panggung", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn tools() -> Vec<Json> {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let number = |about: &str| json!({ "type": "number", "description": about, "minimum": 0 });
    let whole = |about: &str, max: u32| json!({ "type": "integer", "description": about, "minimum": 1, "maximum": max });
    let scene = || text("A .luau, .rbxlx, or .rbxl scene, for example main.luau");
    let size = || text("Width x height in pixels; default 1280x720");
    let fps = || whole("Frames per second; default 30", 240);
    let msaa =
        || json!({ "type": "integer", "enum": [1, 4], "description": "Edge smoothing; default 4" });
    let blur = || {
        whole(
            "Motion blur samples per frame; 1 = off (default). 8 is already smooth but takes 8 times longer",
            64,
        )
    };
    let tool = |name: &str, about: &str, required: &[&str], reads: bool, properties: Json| {
        json!({
            "name": name,
            "description": about,
            "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
            "annotations": { "readOnlyHint": reads, "openWorldHint": false },
        })
    };
    vec![
        tool(
            "docs",
            "Luau API reference and how panggung works. Without a topic: the list of topics.",
            &[],
            true,
            json!({ "topic": text("Topic name, or \"all\"") }),
        ),
        tool(
            "check",
            "Run the whole scene without a GPU. Reports script errors with line numbers, warnings, duration, object counts, and problems such as parts going through the floor, the camera inside an object, an empty screen, or jumping motion.",
            &["scene"],
            // Synth.Save inside a script writes to the synth/ folder.
            false,
            json!({ "scene": scene(), "fps": fps(), "size": size(), "to": number("Stop at this second") }),
        ),
        tool(
            "shot",
            "Render the scene at one or more points in time and return the images as PNG so you can look at them.",
            &["scene", "times"],
            false,
            json!({
                "scene": scene(),
                "times": { "type": "array", "items": { "type": "number", "minimum": 0 }, "minItems": 1, "maxItems": MAX_SHOTS, "description": "The seconds to render" },
                "size": size(), "fps": fps(), "msaa": msaa(), "motion_blur": blur(),
            }),
        ),
        tool(
            "record",
            "Record the scene to an MP4 video (H.264, with sound).",
            &["scene", "out"],
            false,
            json!({
                "scene": scene(),
                "out": text("Output .mp4 file, for example video.mp4"),
                "size": size(), "fps": fps(), "msaa": msaa(), "motion_blur": blur(),
                "from": number("Start from this second"),
                "to": number("Stop at this second"),
                "quality": { "type": "string", "enum": ["draft", "high", "max"], "description": "Default high" },
            }),
        ),
        tool(
            "tree",
            "The instance tree inside a Roblox file, a GLB/glTF, or a .luau scene at second 0.",
            &["file"],
            false,
            json!({ "file": text("The file to view"), "depth": whole("Depth; default 6", 400), "props": { "type": "boolean", "description": "Include properties and attributes" } }),
        ),
        tool(
            "convert",
            "Convert a Roblox file, GLB, or .luau scene to .rbxlx, .rbxl, .rbxm, or .rbxmx.",
            &["from", "to"],
            false,
            json!({ "from": text("Source file"), "to": text("Output file; overwritten if it already exists") }),
        ),
        tool(
            "read_file",
            "Read a text file in the project folder, or list the contents of a folder.",
            &["path"],
            true,
            json!({ "path": text("Relative path; empty = project folder") }),
        ),
        tool(
            "write_file",
            "Write a text file in the project folder. An existing file is overwritten, folders are created as needed.",
            &["path", "content"],
            false,
            json!({ "path": text("Relative path, for example main.luau"), "content": text("The full file contents") }),
        ),
    ]
}

/// Run a tool. A tool failure is a normal result with `isError`, so the AI can read it.
fn answer(project: &Project, id: &Json, params: &Json, notify: &mut dyn FnMut(&Json)) -> Json {
    let token = &params["_meta"]["progressToken"];
    let mut report = |done: f64, total: Option<f64>, message: String| {
        if token.is_null() {
            return;
        }
        let mut params = json!({ "progressToken": token, "progress": done, "message": message });
        if let Some(total) = total {
            params["total"] = total.into();
        }
        notify(&json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": params }));
    };
    let name = params["name"].as_str().unwrap_or_default();
    let input = Input(&params["arguments"]);
    let ran = catch_unwind(AssertUnwindSafe(|| call(project, name, input, &mut report)))
        .unwrap_or_else(|_| Err(Error::new("Something went wrong inside panggung itself; this scene triggered it. Simplify it and try again")));
    let (content, failed) = match ran {
        Ok(content) => (content, false),
        Err(e) => (vec![text(e.0)], true),
    };
    result(id, json!({ "content": content, "isError": failed }))
}

fn text(mut text: String) -> Json {
    if let Some((cut, _)) = text.char_indices().nth(MAX_TEXT) {
        text.truncate(cut);
        text.push_str("\n... (truncated)");
    }
    json!({ "type": "text", "text": text })
}

/// A `check` report that stays valid JSON: the least important lists are shortened first.
fn fitted(mut report: Json) -> String {
    let mut text = format!("{report:#}");
    for name in ["output", "warnings", "problems", "errors"] {
        let full = report[name].as_array().map_or(0, Vec::len);
        while text.chars().count() > MAX_TEXT {
            let Some(list) = report[name].as_array_mut().filter(|l| !l.is_empty()) else {
                break;
            };
            list.truncate(list.len() / 2);
            let left = list.len();
            report["dropped"][name] = (full - left).into();
            text = format!("{report:#}");
        }
    }
    text
}

/// Notify the client at most once per second. The protocol requires the number to keep rising, even
/// when one stage runs for a long time without a new frame.
fn paced<'a>(report: &'a mut Report) -> impl FnMut(u64, Option<u64>, &str) + 'a {
    let mut last: Option<Instant> = None;
    let mut shown = -1.0f64;
    move |done, total, message| {
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        last = Some(Instant::now());
        shown = (done as f64).max(shown + 0.001);
        let total = total.map(|t| (t as f64).max(shown));
        report(shown, total, message.into());
    }
}

#[derive(Clone, Copy)]
struct Input<'a>(&'a Json);

impl<'a> Input<'a> {
    fn get<T>(self, name: &str, want: &str, read: fn(&'a Json) -> Option<T>) -> Result<Option<T>> {
        match self.0.get(name) {
            None | Some(Json::Null) => Ok(None),
            Some(v) => read(v)
                .map(Some)
                .ok_or_else(|| Error::new(format!("Argument \"{name}\" must be {want}"))),
        }
    }

    fn text(self, name: &str) -> Result<Option<&'a str>> {
        self.get(name, "text", Json::as_str)
    }

    fn need(self, name: &str) -> Result<&'a str> {
        self.text(name)?
            .ok_or_else(|| Error::new(format!("Argument \"{name}\" is required")))
    }

    fn number(self, name: &str) -> Result<Option<f64>> {
        self.get(name, "a number", Json::as_f64)
    }

    fn whole(self, name: &str, default: u32) -> Result<u32> {
        let found = self.get(name, "an integer", |v| u32::try_from(v.as_u64()?).ok())?;
        Ok(found.unwrap_or(default))
    }

    fn settings(self) -> Result<Settings> {
        let default = Settings::default();
        let fps = self.whole("fps", default.fps)?;
        let size = self.text("size")?.map_or(Ok(default.size), args::size)?;
        crate::settings(fps, size)
    }

    fn look(self) -> Result<Look> {
        crate::look(self.whole("msaa", 4)?, self.whole("motion_blur", 1)?)
    }
}

type Report<'a> = dyn FnMut(f64, Option<f64>, String) + 'a;

fn call(project: &Project, name: &str, input: Input, report: &mut Report) -> Result<Vec<Json>> {
    let done = |s: String| Ok(vec![text(s)]);
    match name {
        "docs" => done(docs::docs(input.text("topic")?)?),
        "check" => {
            let scene = project.path(input.need("scene")?)?;
            let mut tell = paced(report);
            let checked = check::check(
                &scene,
                input.settings()?,
                input.number("to")?,
                |frame, end| tell(frame, end, "checking the scene"),
            )?;
            done(fitted(checked.json()))
        }
        "shot" => shot(project, input, report),
        "record" => {
            let request = Request {
                scene: project.path(input.need("scene")?)?,
                out: project.output(input.need("out")?)?,
                settings: input.settings()?,
                from: input.number("from")?.unwrap_or(0.0),
                to: input.number("to")?,
                look: input.look()?,
                quality: crate::quality(input.text("quality")?.unwrap_or("high"))?,
            };
            let mut tell = paced(report);
            let made = record::record(&request, |p| {
                // Counted from the start of the scene so it does not go backwards when recording
                // begins at `from`.
                let end = p.total.map(|t| p.frame + t.saturating_sub(p.done));
                if p.stage == record::RECORDING {
                    let message = format!("{}, {:.2}x real time", p.stage, p.speed());
                    tell(p.frame, end, &message);
                } else {
                    tell(p.frame, None, p.stage);
                }
            })?;
            done(crate::summary(&made))
        }
        "tree" => {
            let file = project.path(input.need("file")?)?;
            let shape = tree::Shape {
                depth: input.whole("depth", 6)? as usize,
                props: input
                    .get("props", "true or false", Json::as_bool)?
                    .unwrap_or(false),
            };
            let (mut found, warnings) = tree::text(&file, shape)?;
            for w in warnings {
                found.push_str(&format!("Warning: {w}\n"));
            }
            done(found)
        }
        "convert" => {
            let from = project.path(input.need("from")?)?;
            let to = project.output(input.need("to")?)?;
            let mut lines = tree::convert(&from, &to)?;
            lines.insert(0, format!("Saved to {}", to.display()));
            done(lines.join("\n"))
        }
        "read_file" => done(project.read(input.need("path")?)?),
        "write_file" => {
            let (path, content) = (input.need("path")?, input.need("content")?);
            project.write(path, content)?;
            done(format!("{path} saved ({} bytes)", content.len()))
        }
        other => Err(Error::new(format!("There is no tool \"{other}\""))),
    }
}

fn shot(project: &Project, input: Input, report: &mut Report) -> Result<Vec<Json>> {
    let scene = project.path(input.need("scene")?)?;
    let times = input
        .get("times", "a list of numbers", |v| {
            v.as_array()?
                .iter()
                .map(Json::as_f64)
                .collect::<Option<Vec<_>>>()
        })?
        .filter(|t| (1..=MAX_SHOTS).contains(&t.len()))
        .ok_or_else(|| Error::new(format!("\"times\" must hold 1 to {MAX_SHOTS} numbers")))?;
    let mut tell = paced(report);
    let (shots, player) = record::shots(
        &scene,
        &times,
        input.settings()?,
        input.look()?,
        |frame, end| tell(frame, Some(end), "running the scene"),
    )?;
    let mut out = vec![];
    for s in shots {
        out.push(text(format!("Second {:.2}:", s.time)));
        out.push(
            json!({ "type": "image", "mimeType": "image/png", "data": base64::encode(&s.png) }),
        );
    }
    let notes = crate::notes(&player.log);
    if !notes.is_empty() {
        out.push(text(notes));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Temp;

    fn ask(line: &str) -> (Vec<Json>, Vec<Work>) {
        let (tx, rx) = mpsc::channel();
        let answers = receive(line.as_bytes(), &Shared::default(), &tx);
        (answers, rx.try_iter().collect())
    }

    #[test]
    fn speaks_the_protocol() {
        let (a, _) = ask(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        );
        assert_eq!(a[0]["result"]["protocolVersion"], "2025-06-18");
        let (a, _) = ask(
            r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"1999"}}"#,
        );
        assert_eq!(
            (&a[0]["id"], &a[0]["result"]["protocolVersion"]),
            (&json!("a"), &json!(PROTOCOLS[0]))
        );
        let (a, _) = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let tools = a[0]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 8);
        for t in tools {
            for r in t["inputSchema"]["required"].as_array().unwrap() {
                assert!(
                    t["inputSchema"]["properties"]
                        .get(r.as_str().unwrap())
                        .is_some()
                );
            }
        }
        assert!(
            ask(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .0
                .is_empty()
        );
        assert!(ask("\r\n").0.is_empty());
        let code = |line: &str| ask(line).0[0]["error"]["code"].as_i64().unwrap();
        assert_eq!(code("{broken"), -32700);
        assert_eq!(code(r#"{"id":1}"#), -32600);
        assert_eq!(code("[]"), -32600);
        assert_eq!(code(r#"{"id":1,"method":"apa"}"#), -32601);
        assert_eq!(
            code(r#"{"id":1,"method":"tools/call","params":{"name":"apa"}}"#),
            -32602
        );
        let (a, w) = ask(r#"{"id":1,"method":"tools/call","params":{"name":"docs"}}"#);
        assert!(a.is_empty() && w.len() == 1);
    }

    #[test]
    fn tools_work_inside_the_project_only() {
        let temp = Temp::new();
        let project = Project::open(&temp.0).unwrap();
        let run = |name: &str, arguments: Json| {
            let params = json!({ "name": name, "arguments": arguments });
            let a = answer(&project, &json!(1), &params, &mut |_| {});
            let r = &a["result"];
            (
                r["content"][0]["text"].as_str().unwrap().to_string(),
                r["isError"] == true,
            )
        };
        let source = "Stage.Duration = 0.2\nprint(nil .. 'x')";
        assert!(
            !run(
                "write_file",
                json!({ "path": "main.luau", "content": source })
            )
            .1
        );
        assert_eq!(run("read_file", json!({ "path": "main.luau" })).0, source);
        let (report, failed) = run("check", json!({ "scene": "main.luau" }));
        let report: Json = serde_json::from_str(&report).unwrap();
        assert!(!failed && report["ok"] == false);
        assert!(
            report["errors"][0]["message"]
                .as_str()
                .unwrap()
                .starts_with("main.luau:2:")
        );
        for (name, arguments) in [
            ("check", json!({ "scene": "../main.luau" })),
            ("check", json!({})),
            ("check", json!({ "scene": "main.luau", "fps": "many" })),
            ("record", json!({ "scene": "main.luau", "out": "../a.mp4" })),
            ("shot", json!({ "scene": "main.luau", "times": [] })),
            (
                "convert",
                json!({ "from": "main.luau", "to": ".git/a.rbxm" }),
            ),
            ("write_file", json!({ "path": "a.txt" })),
        ] {
            assert!(run(name, arguments.clone()).1, "{name} {arguments}");
        }
        assert!(run("docs", json!({})).0.contains("start"));
    }

    #[test]
    fn long_reports_stay_valid_json() {
        let small = json!({ "ok": true, "output": ["a"], "problems": [] });
        assert_eq!(fitted(small.clone()), format!("{small:#}"));
        let big = json!({
            "ok": false,
            "errors": [{ "time": 1, "message": "broken" }],
            "output": vec!["x".repeat(50); 5000],
            "problems": [{ "kind": "dark" }],
            "warnings": vec!["y".repeat(1000); 200],
        });
        let text = fitted(big);
        assert!(text.len() <= MAX_TEXT);
        let back: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(back["errors"][0]["message"], "broken");
        assert_eq!(back["problems"][0]["kind"], "dark");
        assert_eq!(back["dropped"]["output"], 5000);
        assert!(back["dropped"]["warnings"].as_u64().unwrap() >= 100);
    }

    #[test]
    fn progress_is_throttled() {
        let mut seen = vec![];
        let mut report = |done: f64, _: Option<f64>, _: String| seen.push(done);
        let mut tell = paced(&mut report);
        tell(5, None, "a");
        tell(6, None, "too fast");
        drop(tell);
        assert_eq!(seen, [5.0]);
    }

    #[test]
    fn cancelling_reaches_the_right_request() {
        let shared = Shared::default();
        shared.cancel(&json!(7));
        assert!(!shared.begin(&json!(7)), "cancelled before it started");
        assert!(shared.begin(&json!(8)) && shared.end(&json!(8)));
        shared.lock().quit = true;
        assert!(!shared.begin(&json!(9)));
    }
}
