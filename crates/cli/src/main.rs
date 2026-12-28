//! `panggung`: plays Roblox-style scenes without a window and records them to MP4.

mod args;
mod cancel;
mod check;
mod docs;
mod mcp;
mod project;
mod record;
mod scene;
#[cfg(test)]
mod testing;
mod tree;

use args::{Args, Flags};
use panggung_core::{Error, Result};
use panggung_video::Quality;
use record::{Look, Progress, Recorded, Request};
use scene::{Log, Settings};
use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The instance tree and the XML library recurse deeper than the main Windows stack (1 MB) allows.
const STACK: usize = 64 << 20;

const HELP: &str = "\
panggung - play Roblox-style Luau scenes without a window, record to MP4

Usage: panggung <command> [arguments]

  new <folder>                    create an empty project
  check <scene>                   run without a GPU, report errors and problems
  shot <scene> --time 3.2 -o check.png
                                  save an image at a given second
  record <scene> -o video.mp4     record to MP4 (720p, 30 fps)
  tree <file>                     show the contents of a Roblox file, GLB, or scene
  convert <in> <out>              convert .luau .glb .rbx* to .rbxlx .rbxl .rbxm .rbxmx
  docs [topic]                    API reference for AI and humans
  mcp [folder]                    MCP server over stdio for AI agents
  info                            GPU, encoder, and version

A scene is a .luau, .rbxlx, or .rbxl file. Details: panggung <command> --help
";

struct Command {
    name: &'static str,
    flags: Flags,
    help: &'static str,
    run: fn(&Args) -> Result<ExitCode>,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "new",
        flags: &[],
        help: "\
panggung new <folder>

Create an empty project: a main.luau with a minimal skeleton, and an assets folder.
A folder that already contains main.luau is refused.
",
        run: new,
    },
    Command {
        name: "check",
        flags: &[("json", false), ("fps", true), ("size", true), ("to", true)],
        help: "\
panggung check <scene> [--json] [--fps 30] [--size 1280x720] [--to seconds]

Run the scene to the end without a GPU. Reports script errors with line numbers, warnings,
duration, object counts, and problems that can be computed: objects going through the floor,
the camera inside an object, no light, an empty screen, characters that are never visible,
jumping motion, falling objects.

  --json   output for programs and AI
  --to     stop at this second

Exit code 1 when there are script errors; problems and warnings do not change it.
",
        run: run_check,
    },
    Command {
        name: "shot",
        flags: &[
            ("time", true),
            ("out", true),
            ("size", true),
            ("fps", true),
            ("msaa", true),
            ("motion-blur", true),
        ],
        help: "\
panggung shot <scene> --time 3.2 [--time 5 ...] -o check.png

Run the scene up to that second and save the image. With several --time options, the second is
added to the file name: check-3.20.png, check-5.00.png.

  --time          second to draw, may be repeated; default 0
  -o, --out       output .png file; default shot.png
  --size          default 1280x720
  --fps           default 30; use the same value as the recording to get exactly the same state
  --msaa          edge smoothing, 1 or 4; default 4
  --motion-blur   samples per frame, 1 = off; default 1
",
        run: run_shot,
    },
    Command {
        name: "record",
        flags: &[
            ("out", true),
            ("fps", true),
            ("size", true),
            ("from", true),
            ("to", true),
            ("motion-blur", true),
            ("msaa", true),
            ("quality", true),
        ],
        help: "\
panggung record <scene> -o video.mp4 [options]

  -o, --out       output .mp4 file; default video.mp4. An old file is replaced only on success
  --fps           default 30
  --size          default 1280x720; width and height must be even
  --from, --to    record only this part, in seconds
  --motion-blur   samples per frame, 1 = off (default); 8 is already smooth but 8 times slower
  --msaa          edge smoothing, 1 or 4; default 4
  --quality       draft, high (default), or max

The length of the video follows Stage.Duration or Stage:Finish() in the script. Needs ffmpeg 4.4
or newer. Ctrl+C cancels without leaving a file behind.
",
        run: run_record,
    },
    Command {
        name: "tree",
        flags: &[("json", false), ("props", false), ("depth", true)],
        help: "\
panggung tree <file> [--json] [--props] [--depth N]

Show the instance tree inside a .rbxlx .rbxl .rbxm .rbxmx .glb .gltf, or a .luau scene at second 0.

  --props   include properties and attributes (@name)
  --depth   depth; default everything
",
        run: run_tree,
    },
    Command {
        name: "convert",
        flags: &[],
        help: "\
panggung convert <in> <out>

In: .rbxlx .rbxl .rbxm .rbxmx .glb .gltf .luau. Out: .rbxlx .rbxl .rbxm .rbxmx.
Experimental: meshes from a GLB do not show up in Roblox Studio yet.
Meshes, textures, and clips from a GLB are not copied: the output points to the GLB, so keep both
in the same folder. Meshes and clips made by scripts are not saved.
",
        run: run_convert,
    },
    Command {
        name: "docs",
        flags: &[],
        help: "\
panggung docs [topic]

Without a topic: the list of topics. \"all\" shows the whole reference.
",
        run: |args| {
            args.at_most(1)?;
            print(&docs::docs(args.plain.first().map(String::as_str))?);
            Ok(ExitCode::SUCCESS)
        },
    },
    Command {
        name: "mcp",
        flags: &[],
        help: "\
panggung mcp [folder]

MCP server over stdio. All tools are limited to that folder; default: the working folder.
Example for Claude Code: claude mcp add panggung -- panggung mcp C:/path/to/project
",
        run: |args| {
            args.at_most(1)?;
            let folder = args.plain.first().map_or(".", String::as_str);
            mcp::serve(Path::new(folder))?;
            Ok(ExitCode::SUCCESS)
        },
    },
    Command {
        name: "info",
        flags: &[],
        help: "\
panggung info

Show the version, GPU, ffmpeg, and the encoder that will be used.
",
        run: info,
    },
];

fn main() -> ExitCode {
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(run);
    match thread.map(|t| t.join()) {
        Ok(Ok(code)) => code,
        // Rust has already written the panic message to stderr.
        Ok(Err(_)) => ExitCode::from(101),
        Err(e) => {
            eprintln!("Error: the main thread could not be created: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> ExitCode {
    let list: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match dispatch(&list) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(list: &[String]) -> Result<ExitCode> {
    let is_help = |a: &String| a == "--help" || a == "-h";
    let Some(name) = list.first() else {
        print(HELP);
        return Ok(ExitCode::SUCCESS);
    };
    if is_help(name) || name == "help" {
        let about = list
            .get(1)
            .and_then(|n| COMMANDS.iter().find(|c| c.name == n));
        print(about.map_or(HELP, |c| c.help));
        return Ok(ExitCode::SUCCESS);
    }
    if name == "--version" || name == "-V" {
        print(concat!("panggung ", env!("CARGO_PKG_VERSION"), "\n"));
        return Ok(ExitCode::SUCCESS);
    }
    let command = COMMANDS.iter().find(|c| c.name == name).ok_or_else(|| {
        Error::new(format!(
            "There is no command \"{name}\". See panggung --help"
        ))
    })?;
    if list[1..].iter().any(is_help) {
        print(command.help);
        return Ok(ExitCode::SUCCESS);
    }
    let args = Args::parse(&list[1..], command.flags)?;
    (command.run)(&args)
}

/// Like `print!`, but does not panic when the reader has closed the pipe (for example `| head`).
fn print(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

pub fn settings(fps: u32, size: (u32, u32)) -> Result<Settings> {
    if !(1..=1000).contains(&fps) {
        return Err(Error::new(format!("fps must be 1 to 1000, not {fps}")));
    }
    Ok(Settings { fps, size })
}

pub fn look(msaa: u32, blur: u32) -> Result<Look> {
    if !(1..=64).contains(&blur) {
        return Err(Error::new(format!(
            "motion blur must be 1 to 64, not {blur}"
        )));
    }
    Ok(Look { msaa, blur })
}

pub fn quality(name: &str) -> Result<Quality> {
    match name {
        "draft" => Ok(Quality::Draft),
        "high" => Ok(Quality::High),
        "max" => Ok(Quality::Max),
        _ => Err(Error::new(format!(
            "Unknown quality \"{name}\". Choices: draft, high, max"
        ))),
    }
}

fn settings_of(args: &Args) -> Result<Settings> {
    let default = Settings::default();
    settings(
        args.number("fps")?.unwrap_or(default.fps),
        args.text("size").map_or(Ok(default.size), args::size)?,
    )
}

fn look_of(args: &Args) -> Result<Look> {
    look(
        args.number("msaa")?.unwrap_or(4),
        args.number("motion-blur")?.unwrap_or(1),
    )
}

/// Script errors, warnings, and output to show once the work is done.
pub fn notes(log: &Log) -> String {
    let mut out = String::new();
    for e in &log.errors {
        let _ = writeln!(out, "Script error [{:.2}s]: {}", e.time, e.message);
    }
    for w in &log.warnings {
        let _ = writeln!(out, "Warning: {w}");
    }
    for line in &log.output {
        let _ = writeln!(out, "Script: {line}");
    }
    out
}

pub fn summary(made: &Recorded) -> String {
    let r = &made.report;
    let took = made.elapsed.as_secs_f64();
    let mut out = format!(
        "{}\n{:.2} seconds of video, {} frames, {:.1} MB. Finished in {took:.1} seconds ({:.2}x real time)\nGPU {}, encoder {}\n",
        r.path.display(),
        r.duration,
        r.frames,
        r.bytes as f64 / 1e6,
        r.duration / took.max(1e-6),
        made.gpu,
        r.encoder,
    );
    out.push_str(&notes(&made.player.log));
    out
}

fn new(args: &Args) -> Result<ExitCode> {
    args.at_most(1)?;
    let main = project::create(&args.path(0, "project folder name")?)?;
    print(&format!(
        "{} created\nCheck it with: panggung check \"{0}\"\n",
        main.display()
    ));
    Ok(ExitCode::SUCCESS)
}

fn run_check(args: &Args) -> Result<ExitCode> {
    args.at_most(1)?;
    let checked = check::check(
        &args.path(0, "scene file")?,
        settings_of(args)?,
        args.number("to")?,
        |_, _| {},
    )?;
    print(&if args.has("json") {
        format!("{:#}\n", checked.json())
    } else {
        checked.text()
    });
    Ok(if checked.ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn run_shot(args: &Args) -> Result<ExitCode> {
    args.at_most(1)?;
    let scene = args.path(0, "scene file")?;
    let out = PathBuf::from(args.text("out").unwrap_or("shot.png"));
    if scene::extension(&out) != "png" {
        return Err(Error::new(format!(
            "The image name must end in .png, not {}",
            out.display()
        )));
    }
    let mut times = args
        .all("time")
        .map(|t| {
            t.parse()
                .map_err(|_| Error::new(format!("--time needs seconds, not \"{t}\"")))
        })
        .collect::<Result<Vec<f64>>>()?;
    if times.is_empty() {
        times.push(0.0);
    }
    let (shots, player) = record::shots(
        &scene,
        &times,
        settings_of(args)?,
        look_of(args)?,
        |_, _| {},
    )?;
    let many = times.len() > 1;
    let digits = digits(&shots.iter().map(|s| s.time).collect::<Vec<_>>());
    for shot in shots {
        let path = if many {
            let stem = out.file_stem().unwrap_or_default().to_string_lossy();
            out.with_file_name(format!("{stem}-{:.digits$}.png", shot.time))
        } else {
            out.clone()
        };
        let fail = |e| Error::new(format!("{} could not be written: {e}", path.display()));
        if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder).map_err(fail)?;
        }
        std::fs::write(&path, shot.png).map_err(fail)?;
        print(&format!(
            "{} (second {:.digits$})\n",
            path.display(),
            shot.time
        ));
    }
    eprint!("{}", notes(&player.log));
    Ok(ExitCode::SUCCESS)
}

/// Number of decimals (from 2) so that different times never get the same file name.
fn digits(times: &[f64]) -> usize {
    (2..9)
        .find(|n| {
            let mut names: Vec<_> = times.iter().map(|t| format!("{t:.n$}")).collect();
            names.sort();
            names.windows(2).all(|w| w[0] != w[1])
        })
        .unwrap_or(9)
}

fn run_record(args: &Args) -> Result<ExitCode> {
    args.at_most(1)?;
    let request = Request {
        scene: args.path(0, "scene file")?,
        out: args.text("out").unwrap_or("video.mp4").into(),
        settings: settings_of(args)?,
        from: args.number("from")?.unwrap_or(0.0),
        to: args.number("to")?,
        look: look_of(args)?,
        quality: quality(args.text("quality").unwrap_or("high"))?,
    };
    cancel::on_interrupt(|| eprintln!("\nCancelling..."))?;
    let mut meter = Meter::new();
    let made = record::record(&request, |p| meter.show(p))?;
    meter.close();
    print(&summary(&made));
    Ok(ExitCode::SUCCESS)
}

/// Progress line on stderr: overwritten in a terminal, sparse and whole when read by a program.
struct Meter {
    last: Option<Instant>,
    stage: &'static str,
    header: bool,
    terminal: bool,
}

impl Meter {
    fn new() -> Self {
        Self {
            last: None,
            stage: "",
            header: false,
            terminal: std::io::stderr().is_terminal(),
        }
    }

    fn show(&mut self, p: &Progress) {
        let every = Duration::from_millis(if self.terminal { 200 } else { 5000 });
        if self.stage == p.stage && self.last.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        if !self.header && !p.gpu.is_empty() {
            if self.terminal && self.last.is_some() {
                eprintln!();
            }
            eprintln!("GPU {}, encoder {}", p.gpu, p.encoder);
            self.header = true;
        }
        (self.last, self.stage) = (Some(Instant::now()), p.stage);
        if p.stage != record::RECORDING {
            let mut line = p.stage.to_string();
            match p.total {
                Some(total) if p.done < total => {
                    let _ = write!(line, ", frame {}/{total}", p.done);
                }
                _ => {
                    let _ = write!(line, ", {:.0} seconds", p.elapsed.as_secs_f64());
                }
            }
            return self.put(&line);
        }
        let mut line = format!("frame {}", p.done);
        if let Some(total) = p.total.filter(|t| *t > 0) {
            let left = p.elapsed.as_secs_f64() / p.done.max(1) as f64
                * total.saturating_sub(p.done) as f64;
            let _ = write!(
                line,
                "/{total} ({:.0}%), {left:.0} seconds left",
                p.done as f64 * 100.0 / total as f64
            );
        }
        let _ = write!(line, ", {:.2}x real time", p.speed());
        self.put(&line);
    }

    fn put(&self, line: &str) {
        if self.terminal {
            eprint!("\r{line:<70}");
        } else {
            eprintln!("{line}");
        }
    }

    fn close(&self) {
        if self.terminal && self.last.is_some() {
            eprintln!();
        }
    }
}

fn run_tree(args: &Args) -> Result<ExitCode> {
    args.at_most(1)?;
    let path = args.path(0, "file to view")?;
    let shape = tree::Shape {
        depth: args.number("depth")?.unwrap_or(usize::MAX),
        props: args.has("props"),
    };
    if args.has("json") {
        print(&format!("{:#}\n", tree::json(&path, shape)?));
    } else {
        let (text, warnings) = tree::text(&path, shape)?;
        print(&text);
        warnings.iter().for_each(|w| eprintln!("Warning: {w}"));
    }
    Ok(ExitCode::SUCCESS)
}

fn run_convert(args: &Args) -> Result<ExitCode> {
    args.at_most(2)?;
    let (from, to) = (args.path(0, "source file")?, args.path(1, "output file")?);
    let warnings = tree::convert(&from, &to)?;
    warnings.iter().for_each(|w| eprintln!("Warning: {w}"));
    print(&format!("{} saved\n", to.display()));
    Ok(ExitCode::SUCCESS)
}

/// A failing part does not hide the others: this command exists to track down problems.
fn info(args: &Args) -> Result<ExitCode> {
    args.at_most(0)?;
    let Settings { fps, size } = Settings::default();
    let gpu = record::gpu();
    let video = panggung_video::probe(size, fps, Quality::High);
    let mut out = format!(
        "panggung {} ({} {})\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = match &gpu {
        Ok(name) => writeln!(out, "GPU      {name}"),
        Err(e) => writeln!(out, "GPU      failed: {e}"),
    };
    let _ = match &video {
        Ok((version, encoder)) => writeln!(out, "Encoder  {encoder}\nffmpeg   {version}"),
        Err(e) => writeln!(out, "Encoder  failed: {e}"),
    };
    print(&out);
    Ok(if gpu.is_ok() && video.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn shot_names_stay_apart() {
        assert_eq!(super::digits(&[1.0, 3.2]), 2);
        assert_eq!(super::digits(&[240.0 / 240.0, 241.0 / 240.0]), 3);
    }
}
