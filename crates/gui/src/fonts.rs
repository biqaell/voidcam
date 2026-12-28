//! System fonts: no fonts are bundled, so Roblox font names are mapped to the closest font on this
//! computer.

use crate::Warnings;
use fontdue::{Font, FontSettings};
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};

const MAX_FILE: u64 = 64 << 20;

/// The chosen font; bold and italic are imitated while rasterizing when there is no file for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Face {
    pub font: usize,
    pub bold: bool,
    pub slant: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Request {
    /// A family name ("Gotham") or the path of a .ttf/.otf file in the project folder.
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

#[derive(Default)]
pub struct Fonts {
    pub folder: PathBuf,
    /// File name without extension and punctuation, lowercase -> path.
    index: Option<BTreeMap<String, PathBuf>>,
    loaded: Vec<Font>,
    by_path: HashMap<PathBuf, Option<usize>>,
    faces: HashMap<Request, Option<Face>>,
    spare: HashMap<char, Option<usize>>,
}

const SANS: &[&str] = &[
    "segoeui",
    "helveticaneue",
    "helvetica",
    "arial",
    "liberationsans",
    "notosans",
    "dejavusans",
];

/// Substitutes by style, most similar first.
fn stand_ins(family: &str) -> &'static [&'static str] {
    match family {
        "arial" | "arimo" | "legacy" | "legacyarial" => {
            &["arial", "arimo", "liberationsans", "helvetica"]
        }
        "gotham" | "gothamssm" => &["gotham", "montserrat"],
        "sourcesans" | "sourcesanspro" => &["sourcesanspro", "sourcesans3", "sourcesans"],
        "robotocondensed" | "oswald" => &[
            "arialn",
            "arialnarrow",
            "liberationsansnarrow",
            "dejavusanscondensed",
        ],
        "bangers" | "luckiestguy" | "denkone" => &["impact", "ariblk", "arialblack"],
        "cartoon" | "comicneueangular" | "fredokaone" => {
            &["comic", "comicsansms", "chalkboard", "comicneue"]
        }
        "amaticsc" | "indieflower" | "patrickhand" | "permanentmarker" | "kalam" => &[
            "segoepr",
            "inkfree",
            "bradleyhandbold",
            "noteworthy",
            "comic",
        ],
        "code" | "inconsolata" | "robotomono" | "arcade" | "pressstart2p" => &[
            "consola",
            "menlo",
            "monaco",
            "liberationmono",
            "dejavusansmono",
            "cour",
        ],
        "specialelite" => &["cour", "couriernew", "liberationmono", "dejavusansmono"],
        "antique" | "bodoni" | "garamond" | "merriweather" | "romanantique" | "accanthisadfstd" => {
            &[
                "georgia",
                "times",
                "timesnewroman",
                "liberationserif",
                "dejavuserif",
            ]
        }
        "fantasy" | "balthazar" | "fondamento" | "grenzegotisch" | "creepster" => {
            &["gabriola", "mtcorsva", "papyrus", "georgia"]
        }
        "scifi" | "zekton" | "michroma" | "sarpanch" | "jura" => &["bahnschrift", "eurostile"],
        _ => &[],
    }
}

/// `Enum.Font` -> family, weight, italic.
pub fn enum_font(name: &str) -> Request {
    let mut family = name;
    let mut weight = 400;
    let mut italic = false;
    for (tail, w) in [
        ("Italic", 0),
        ("ExtraBold", 800),
        ("Semibold", 600),
        ("SemiBold", 600),
        ("Bold", 700),
        ("Medium", 500),
        ("Black", 900),
        ("Light", 300),
    ] {
        if let Some(rest) = family.strip_suffix(tail).filter(|r| !r.is_empty()) {
            family = rest;
            if w == 0 {
                italic = true;
            } else {
                weight = w;
            }
        }
    }
    Request {
        family: if family == "Unknown" { "Arial" } else { family }.into(),
        weight,
        italic,
    }
}

/// `FontFace` as text: "family or path[, weight][, Italic]".
pub fn text_font(text: &str) -> Request {
    let mut parts = text.split(',').map(str::trim);
    let first = parts.next().unwrap_or("");
    let family = match first.strip_prefix("rbxasset://fonts/families/") {
        Some(f) => f.trim_end_matches(".json"),
        None => first,
    };
    let mut out = Request {
        family: family.into(),
        weight: 400,
        italic: false,
    };
    for part in parts {
        if part.eq_ignore_ascii_case("italic") {
            out.italic = true;
        } else if let Some(w) = weight(part) {
            out.weight = w;
        }
    }
    out
}

pub fn weight(text: &str) -> Option<u16> {
    Some(match text.to_ascii_lowercase().as_str() {
        "thin" => 100,
        "extralight" => 200,
        "light" => 300,
        "regular" | "normal" => 400,
        "medium" => 500,
        "semibold" => 600,
        "bold" => 700,
        "extrabold" => 800,
        "heavy" | "black" => 900,
        other => other.parse().ok().filter(|w| (1..=1000).contains(w))?,
    })
}

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_file_name(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc"].iter().any(|e| t.ends_with(e))
}

/// Common file name suffixes for a weight, closest first.
fn suffixes(weight: u16, italic: bool) -> &'static [&'static str] {
    match (weight, italic) {
        (0..=350, false) => &["light", "l"],
        (0..=350, true) => &["lightitalic", "li"],
        (351..=450, false) => &[],
        (351..=450, true) => &["italic", "oblique", "it", "i"],
        (451..=550, false) => &["medium"],
        (451..=550, true) => &["mediumitalic", "italic", "oblique", "it", "i"],
        (551..=650, false) => &["semibold", "sb", "demibold", "bold", "bd", "b"],
        (551..=650, true) => &["semiboldi", "bolditalic", "boldoblique", "bi", "z"],
        (651..=750, false) => &["bold", "bd", "b"],
        (651..=750, true) => &["bolditalic", "boldoblique", "bi", "z"],
        (_, false) => &["black", "extrabold", "heavy", "bold", "bd", "b"],
        (_, true) => &[
            "blackitalic",
            "extrabolditalic",
            "bolditalic",
            "boldoblique",
            "bi",
            "z",
        ],
    }
}

/// The best file of one family: (path, needs fake bold, needs fake italic).
fn pick<'a>(
    index: &'a BTreeMap<String, PathBuf>,
    base: &str,
    weight: u16,
    italic: bool,
) -> Option<(&'a Path, bool, bool)> {
    let get = |name: String| index.get(&name).map(PathBuf::as_path);
    // Segoe UI stores two weights under names that do not follow the pattern.
    if base == "segoeui" && weight > 550 && !(651..=750).contains(&weight) {
        let name = if weight < 700 { "seguisb" } else { "seguibl" };
        if let Some(p) = get(format!("{name}{}", if italic { "i" } else { "" })) {
            return Some((p, false, false));
        }
    }
    let find = |weight, italic| {
        suffixes(weight, italic)
            .iter()
            .find_map(|s| get(format!("{base}{s}")))
    };
    let regular = || get(base.into()).or_else(|| get(format!("{base}regular")));
    let bold = weight > 550;
    if let Some(p) = find(weight, italic) {
        return Some((p, false, false));
    }
    if italic {
        if let Some(p) = find(weight, false).filter(|_| bold) {
            return Some((p, false, true));
        }
        if let Some(p) = find(400, true) {
            return Some((p, bold, false));
        }
    }
    regular().map(|p| (p, bold, italic))
}

/// Fonts that usually contain this script.
fn spares(c: char) -> &'static [&'static str] {
    match c as u32 {
        0x3040..=0x30ff | 0x31f0..=0x31ff => &[
            "yugothm",
            "msgothic",
            "meiryo",
            "msyh",
            "hiraginosansgb",
            "notosanscjkregular",
        ],
        0x2e80..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff => &[
            "msyh",
            "simsun",
            "yugothm",
            "pingfang",
            "hiraginosansgb",
            "stheitilight",
            "notosanscjkregular",
            "arialunicode",
        ],
        0x1100..=0x11ff | 0xac00..=0xd7ff => &["malgun", "applesdgothicneo", "notosanscjkregular"],
        0x0900..=0x0dff | 0xa980..=0xa9df => &["nirmala", "notosansjavaneseregular"],
        0x0e00..=0x0eff | 0x1780..=0x17ff => &["leelawui", "thonburi", "notosansthairegular"],
        0x2000..=0x2bff | 0x1f000..=0x1ffff => &[
            "seguisym",
            "seguiemj",
            "applesymbols",
            "dejavusans",
            "notosanssymbols2regular",
            "notosanssymbolsregular",
            "notoemojiregular",
        ],
        _ => &[],
    }
}

fn font_folders() -> Vec<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let mut out = vec![];
    if cfg!(windows) {
        let root = var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        out.push(root.join("Fonts"));
        out.extend(var("LOCALAPPDATA").map(|p| p.join(r"Microsoft\Windows\Fonts")));
    } else {
        for p in [
            "/System/Library/Fonts",
            "/Library/Fonts",
            "/usr/share/fonts",
            "/usr/local/share/fonts",
        ] {
            out.push(p.into());
        }
        if let Some(home) = var("HOME") {
            for p in ["Library/Fonts", ".fonts", ".local/share/fonts"] {
                out.push(home.join(p));
            }
        }
    }
    out
}

fn scan(folder: &Path, depth: u32, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(items) = std::fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<_> = items.flatten().map(|i| i.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if depth > 0 {
                scan(&path, depth - 1, out);
            }
        } else if path.to_str().is_some_and(is_file_name)
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            out.entry(plain(stem)).or_insert(path);
        }
    }
}

impl Fonts {
    pub fn get(&self, font: usize) -> &Font {
        &self.loaded[font]
    }

    fn load(&mut self, path: &Path) -> Result<usize, String> {
        if let Some(known) = self.by_path.get(path) {
            return known.ok_or_else(|| "this font already failed to open".into());
        }
        let read = || {
            let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
            if size > MAX_FILE {
                return Err(format!("it is {} MB, the limit is 64 MB", size >> 20));
            }
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let settings = FontSettings {
                collection_index: 0,
                scale: 80.0,
                load_substitutions: false,
            };
            let font = Font::from_bytes(bytes, settings).map_err(str::to_string)?;
            match font.horizontal_line_metrics(1.0) {
                Some(m) if m.ascent - m.descent > 0.0 => Ok(font),
                _ => Err("its line size is invalid".into()),
            }
        };
        let font = read();
        let at = self.loaded.len();
        self.by_path.insert(path.into(), font.is_ok().then_some(at));
        self.loaded.push(font?);
        Ok(at)
    }

    fn index(&mut self) -> &BTreeMap<String, PathBuf> {
        self.index.get_or_insert_with(|| {
            let mut out = BTreeMap::new();
            for folder in font_folders() {
                scan(&folder, 5, &mut out);
            }
            out
        })
    }

    /// `None` only when this computer has not a single readable font.
    pub fn face(&mut self, want: &Request, warn: &mut Warnings) -> Option<Face> {
        if let Some(known) = self.faces.get(want) {
            return *known;
        }
        let face = self.find(want, warn);
        if face.is_none() {
            warn.once("No system font could be read, so text is not drawn. Put a .ttf file in the project folder and set the FontFile attribute to its path".into());
        }
        self.faces.insert(want.clone(), face);
        face
    }

    fn find(&mut self, want: &Request, warn: &mut Warnings) -> Option<Face> {
        if is_file_name(&want.family) {
            match self.project_file(&want.family) {
                Ok(font) => {
                    return Some(Face {
                        font,
                        bold: want.weight > 550,
                        slant: want.italic,
                    });
                }
                Err(why) => warn.once(format!(
                    "Font \"{}\" cannot be used: {why}. The text uses a system font",
                    want.family
                )),
            }
        }
        let family = plain(&want.family);
        let bases = [family.as_str()]
            .into_iter()
            .chain(stand_ins(&family).iter().copied())
            .chain(SANS.iter().copied());
        for base in bases {
            let found = pick(self.index(), base, want.weight, want.italic)
                .map(|(p, bold, slant)| (p.to_path_buf(), bold, slant));
            if let Some((path, bold, slant)) = found
                && let Ok(font) = self.load(&path)
            {
                return Some(Face { font, bold, slant });
            }
        }
        let any: Vec<_> = self.index().values().cloned().collect();
        any.iter().find_map(|p| self.load(p).ok()).map(|font| Face {
            font,
            bold: want.weight > 550,
            slant: want.italic,
        })
    }

    fn project_file(&mut self, text: &str) -> Result<usize, String> {
        let relative = Path::new(text);
        let inside = !text.contains(':')
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return Err("the path must be relative and inside the project folder".into());
        }
        let folder = if self.folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &self.folder
        };
        let missing = |_| format!("file not found at {}", folder.display());
        let root = folder.canonicalize().map_err(missing)?;
        let path = folder.join(relative).canonicalize().map_err(missing)?;
        if !path.starts_with(root) {
            return Err("the path points outside the project folder".into());
        }
        self.load(&path)
    }

    /// The font and glyph number for a character, with fallbacks when the main font does not have
    /// it.
    pub fn glyph(&mut self, face: Face, c: char, warn: &mut Warnings) -> (Face, u16) {
        let own = self.loaded[face.font].lookup_glyph_index(c);
        if own != 0 || c.is_whitespace() {
            return (face, own);
        }
        let spare = match self.spare.get(&c) {
            Some(known) => *known,
            None => {
                let found = spares(c)
                    .iter()
                    .chain(SANS)
                    .chain(&["tahoma", "arialunicode", "ebrima"])
                    .find_map(|name| {
                        let path = pick(self.index(), name, 400, false)?.0.to_path_buf();
                        let font = self.load(&path).ok()?;
                        self.loaded[font].has_glyph(c).then_some(font)
                    });
                if found.is_none() {
                    warn.once(format!(
                        "Character '{c}' (U+{:04X}) is not in any system font; drawn as a box",
                        c as u32
                    ));
                }
                self.spare.insert(c, found);
                found
            }
        };
        match spare {
            Some(font) => (
                Face { font, ..face },
                self.loaded[font].lookup_glyph_index(c),
            ),
            None => (face, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_names_split_into_family_and_weight() {
        let f = |n| {
            let r = enum_font(n);
            (r.family, r.weight, r.italic)
        };
        assert_eq!(f("GothamBlack"), ("Gotham".into(), 900, false));
        assert_eq!(f("SourceSansSemibold"), ("SourceSans".into(), 600, false));
        assert_eq!(f("SourceSansItalic"), ("SourceSans".into(), 400, true));
        assert_eq!(
            f("BuilderSansExtraBold"),
            ("BuilderSans".into(), 800, false)
        );
        assert_eq!(f("Unknown"), ("Arial".into(), 400, false));
        let r = text_font("rbxasset://fonts/families/GothamSSm.json, Bold, Italic");
        assert_eq!(
            (r.family.as_str(), r.weight, r.italic),
            ("GothamSSm", 700, true)
        );
    }

    #[test]
    fn picks_nearest_file_and_fakes_the_rest() {
        let index: BTreeMap<_, _> = [
            "segoeui", "segoeuib", "seguisb", "seguibl", "comic", "ariali", "arial",
        ]
        .map(|n| (n.to_string(), PathBuf::from(n)))
        .into();
        let p = |base, w, i| {
            pick(&index, base, w, i).map(|(p, b, s)| (p.to_str().unwrap().to_string(), b, s))
        };
        assert_eq!(
            p("segoeui", 700, false),
            Some(("segoeuib".into(), false, false))
        );
        assert_eq!(
            p("segoeui", 600, false),
            Some(("seguisb".into(), false, false))
        );
        assert_eq!(
            p("segoeui", 900, false),
            Some(("seguibl".into(), false, false))
        );
        assert_eq!(
            p("segoeui", 700, true),
            Some(("segoeuib".into(), false, true))
        );
        assert_eq!(p("comic", 700, false), Some(("comic".into(), true, false)));
        assert_eq!(p("arial", 700, true), Some(("ariali".into(), true, false)));
        assert_eq!(p("notthere", 400, false), None);
    }

    #[test]
    fn project_font_cannot_leave_folder() {
        let mut fonts = Fonts::default();
        for bad in [
            "../a.ttf",
            "C:/Windows/Fonts/arial.ttf",
            "/etc/a.ttf",
            "missing.ttf",
        ] {
            assert!(fonts.project_file(bad).is_err(), "{bad}");
        }
    }
}
