//! Text: RichText, line wrapping, TextScaled, truncation, and alignment.

use crate::Warnings;
use crate::fonts::{Face, Fonts, Request, text_font, weight};
use panggung_core::Color3;
use panggung_core::glam::Vec2;

/// A limit so that giant text from a script does not exhaust memory.
const MAX_CHARS: usize = 20_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub font: Request,
    /// Roblox `TextSize`: the line height, not the em size.
    pub size: f32,
    pub color: Color3,
    pub alpha: f32,
    pub underline: bool,
    pub strike: bool,
    /// Color, thickness, alpha.
    pub stroke: Option<(Color3, f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Truncate {
    None,
    AtEnd,
    SplitWord,
}

pub struct Spec<'a> {
    pub text: &'a str,
    pub rich: bool,
    pub base: Style,
    /// Wrapping width; `None` = one line per line of text.
    pub wrap: Option<f32>,
    pub line_height: f32,
    /// The box and size range for TextScaled.
    pub scaled: Option<(Vec2, f32, f32)>,
}

#[derive(Debug, Clone)]
pub struct Glyph {
    pub face: Face,
    pub index: u16,
    pub em: f32,
    /// Pen relative to the top left of the first line; y is the baseline.
    pub pen: Vec2,
    pub advance: f32,
    pub style: usize,
    /// Grapheme number for MaxVisibleGraphemes.
    pub grapheme: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Line {
    pub glyphs: Vec<Glyph>,
    pub top: f32,
    pub height: f32,
    pub width: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    pub styles: Vec<Style>,
    pub lines: Vec<Line>,
    pub size: Vec2,
}

struct Char {
    c: char,
    style: usize,
    face: Face,
    index: u16,
    em: f32,
    /// Including kerning with the next character.
    advance: f32,
    grapheme: usize,
}

/// `None` when there is no font at all.
pub fn layout(spec: &Spec, fonts: &mut Fonts, warn: &mut Warnings) -> Option<Block> {
    let (mut chars, mut styles) = if spec.rich {
        rich(spec.text, &spec.base, warn).unwrap_or_else(|why| {
            warn.once(format!(
                "Invalid RichText ({why}), so its tags are shown as they are: \"{}\"",
                spec.text.chars().take(60).collect::<String>()
            ));
            simple(spec.text, &spec.base)
        })
    } else {
        simple(spec.text, &spec.base)
    };
    if chars.len() > MAX_CHARS {
        chars.truncate(MAX_CHARS);
        warn.once(format!("Text is cut off at {MAX_CHARS} characters"));
    }
    if let Some((area, low, high)) = spec.scaled {
        let mut fits = |size: f32| {
            for s in &mut styles {
                s.size = size;
            }
            let chars = shape(&chars, &styles, fonts, warn)?;
            let (lines, split) = wrap(&chars, Some(area.x));
            let block = stack(&chars, &lines, &styles, spec.line_height, fonts);
            Some(!split && block.size.x <= area.x + 0.01 && block.size.y <= area.y + 0.01)
        };
        let (mut low, mut high) = (low.max(1.0) as u32, high.max(1.0) as u32);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if fits(middle as f32)? {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        for s in &mut styles {
            s.size = low as f32;
        }
    }
    let chars = shape(&chars, &styles, fonts, warn)?;
    let (lines, _) = wrap(&chars, spec.wrap);
    let mut block = stack(&chars, &lines, &styles, spec.line_height, fonts);
    block.styles = styles;
    Some(block)
}

impl Block {
    /// Hide lines that do not fit, and add an ellipsis when asked.
    pub fn fit(
        &mut self,
        area: Vec2,
        wrapped: bool,
        truncate: Truncate,
        fonts: &mut Fonts,
        warn: &mut Warnings,
    ) {
        let fits = |l: &Line| l.top + l.height <= area.y + 0.5;
        let shown = self.lines.iter().take_while(|l| fits(l)).count().max(1);
        let cut = (wrapped || truncate != Truncate::None) && shown < self.lines.len();
        if cut {
            self.lines.truncate(shown);
        }
        if truncate != Truncate::None {
            let last = self.lines.len().saturating_sub(1);
            for (i, line) in self.lines.iter_mut().enumerate() {
                if line.width > area.x + 0.01 || (cut && i == last) {
                    ellipsis(line, area.x, truncate, &self.styles, fonts, warn);
                }
            }
        }
        self.size = Vec2::new(
            self.lines.iter().map(|l| l.width).fold(0.0, f32::max),
            self.lines.last().map_or(0.0, |l| l.top + l.height),
        );
    }
}

fn ellipsis(
    line: &mut Line,
    width: f32,
    how: Truncate,
    styles: &[Style],
    fonts: &mut Fonts,
    warn: &mut Warnings,
) {
    let Some(mut dots) = line.glyphs.last().cloned() else {
        return;
    };
    let Some(face) = fonts.face(&styles[dots.style].font, warn) else {
        return;
    };
    (dots.face, dots.index) = fonts.glyph(face, '…', warn);
    let font = fonts.get(dots.face.font);
    dots.advance = font.metrics_indexed(dots.index, dots.em).advance_width;
    let mut whole = line.glyphs.len();
    let end = |g: &Glyph| g.pen.x + g.advance;
    while whole > 0 && end(&line.glyphs[whole - 1]) + dots.advance > width {
        whole -= 1;
    }
    if how == Truncate::AtEnd && whole < line.glyphs.len() {
        // Glyph 0 up to the last space; a single long word is still cut in the middle.
        let blank = |g: &Glyph| fonts.get(g.face.font).lookup_glyph_index(' ') == g.index;
        if !blank(&line.glyphs[whole])
            && let Some(space) = line.glyphs[..whole].iter().rposition(blank)
        {
            whole = space;
        }
    }
    line.glyphs.truncate(whole);
    dots.pen.x = line.glyphs.last().map_or(0.0, end);
    if let Some(last) = line.glyphs.last() {
        dots.grapheme = last.grapheme + 1;
    }
    line.width = dots.pen.x + dots.advance;
    line.glyphs.push(dots);
}

type Marked = (Vec<(char, usize)>, Vec<Style>);

fn simple(text: &str, base: &Style) -> Marked {
    (text.chars().map(|c| (c, 0)).collect(), vec![base.clone()])
}

/// Part of the previous grapheme: combining marks, variation selectors, joiners, and emoji skin
/// tones.
fn joins(c: char) -> bool {
    matches!(c as u32,
        0x300..=0x36f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff
        | 0xfe00..=0xfe0f | 0xfe20..=0xfe2f | 0x200d | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f)
}

/// Characters without an image.
fn silent(c: char) -> bool {
    matches!(c as u32, 0xfe00..=0xfe0f | 0x200b..=0x200f | 0x2060 | 0xfeff | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f)
        || (c.is_control() && c != '\n' && c != '\t')
}

fn shape(
    marked: &[(char, usize)],
    styles: &[Style],
    fonts: &mut Fonts,
    warn: &mut Warnings,
) -> Option<Vec<Char>> {
    let faces: Vec<Face> = styles
        .iter()
        .map(|s| fonts.face(&s.font, warn))
        .collect::<Option<_>>()?;
    let mut out: Vec<Char> = Vec::with_capacity(marked.len());
    let mut grapheme = 0;
    let mut joined = true;
    for (c, style) in marked {
        if matches!(*c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfefe) {
            warn.once(
                "Arabic/Hebrew text is not laid out right to left yet and its letters are not joined"
                    .into(),
            );
        }
        if !joins(*c) && !joined {
            grapheme += 1;
        }
        // Emoji joined by ZWJ stay a single grapheme.
        joined = *c == '\u{200d}';
        if silent(*c) {
            continue;
        }
        let shown = if *c == '\t' || *c == '\u{a0}' {
            ' '
        } else {
            *c
        };
        let own = faces[*style];
        let (face, index) = if *c == '\n' {
            (own, 0)
        } else {
            fonts.glyph(own, shown, warn)
        };
        let m = fonts.get(own.font).horizontal_line_metrics(1.0)?;
        let em = styles[*style].size / (m.ascent - m.descent);
        let font = fonts.get(face.font);
        let mut advance = font.metrics_indexed(index, em).advance_width;
        if *c == '\t' {
            advance *= 4.0;
        } else if *c == '\n' {
            advance = 0.0;
        }
        if let Some(last) = out.last_mut().filter(|l| l.face == face && l.em == em) {
            last.advance += font
                .horizontal_kern_indexed(last.index, index, em)
                .unwrap_or(0.0);
        }
        out.push(Char {
            c: *c,
            style: *style,
            face,
            index,
            em,
            advance,
            grapheme,
        });
    }
    Some(out)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7ff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff)
}

/// Split into lines [start, end). Second value: some word had to be broken.
fn wrap(chars: &[Char], width: Option<f32>) -> (Vec<(usize, usize)>, bool) {
    let limit = width.unwrap_or(f32::INFINITY) + 0.01;
    let mut lines = vec![];
    let mut split = false;
    let (mut start, mut x) = (0, 0.0);
    // Start of the last word on this line, where the line may be broken.
    let mut word = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].c;
        if c == '\n' {
            lines.push((start, i));
            (start, x, word) = (i + 1, 0.0, None);
            i += 1;
            continue;
        }
        if i > start {
            let before = chars[i - 1].c;
            let soft = (before.is_whitespace() && before != '\u{a0}') || before == '-';
            if (soft && !c.is_whitespace()) || is_cjk(c) || is_cjk(before) {
                word = Some(i);
            }
        }
        // Spaces at the end of a line may exceed the limit.
        if !c.is_whitespace() && x + chars[i].advance > limit && i > start {
            let at = word.unwrap_or(i);
            split |= word.is_none();
            lines.push((start, at));
            (start, x, word) = (at, 0.0, None);
            i = at;
            continue;
        }
        split |= !c.is_whitespace() && chars[i].advance > limit;
        x += chars[i].advance;
        i += 1;
    }
    lines.push((start, chars.len()));
    (lines, split)
}

fn stack(
    chars: &[Char],
    lines: &[(usize, usize)],
    styles: &[Style],
    line_height: f32,
    fonts: &Fonts,
) -> Block {
    let mut out = Block::default();
    let mut top = 0.0;
    for (from, to) in lines {
        // An empty line is as tall as the style of the character near it.
        let near = chars.get(*from).or(chars.last()).map_or(0, |c| c.style);
        let row = &chars[*from..*to];
        let height = row
            .iter()
            .map(|c| styles[c.style].size)
            .reduce(f32::max)
            .unwrap_or(styles[near].size);
        let ascent = row
            .iter()
            .map(|c| {
                let m = fonts.get(c.face.font).horizontal_line_metrics(1.0);
                m.map_or(0.8, |m| m.ascent / (m.ascent - m.descent)) * styles[c.style].size
            })
            .fold(0.0, f32::max);
        let mut line = Line {
            top,
            height,
            ..Line::default()
        };
        let mut x = 0.0;
        for c in row {
            line.glyphs.push(Glyph {
                face: c.face,
                index: c.index,
                em: c.em,
                pen: Vec2::new(x, top + ascent),
                advance: c.advance,
                style: c.style,
                grapheme: c.grapheme,
            });
            x += c.advance;
            if !c.c.is_whitespace() {
                line.width = x;
            }
        }
        out.size.x = out.size.x.max(line.width);
        out.size.y = top + height;
        top += height * line_height;
        out.lines.push(line);
    }
    out
}

fn color(text: &str) -> Option<Color3> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if !hex.is_ascii() || (hex.len() != 6 && hex.len() != 3) {
            return None;
        }
        let step = hex.len() / 3;
        let part = |i: usize| {
            let v = u32::from_str_radix(&hex[i * step..][..step], 16).ok()?;
            Some(if step == 1 { v * 17 } else { v } as f32 / 255.0)
        };
        return Some(Color3::new(part(0)?, part(1)?, part(2)?));
    }
    let inner = t.strip_prefix("rgb(")?.strip_suffix(')')?;
    let mut v = inner.split(',').map(|v| v.trim().parse::<f32>());
    let mut next = || v.next()?.ok().map(|v| (v / 255.0).clamp(0.0, 1.0));
    Some(Color3::new(next()?, next()?, next()?))
}

fn attributes(mut text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = vec![];
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return Ok(out);
        }
        let bad = || format!("incomplete attribute near '{text}'");
        let (name, rest) = text.split_once('=').ok_or_else(bad)?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, rest) = rest[1.min(rest.len())..]
            .split_once(quote.ok_or_else(bad)?)
            .ok_or_else(bad)?;
        out.push((name.trim().to_ascii_lowercase(), entities(value)));
        text = rest;
    }
}

fn entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = name.strip_prefix('#')?;
                    let value = match code.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => code.parse().ok()?,
                    };
                    char::from_u32(value)?
                }
            };
            Some((c, end + 1))
        });
        let (c, skip) = known.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[skip..];
    }
    out + rest
}

fn rich(text: &str, base: &Style, warn: &mut Warnings) -> Result<Marked, String> {
    let mut chars = vec![];
    let mut styles = vec![base.clone()];
    let mut stack: Vec<(String, usize, bool)> = vec![];
    let (mut style, mut upper) = (0, false);
    let mut rest = text;
    while !rest.is_empty() {
        let Some(body) = rest.strip_prefix('<') else {
            let end = rest.find('<').unwrap_or(rest.len());
            let plain = entities(&rest[..end]);
            if upper {
                chars.extend(
                    plain
                        .chars()
                        .flat_map(char::to_uppercase)
                        .map(|c| (c, style)),
                );
            } else {
                chars.extend(plain.chars().map(|c| (c, style)));
            }
            rest = &rest[end..];
            continue;
        };
        if let Some(comment) = body.strip_prefix("!--") {
            let end = comment.find("-->").ok_or("unclosed comment")?;
            rest = &comment[end + 3..];
            continue;
        }
        let end = body.find('>').ok_or("tag not closed with '>'")?;
        let tag = body[..end].trim();
        rest = &body[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            match stack.pop() {
                Some((open, old, case)) if open == name => (style, upper) = (old, case),
                Some((open, ..)) => return Err(format!("</{name}> closes <{open}>")),
                None => return Err(format!("</{name}> without an opening tag")),
            }
            continue;
        }
        let alone = tag.ends_with('/');
        let tag = tag.trim_end_matches('/').trim();
        let (name, attrs) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let name = name.to_ascii_lowercase();
        if name == "br" {
            chars.push(('\n', style));
            continue;
        }
        let mut next = styles[style].clone();
        let before = upper;
        match name.as_str() {
            "b" => next.font.weight = 700,
            "i" => next.font.italic = true,
            "u" => next.underline = true,
            "s" => next.strike = true,
            "uc" | "uppercase" => upper = true,
            "font" => {
                for (k, v) in attributes(attrs)? {
                    font_attribute(&mut next, &k, &v)?;
                }
            }
            "stroke" => {
                let mut s = (Color3::new(0.0, 0.0, 0.0), 1.0, 1.0);
                for (k, v) in attributes(attrs)? {
                    let bad = || format!("value {k} '{v}' on <stroke>");
                    match k.as_str() {
                        "color" => s.0 = color(&v).ok_or_else(bad)?,
                        "thickness" => s.1 = number(&v).ok_or_else(bad)?.clamp(0.0, 100.0),
                        "transparency" => {
                            s.2 = 1.0 - number(&v).ok_or_else(bad)?.clamp(0.0, 1.0);
                        }
                        "joins" | "sizing" => {}
                        _ => return Err(format!("attribute '{k}' on <stroke>")),
                    }
                }
                next.stroke = Some(s);
            }
            "sc" | "smallcaps" | "mark" => {
                warn.once(format!(
                    "RichText tag <{name}> is not supported yet; its content is shown normally"
                ));
            }
            _ => return Err(format!("unknown tag <{name}>")),
        }
        if alone {
            upper = before;
            continue;
        }
        stack.push((name, style, before));
        style = styles
            .iter()
            .position(|s| *s == next)
            .unwrap_or(styles.len());
        if style == styles.len() {
            styles.push(next);
        }
    }
    match stack.pop() {
        Some((open, ..)) => Err(format!("<{open}> is not closed")),
        None => Ok((chars, styles)),
    }
}

fn number(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

fn font_attribute(s: &mut Style, name: &str, value: &str) -> Result<(), String> {
    let bad = || format!("value {name} '{value}' on <font>");
    match name {
        "color" => s.color = color(value).ok_or_else(bad)?,
        "size" => s.size = number(value).ok_or_else(bad)?.clamp(1.0, 1000.0),
        "transparency" => s.alpha = 1.0 - number(value).ok_or_else(bad)?.clamp(0.0, 1.0),
        "weight" => s.font.weight = weight(value).ok_or_else(bad)?,
        "face" => {
            let f = crate::fonts::enum_font(value);
            s.font = f;
        }
        "family" => s.font = text_font(value),
        _ => return Err(format!("attribute '{name}' on <font>")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Style {
        Style {
            font: crate::fonts::enum_font("Arial"),
            size: 20.0,
            color: Color3::WHITE,
            alpha: 1.0,
            underline: false,
            strike: false,
            stroke: None,
        }
    }

    fn chars(text: &str) -> Vec<Char> {
        text.chars()
            .enumerate()
            .map(|(i, c)| Char {
                c,
                style: 0,
                face: Face {
                    font: 0,
                    bold: false,
                    slant: false,
                },
                index: 0,
                em: 1.0,
                advance: if c == '\n' { 0.0 } else { 10.0 },
                grapheme: i,
            })
            .collect()
    }

    fn lines(text: &str, width: f32) -> (Vec<String>, bool) {
        let c = chars(text);
        let (l, split) = wrap(&c, Some(width));
        let cut = |(a, b): (usize, usize)| c[a..b].iter().map(|c| c.c).collect::<String>();
        (l.into_iter().map(cut).collect(), split)
    }

    #[test]
    fn wraps_words_newlines_and_long_words() {
        assert_eq!(
            lines("the best copy", 80.0),
            (vec!["the best ".into(), "copy".into()], false)
        );
        assert_eq!(
            lines("a\n\nb", 80.0),
            (vec!["a".into(), "".into(), "b".into()], false)
        );
        assert_eq!(
            lines("abcdefgh ij", 40.0),
            (vec!["abcd".into(), "efgh ".into(), "ij".into()], true)
        );
        assert_eq!(lines("あいう", 20.0).0, ["あい", "う"]);
        assert_eq!(lines("ab", 5.0), (vec!["a".into(), "b".into()], true));
        assert_eq!(lines("", 5.0), (vec!["".into()], false));
    }

    #[test]
    fn rich_text_nests_and_rejects_bad_markup() {
        let mut warn = Warnings::default();
        let mut parse = |t: &str| rich(t, &base(), &mut warn);
        let (c, s) = parse(
            "a<b>b<i>c</i></b>&lt;&#65;<font color=\"#FF0000\" size='30'>d</font><br/><stroke thickness=\"2\">e</stroke><uc>f</uc>",
        )
        .unwrap();
        assert_eq!(c.iter().map(|c| c.0).collect::<String>(), "abc<Ad\neF");
        assert!(s[c[1].1].font.weight == 700 && !s[c[1].1].font.italic);
        assert!(s[c[2].1].font.weight == 700 && s[c[2].1].font.italic);
        assert_eq!(c[3].1, 0);
        assert_eq!(
            (s[c[5].1].color, s[c[5].1].size),
            (Color3::new(1.0, 0.0, 0.0), 30.0)
        );
        assert_eq!(s[c[7].1].stroke.unwrap().1, 2.0);
        for bad in [
            "<b>a",
            "a</b>",
            "<b><i>a</b></i>",
            "<apa>a</apa>",
            "<font color='zz'>a</font>",
            "a < b",
            "<font size=>a</font>",
            "<font color='é'>a</font>",
            "<font a",
            "<!-- a",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn colors() {
        assert_eq!(color("rgb(255, 0,51)"), Some(Color3::new(1.0, 0.0, 0.2)));
        assert_eq!(color("#fff"), Some(Color3::WHITE));
        assert_eq!(color("#éé"), None);
        assert_eq!(color("red"), None);
    }
}
