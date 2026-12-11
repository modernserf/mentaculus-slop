//! The build script compiles the checked-in Bits'n'Picas `.kbitx` sources
//! (ADR-0056 decision 3) into the compiled faces' static tables — the
//! editing format itself is the source of truth, so a font iteration is
//! edit → save → build → review → re-bless, with no export step.
//!
//! The `.kbitx` glyph encoding (per Bits'n'Picas's KbitxBitmapFontExporter):
//! each `<g>`'s `d` attribute is base64 (unpadded) of LEB128(height),
//! LEB128(bitmap width), then the height×width row bytes run-length coded
//! through Bits'n'Picas's WIB stream (WIBOutputStream/WIBInputStream): each
//! control byte `b` carries a count and a base — count = `b & 0x1F`,
//! multiplied by 32 when `b & 0x20` is set (the two-byte form runs ≥ 32
//! take); base = `b & 0xC0` selects `0x00`-runs, `0xFF`-runs, runs of the
//! following byte, or that many literal bytes. Rows are top-to-bottom, one
//! byte per pixel, 0xFF = ink, each row zero-padded to the bitmap width.
//! Glyph `y` is the bitmap top's distance above the baseline; `w` is the
//! advance.

use std::path::Path;
use std::{env, fs};

/// The checked-in font sources, repository-relative, with the static name
/// each compiles to and the face name styles reference.
const KBITX_FACES: &[(&str, &str, &str)] = &[
    ("src/render/Body bitmap font.kbitx", "BODY", "body"),
    (
        "src/render/Headline bitmap font.kbitx",
        "HEADLINE",
        "headline",
    ),
    (
        "src/render/Headline 24.kbitx",
        "HEADLINE_LARGE",
        "headline_large",
    ),
];

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    // The build stamp: unix seconds of the last build-script run over the
    // crate's sources. The wasm shells surface it at boot (the status line,
    // the worker log), so a stale SharedWorker's old module is visible as
    // exactly that — an old stamp. rerun-if-changed=src keeps the default
    // (whole-crate watch) the kbitx lines below would otherwise disable,
    // so any source edit re-stamps, and the env change recompiles web.rs.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rustc-env=MENT_BUILD_STAMP={stamp}");
    for (path, static_name, face_name) in KBITX_FACES {
        println!("cargo:rerun-if-changed={path}");
        let src = fs::read_to_string(Path::new(&manifest).join(path))
            .unwrap_or_else(|e| panic!("reading {path}: {e}"));
        let face = parse_kbitx(&src);
        let file = format!("{face_name}_face.rs");
        fs::write(
            Path::new(&out_dir).join(&file),
            emit(&face, static_name, face_name, path),
        )
        .unwrap_or_else(|e| panic!("writing {file}: {e}"));
    }
}

struct FaceSrc {
    ascent: i64,
    descent: i64,
    line_gap: i64,
    x_height: i64,
    cap_height: i64,
    glyphs: Vec<GlyphSrc>,
}

struct GlyphSrc {
    cp: u32,
    x: i64,
    y: i64,
    advance: i64,
    width: usize,
    /// One word per row, bit c = pixel c (LSB = leftmost), ≤32 px wide.
    rows: Vec<u32>,
}

/// Extracts `<prop …/>` and `<g …/>` element spans and reads their
/// attributes. The file is machine-generated with a stable layout; this is
/// deliberately not an XML parser — names, DOCTYPE, and comments are
/// skipped, and the only values read (`id`, `value`, `u`, `x`, `y`, `w`,
/// `d`) are integers and base64, neither of which needs XML unescaping.
fn parse_kbitx(src: &str) -> FaceSrc {
    let mut props = Vec::new();
    let mut glyphs = Vec::new();
    for el in elements(src, "prop") {
        if let (Some(id), Some(value)) = (attr(el, " id="), attr(el, " value=")) {
            props.push((id.to_string(), value.parse::<i64>().unwrap_or(0)));
        }
    }
    for el in elements(src, "g") {
        let u = attr(el, " u=").unwrap_or_else(|| panic!("glyph without u: {el}"));
        let cp = u
            .parse::<u32>()
            .unwrap_or_else(|e| panic!("bad codepoint {u}: {e}"));
        let x = attr(el, " x=").and_then(|v| v.parse().ok()).unwrap_or(0);
        let y = attr(el, " y=").and_then(|v| v.parse().ok()).unwrap_or(0);
        let adv = attr(el, " w=").and_then(|v| v.parse().ok()).unwrap_or(0);
        let d = attr(el, " d=").unwrap_or("");
        let raw = b64_decode(d);
        let (h, used) = leb128(&raw, 0);
        let (w, used) = leb128(&raw, used);
        let bytes = wib_decode(&raw[used..], h as usize * w as usize);
        let rows: Vec<u32> = (0..h as usize)
            .map(|r| {
                bytes[r * w as usize..(r + 1) * w as usize]
                    .iter()
                    .enumerate()
                    .fold(
                        0u32,
                        |word, (c, &b)| {
                            if b != 0 { word | (1 << c) } else { word }
                        },
                    )
            })
            .collect();
        glyphs.push(GlyphSrc {
            cp,
            x,
            y,
            advance: adv,
            width: w as usize,
            rows,
        });
    }
    glyphs.sort_by_key(|g| g.cp);
    for pair in glyphs.windows(2) {
        if pair[0].cp == pair[1].cp {
            panic!("duplicate glyph for U+{:04X}", pair[0].cp);
        }
    }
    let prop = |name: &str| {
        props
            .iter()
            .find(|(id, _)| id == name)
            .map(|(_, v)| *v)
            .unwrap_or(0)
    };
    FaceSrc {
        ascent: prop("lineAscent"),
        descent: prop("lineDescent"),
        line_gap: prop("lineGap"),
        x_height: prop("xHeight"),
        cap_height: prop("capHeight"),
        glyphs,
    }
}

/// The `<tag …/>` element spans, tolerating attribute values (base64 `d`)
/// that span wrapped lines.
fn elements<'a>(src: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = src;
    let open = format!("<{tag} ");
    while let Some(i) = rest.find(&open) {
        let after = &rest[i..];
        let end = after
            .find("/>")
            .unwrap_or_else(|| panic!("unclosed <{tag}> element"));
        out.push(&after[..end + 2]);
        rest = &after[end + 2..];
    }
    out
}

/// The value of ` name="…"` inside one element span (leading space anchors
/// the attribute name against substring matches inside values).
fn attr<'a>(el: &'a str, name: &str) -> Option<&'a str> {
    let i = el.find(name)? + name.len();
    let rest = &el[i..];
    if !rest.starts_with('"') {
        return None;
    }
    let rest = &rest[1..];
    let j = rest.find('"')?;
    Some(&rest[..j])
}

fn b64_decode(s: &str) -> Vec<u8> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut word = 0u32;
    let mut count = 0;
    for c in s.bytes() {
        if let Some(v) = val(c) {
            word = (word << 6) | v;
            count += 1;
            if count == 4 {
                out.extend_from_slice(&[(word >> 16) as u8, (word >> 8) as u8, word as u8]);
                word = 0;
                count = 0;
            }
        }
    }
    // the exporter's trailing group: n chars encode n−1 bytes, zero-padded
    match count {
        0 => {}
        2 => out.push((word >> 4) as u8),
        3 => out.extend_from_slice(&[(word >> 10) as u8, (word >> 2) as u8]),
        _ => panic!("stray trailing base64 character in glyph data"),
    }
    out
}

fn leb128(data: &[u8], mut i: usize) -> (i64, usize) {
    let mut v = 0i64;
    let mut shift = 0;
    loop {
        let b = *data
            .get(i)
            .unwrap_or_else(|| panic!("truncated glyph header"));
        i += 1;
        v |= ((b & 0x7F) as i64) << shift;
        if b & 0x80 == 0 {
            return (v, i);
        }
        shift += 7;
    }
}

fn wib_decode(data: &[u8], n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    while out.len() < n {
        let b = *data
            .get(i)
            .unwrap_or_else(|| panic!("truncated glyph bitmap"));
        i += 1;
        let mut count = (b & 0x1F) as usize;
        if b & 0x20 != 0 {
            count <<= 5; // the two-byte form: runs ≥ 32 take
        }
        match b & 0xC0 {
            0x00 => out.extend(std::iter::repeat(0u8).take(count)),
            0x40 => out.extend(std::iter::repeat(0xFFu8).take(count)),
            0x80 => {
                let f = *data
                    .get(i)
                    .unwrap_or_else(|| panic!("truncated pattern run"));
                i += 1;
                out.extend(std::iter::repeat(f).take(count));
            }
            _ => {
                let take = count.min(n - out.len());
                out.extend_from_slice(
                    data.get(i..i + take)
                        .unwrap_or_else(|| panic!("truncated literal run")),
                );
                i += take;
            }
        }
    }
    out
}

fn char_lit(cp: u32) -> String {
    match char::from_u32(cp) {
        // Debug escapes quotes, backslashes, and non-ASCII as valid Rust
        Some(c) => format!("{c:?}"),
        None => panic!("U+{cp:04X} is not a scalar"),
    }
}

fn emit(face: &FaceSrc, static_name: &str, face_name: &str, kbitx_path: &str) -> String {
    let space = face.glyphs.iter().find(|g| g.cp == 32).unwrap_or_else(|| {
        panic!("the face has no space glyph — the blank-advance rule needs one")
    });
    let mut out = String::new();
    out.push_str("// @generated by build.rs from \"");
    out.push_str(kbitx_path);
    out.push_str("\" — do not edit; the kbitx is the source of truth.\n");
    out.push_str(&format!("pub static {static_name}: Face = Face {{\n"));
    out.push_str(&format!("    name: \"{face_name}\",\n"));
    out.push_str(&format!("    ascent: {},\n", face.ascent));
    out.push_str(&format!("    descent: {},\n", face.descent));
    out.push_str(&format!("    line_gap: {},\n", face.line_gap));
    out.push_str(&format!("    x_height: {},\n", face.x_height));
    out.push_str(&format!("    cap_height: {},\n", face.cap_height));
    out.push_str(&format!("    blank_advance: {},\n", space.advance));
    out.push_str("    glyphs: &[\n");
    for g in &face.glyphs {
        if g.width > 32 {
            panic!(
                "glyph U+{:04X} is {}px wide; the face representation caps rows at 32 — \
                 widen Glyph::rows before drawing wider (ADR-0056)",
                g.cp, g.width
            );
        }
        let rows = g
            .rows
            .iter()
            .map(|w| format!("0x{w:08X}"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "        ({}, Glyph {{ advance: {}, x: {}, y: {}, width: {}, height: {}, rows: &[{rows}] }}),\n",
            char_lit(g.cp),
            g.advance,
            g.x,
            g.y,
            g.width,
            g.rows.len()
        ));
    }
    out.push_str("    ],\n};\n");
    out
}
