//! Turns the shaders of a wallpaper into programs for the graphics card.
//!
//! Wallpaper Engine's shaders are written in a mix of GLSL and HLSL. Windows has a compiler for
//! HLSL only, so the rest is translated: most of it with macros, the inputs and outputs here.
#![allow(unsafe_code)]

use super::Trouble;
use super::files::Files;
use super::gpu::{changing, made};
use super::value::numbers;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CString, c_void};
use std::fmt::Write;
use std::sync::LazyLock;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_core::{Error, Interface, PCSTR, s};

/// Switches of a shader, by their name in capitals.
pub type Switches = BTreeMap<String, i64>;

const MACROS: &str = include_str!("shaders/dialect.h");
const FUNCTIONS: &str = include_str!("shaders/dialect.hlsl");

macro_rules! rule {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($text).expect("a rule that never changes"));
    };
}
rule!(INCLUDE, r#"^\s*#include\s+"([^"]+)""#);
rule!(SWITCH, r"\[COMBO(?:_OFF)?\]\s*(\{.*\})");
rule!(
    INPUT,
    r"uniform\s+(?:(?:highp|mediump|lowp)\s+)?(\w+)\s+(\w+)(?:\[[^\]]*\])?\s*;[ \t]*(?://\s*(\{.*\}))?"
);
rule!(
    DECLARED,
    r"(?m)^[ \t]*(uniform|varying|attribute|in|out)\s+(?:(?:highp|mediump|lowp)\s+)?(\w+)\s+([^;]+);"
);
rule!(SKIPPED, r"(?m)^[ \t]*(#require.*|precision .*)$");
rule!(LINE_MARK, r"(?m)^#line.*$");
rule!(MAIN, r"\bvoid\s+main\s*\(\s*(?:void)?\s*\)");
rule!(COMPLAINT, r"\((\d+),\d+(?:-\d+)?\): error (X\d+: .*)");

/// A shader pair in HLSL, and what its authors wrote about its inputs.
#[derive(Default)]
pub struct Source {
    vertex: String,
    pixel: String,
    /// What each point has to bring along: type and name, in the order of their numbers.
    points: Vec<Named>,
    /// The shader's name of a number: its name in materials, in small letters, and its default.
    materials: HashMap<String, (String, Vec<f32>)>,
    /// Pictures by their slot, with the one to use when the material has none.
    pictures: Vec<(usize, Option<String>)>,
}

impl Source {
    /// Shaders written in HLSL from the start, with `entry` as the name of both functions.
    pub fn plain(vertex: &str, pixel: &str, points: &[(&str, &str)]) -> Source {
        let points = points.iter().map(|p| (p.0.into(), p.1.into())).collect();
        Source {
            vertex: vertex.into(),
            pixel: pixel.into(),
            points,
            ..Default::default()
        }
    }
}

/// Type and name of an input or output. The name may end in `[4]`.
type Named = (String, String);

fn bare(name: &str) -> &str {
    name.split('[').next().unwrap_or(name).trim()
}

/// The file with everything it includes, each file once.
fn with_includes(files: &Files, name: &str, seen: &mut HashSet<String>) -> Result<String, String> {
    let text = files.text(name).ok_or_else(|| format!("missing {name}"))?;
    let mut out = String::new();
    for line in text.lines() {
        if let Some(c) = INCLUDE.captures(line) {
            let name = format!("shaders/{}", &c[1]);
            if seen.insert(name.clone()) {
                out += &with_includes(files, &name, seen)?;
            }
        } else {
            out += line;
        }
        out.push('\n');
    }
    Ok(out)
}

fn note(c: Option<regex::Match>) -> Value {
    c.and_then(|m| serde_json::from_str(m.as_str()).ok())
        .unwrap_or_default()
}

/// Translates a vertex and a pixel shader, named without folder and ending. `have` tells whether the
/// material brings a picture for a slot.
pub fn translate(
    files: &Files,
    pair: [&str; 2],
    given: &Switches,
    have: &dyn Fn(usize) -> bool,
    packed: bool,
) -> Result<Source, String> {
    let mut texts = [String::new(), String::new()];
    for (text, name) in texts
        .iter_mut()
        .zip([format!("{}.vert", pair[0]), format!("{}.frag", pair[1])])
    {
        *text = with_includes(files, &format!("shaders/{name}"), &mut HashSet::new())?;
    }
    let mut source = Source::default();
    let mut switches = Switches::new();
    for text in &texts {
        for c in SWITCH.captures_iter(text) {
            let j = note(c.get(1));
            if let Some(name) = j["combo"].as_str() {
                let start = j["default"].as_i64().unwrap_or(0);
                switches.insert(name.to_uppercase(), start);
            }
        }
        for c in INPUT.captures_iter(text) {
            let j = note(c.get(3));
            if c[1].starts_with("sampler2D") {
                let Ok(slot) = c[2].trim_start_matches("g_Texture").parse() else {
                    continue;
                };
                if let Some(name) = j["combo"].as_str() {
                    switches.insert(name.to_uppercase(), i64::from(have(slot)));
                }
                if !source.pictures.iter().any(|p| p.0 == slot) {
                    let usual = j["default"].as_str().map(String::from);
                    source.pictures.push((slot, usual));
                }
            } else if let Some(name) = j["material"].as_str() {
                let about = (name.to_lowercase(), numbers(&j["default"]));
                source.materials.insert(c[2].to_string(), about);
            }
        }
    }
    switches.extend(given.iter().map(|(k, v)| (k.clone(), *v)));
    for (name, value) in [
        ("HLSL", 1),
        ("HLSL_SM40", 1),
        ("SHADERVERSION", 62),
        ("BONECOUNT", 64),
    ] {
        switches.entry(name.into()).or_insert(value);
    }

    let vertex = Parts::read(&texts[0], &switches, packed)?;
    let mut pixel = Parts::read(&texts[1], &switches, packed)?;
    // Both stages have to agree about what goes from one to the other. The vertex shader decides.
    let own = std::mem::replace(&mut pixel.varying, vertex.varying.clone());
    let mut links = vertex.varying.clone();
    links.sort_by(|a, b| bare(&a.1).cmp(bare(&b.1)));
    for v in own {
        if !links.iter().any(|l| bare(&l.1) == bare(&v.1)) {
            links.push(v.clone());
            pixel.varying.push(v);
        }
    }
    source.vertex = vertex.vertex_code(&links);
    source.pixel = pixel.pixel_code(&links);
    source.points = vertex.points;
    Ok(source)
}

/// One stage, taken apart.
struct Parts {
    pictures: String,
    numbers: String,
    varying: Vec<Named>,
    points: Vec<Named>,
    code: String,
}

impl Parts {
    fn read(text: &str, switches: &Switches, packed: bool) -> Result<Parts, String> {
        let text = SKIPPED.replace_all(text, "");
        let code = preprocess(&format!("{MACROS}{text}"), switches)?;
        let code = LINE_MARK.replace_all(&code, "").into_owned();
        let mut p = Parts {
            pictures: String::new(),
            numbers: String::new(),
            varying: Vec::new(),
            points: Vec::new(),
            code: String::new(),
        };
        let mut seen = HashSet::new();
        for c in DECLARED.captures_iter(&code) {
            for name in c[3].split(',').map(str::trim) {
                if seen.insert(name.to_string()) {
                    p.declare(&c[1], &c[2], name, packed);
                }
            }
        }
        let code = DECLARED.replace_all(&code, "");
        let code = MAIN.replace_all(&code, "void shader_main()");
        p.code = with_static(&code);
        Ok(p)
    }

    fn declare(&mut self, how: &str, kind: &str, name: &str, packed: bool) {
        // Writing to a String cannot fail.
        let _ = match how {
            "uniform" if kind.starts_with("sampler2D") => {
                let slot = name.trim_start_matches(|c: char| !c.is_ascii_digit());
                let compare = if kind.ends_with("Comparison") {
                    "Comparison"
                } else {
                    ""
                };
                writeln!(
                    self.pictures,
                    "Texture2D {name} : register(t{slot}); \
                     Sampler{compare}State {name}SamplerState : register(s{slot});"
                )
            }
            "uniform" => match name.split_once('[') {
                Some((array, size)) if packed && kind == "float" => {
                    let size: usize = size.trim_end_matches(']').trim().parse().unwrap_or(4);
                    writeln!(self.numbers, "float4 {array}[{}];", size.div_ceil(4))
                }
                _ => writeln!(self.numbers, "{kind} {name};"),
            },
            "varying" => {
                self.varying.push((kind.into(), name.into()));
                Ok(())
            }
            _ => {
                self.points.push((kind.into(), name.into()));
                Ok(())
            }
        };
    }

    fn start(&self, links: &[Named]) -> String {
        let mut s = format!(
            "{}cbuffer Numbers : register(b0) {{\n{}}}\nstruct Links {{ float4 at : SV_POSITION; ",
            self.pictures, self.numbers
        );
        for (i, (kind, name)) in links.iter().enumerate() {
            let _ = write!(s, "{kind} {name} : TEXCOORD{i}; ");
        }
        s += "};\n";
        for (kind, name) in self.varying.iter().chain(&self.points) {
            let _ = write!(s, "static {kind} {name}; ");
        }
        s
    }

    fn vertex_code(&self, links: &[Named]) -> String {
        let mut s = self.start(links);
        s += "\nstruct Point { ";
        for (i, (kind, name)) in self.points.iter().enumerate() {
            let _ = write!(s, "{kind} {name} : POINT{i}; ");
        }
        s += "uint number : SV_VertexID; };\nstatic float4 gl_Position;\n";
        s += FUNCTIONS;
        s += &self.code;
        s += "\nLinks entry(Point point_) { ";
        for (_, name) in &self.points {
            let _ = write!(s, "{name} = point_.{name}; ");
        }
        s += "shader_main(); Links links_ = (Links)0; links_.at = gl_Position; ";
        for (_, name) in &self.varying {
            let _ = write!(s, "links_.{0} = {0}; ", bare(name));
        }
        s + "return links_; }\n"
    }

    fn pixel_code(&self, links: &[Named]) -> String {
        let mut s = self.start(links);
        s += "\nstatic float4 gl_FragColor; static float4 gl_FragCoord;\n";
        s += FUNCTIONS;
        s += &self.code;
        s += "\nfloat4 entry(Links links_) : SV_TARGET { gl_FragCoord = links_.at; ";
        for (_, name) in &self.varying {
            let _ = write!(s, "{0} = links_.{0}; ", bare(name));
        }
        s + "shader_main(); return gl_FragColor; }\n"
    }
}

/// Marks the variables outside of functions as the shader's own. HLSL takes them for inputs that
/// somebody has to fill, and nobody does: `const float PI = 3.14;` would be 0.
fn with_static(code: &str) -> String {
    let mut out = String::with_capacity(code.len() + 64);
    let (mut start, mut depth, mut value, mut call) = (0, 0i32, false, false);
    for (i, c) in code.char_indices() {
        match c {
            '(' | '[' | '{' => {
                call |= c == '(' && depth == 0 && !value;
                depth += 1;
            }
            ')' | ']' | '}' => depth -= 1,
            '=' if depth == 0 => value = true,
            _ => {}
        }
        // Where a variable ends, or a function.
        if depth != 0 || !(c == ';' || c == '}' && !value) {
            continue;
        }
        let part = &code[start..=i];
        let text = part.trim_start();
        let first = text.split(|c: char| !c.is_alphanumeric()).next();
        let other = matches!(
            first,
            None | Some("" | "static" | "struct" | "typedef" | "cbuffer")
        );
        if c == ';' && !call && !other {
            out += &part[..part.len() - text.len()];
            out += "static ";
            out += text;
        } else {
            out += part;
        }
        (start, value, call) = (i + 1, false, false);
    }
    out + &code[start..]
}

fn blob_bytes(b: &ID3DBlob) -> &[u8] {
    // SAFETY: The blob owns this memory for as long as it is borrowed.
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast(), b.GetBufferSize()) }
}

fn complaint(e: &Error, text: Option<ID3DBlob>) -> String {
    match text {
        Some(b) => String::from_utf8_lossy(blob_bytes(&b))
            .trim_end_matches('\0')
            .to_string(),
        None => e.message(),
    }
}

fn preprocess(code: &str, switches: &Switches) -> Result<String, String> {
    let texts: Vec<(CString, CString)> = switches
        .iter()
        .filter_map(|(k, v)| {
            let name = CString::new(k.replace(' ', "_")).ok()?;
            Some((name, CString::new(v.to_string()).ok()?))
        })
        .collect();
    let mut macros: Vec<D3D_SHADER_MACRO> = texts
        .iter()
        .map(|(k, v)| D3D_SHADER_MACRO {
            Name: PCSTR(k.as_ptr().cast()),
            Definition: PCSTR(v.as_ptr().cast()),
        })
        .collect();
    macros.push(Default::default());
    let (mut out, mut errors) = (None, None);
    // SAFETY: The macros point into `texts`, which lives on, and end with an empty one.
    let done = unsafe {
        D3DPreprocess(
            code.as_ptr().cast(),
            code.len(),
            None,
            Some(macros.as_ptr()),
            None,
            &mut out,
            Some(&mut errors),
        )
    };
    match (done, out) {
        (Ok(()), Some(b)) => Ok(String::from_utf8_lossy(blob_bytes(&b))
            .trim_end_matches('\0')
            .to_string()),
        (Err(e), _) => Err(complaint(&e, errors)),
        (Ok(()), None) => Err(Error::from(E_FAIL).message()),
    }
}

/// Compiles HLSL. The error is what the compiler says, with `name` and the line in it.
pub fn compile(code: &str, name: &str, entry: &str, profile: &str) -> Result<Vec<u8>, String> {
    let text = |s: &str| CString::new(s).map_err(|e| e.to_string());
    let (name, entry, profile) = (text(name)?, text(entry)?, text(profile)?);
    let flags = D3DCOMPILE_ENABLE_BACKWARDS_COMPATIBILITY
        | D3DCOMPILE_PACK_MATRIX_ROW_MAJOR
        | D3DCOMPILE_OPTIMIZATION_LEVEL1;
    let (mut out, mut errors) = (None, None);
    // SAFETY: All texts live through the call, and it copies what it keeps.
    let done = unsafe {
        D3DCompile(
            code.as_ptr().cast(),
            code.len(),
            PCSTR(name.as_ptr().cast()),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(profile.as_ptr().cast()),
            flags,
            0,
            &mut out,
            Some(&mut errors),
        )
    };
    match (done, out) {
        (Ok(()), Some(b)) => Ok(blob_bytes(&b).to_vec()),
        (Err(e), _) => Err(complaint(&e, errors)),
        (Ok(()), None) => Err(Error::from(E_FAIL).message()),
    }
}

/// The first error of the compiler, with the line of the author's own file.
pub fn trouble(file: &str, complaint: &str) -> Trouble {
    let (line, text) = match COMPLAINT.captures(complaint) {
        Some(c) => (c[1].parse().unwrap_or(0), c[2].trim().to_string()),
        None => (0, complaint.lines().next().unwrap_or("").trim().to_string()),
    };
    Trouble {
        file: file.into(),
        line,
        text,
    }
}

/// One number of a shader, and where the shader looks for it.
struct Place {
    name: String,
    at: usize,
    size: usize,
    /// More than 0 for an array: then each entry starts at 16 bytes from the one before.
    entries: usize,
    whole: bool,
    used: bool,
}

/// What one of the two shaders of a program reads.
pub struct Stage {
    places: Vec<Place>,
    size: usize,
    /// One bit for each picture.
    pub slots: u32,
}

impl Stage {
    /// The shader's numbers as it wants them in memory. Unknown ones stay 0.
    pub fn fill(&self, value: impl Fn(&str) -> Option<Vec<f32>>) -> Vec<u8> {
        let mut data = vec![0; self.size.next_multiple_of(16)];
        for p in self.places.iter().filter(|p| p.used) {
            let Some(x) = value(&p.name) else { continue };
            let step = if p.entries > 0 && x.len() == p.entries {
                16
            } else {
                4
            };
            for (i, x) in x.iter().enumerate() {
                let at = p.at + i * step;
                if at + 4 > (p.at + p.size.max(4)).min(data.len()) {
                    break;
                }
                let x = if p.whole {
                    (*x as i32).to_le_bytes()
                } else {
                    x.to_le_bytes()
                };
                data[at..at + 4].copy_from_slice(&x);
            }
        }
        data
    }

    fn read(code: &[u8]) -> windows_core::Result<Stage> {
        let mut stage = Stage {
            places: Vec::new(),
            size: 0,
            slots: 0,
        };
        // SAFETY: `code` comes from the compiler. The reflection object owns everything it returns
        // and lives to the end of this function.
        unsafe {
            let mut p = std::ptr::null_mut::<c_void>();
            D3DReflect(
                code.as_ptr().cast(),
                code.len(),
                &ID3D11ShaderReflection::IID,
                &mut p,
            )?;
            let about = ID3D11ShaderReflection::from_raw(p);
            let mut desc = D3D11_SHADER_DESC::default();
            about.GetDesc(&mut desc)?;
            for i in 0..desc.BoundResources {
                let mut b = D3D11_SHADER_INPUT_BIND_DESC::default();
                about.GetResourceBindingDesc(i, &mut b)?;
                if b.Type == D3D_SIT_TEXTURE && b.BindPoint < 32 {
                    stage.slots |= 1 << b.BindPoint;
                }
            }
            if desc.ConstantBuffers == 0 {
                return Ok(stage);
            }
            let Some(buffer) = about.GetConstantBufferByIndex(0) else {
                return Ok(stage);
            };
            let mut desc = D3D11_SHADER_BUFFER_DESC::default();
            buffer.GetDesc(&mut desc)?;
            stage.size = desc.Size as usize;
            for i in 0..desc.Variables {
                let Some(v) = buffer.GetVariableByIndex(i) else {
                    continue;
                };
                let mut desc = D3D11_SHADER_VARIABLE_DESC::default();
                v.GetDesc(&mut desc)?;
                let mut kind = D3D11_SHADER_TYPE_DESC::default();
                if let Some(t) = v.GetType() {
                    t.GetDesc(&mut kind)?;
                }
                stage.places.push(Place {
                    name: desc.Name.to_string().unwrap_or_default(),
                    at: desc.StartOffset as usize,
                    size: desc.Size as usize,
                    entries: kind.Elements as usize,
                    whole: matches!(kind.Type, D3D_SVT_INT | D3D_SVT_BOOL | D3D_SVT_UINT),
                    used: desc.uFlags & D3D_SVF_USED.0 as u32 != 0,
                });
            }
        }
        Ok(stage)
    }
}

/// A shader pair on the card.
pub struct Program {
    pub vs: ID3D11VertexShader,
    pub ps: ID3D11PixelShader,
    pub layout: ID3D11InputLayout,
    pub stages: [Stage; 2],
    pub buffers: [Option<ID3D11Buffer>; 2],
    pub materials: HashMap<String, (String, Vec<f32>)>,
    pub pictures: Vec<(usize, Option<String>)>,
}

impl Program {
    /// Compiles both shaders. `names` appear in errors.
    pub fn new(device: &ID3D11Device, source: Source, names: [&str; 2]) -> Result<Program, String> {
        let vertex = compile(&source.vertex, names[0], "entry", "vs_5_0")?;
        let pixel = compile(&source.pixel, names[1], "entry", "ps_5_0")?;
        Program::load(device, source, &vertex, &pixel).map_err(|e| e.message())
    }

    fn load(
        device: &ID3D11Device,
        source: Source,
        vertex: &[u8],
        pixel: &[u8],
    ) -> windows_core::Result<Program> {
        let point = |i, name: &str, kind: &str| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: s!("POINT"),
            SemanticIndex: i,
            Format: if kind.starts_with("uint") {
                DXGI_FORMAT_R32G32B32A32_UINT
            } else {
                DXGI_FORMAT_R32G32B32A32_FLOAT
            },
            // The places of the fields in `gpu::Vertex`.
            AlignedByteOffset: match name {
                "a_Position" | "a_PositionVec4" => 0,
                "a_TexCoord" | "a_TexCoordVec4" => 16,
                "a_Color" => 32,
                "a_TexCoordC1" | "a_TexCoordVec4C1" => 48,
                "a_TexCoordC2" | "a_TexCoordVec4C2" => 64,
                _ => 80,
            },
            ..Default::default()
        };
        let mut points: Vec<_> = source
            .points
            .iter()
            .zip(0..)
            .map(|((kind, name), i)| point(i, name, kind))
            .collect();
        if points.is_empty() {
            // A layout needs at least one entry, even for a shader that takes none.
            points.push(point(0, "", ""));
        }
        let (mut vs, mut ps, mut layout) = (None, None, None);
        // SAFETY: The code comes from the compiler, and the outputs are locals.
        unsafe {
            device.CreateVertexShader(vertex, None, Some(&mut vs))?;
            device.CreatePixelShader(pixel, None, Some(&mut ps))?;
            device.CreateInputLayout(&points, vertex, Some(&mut layout))?;
        }
        let stages = [Stage::read(vertex)?, Stage::read(pixel)?];
        let buffer = |s: &Stage| {
            (s.size > 0)
                .then(|| {
                    let size = s.size.next_multiple_of(16);
                    changing(device, size, D3D11_BIND_CONSTANT_BUFFER)
                })
                .transpose()
        };
        Ok(Program {
            vs: made(vs)?,
            ps: made(ps)?,
            layout: made(layout)?,
            buffers: [buffer(&stages[0])?, buffer(&stages[1])?],
            stages,
            materials: source.materials,
            pictures: source.pictures,
        })
    }

    /// One of Wallpaper Engine's shader pairs.
    pub fn translated(
        device: &ID3D11Device,
        files: &Files,
        pair: [&str; 2],
        given: &Switches,
        have: &dyn Fn(usize) -> bool,
    ) -> Result<Program, String> {
        let build = |packed| {
            let source = translate(files, pair, given, have, packed)?;
            Program::new(device, source, pair)
        };
        build(false).or_else(|e| {
            // Some authors read their arrays as rows of four numbers.
            if e.contains("X3121") {
                build(true)
            } else {
                Err(e)
            }
        })
    }

    pub fn reads(&self, slot: usize) -> bool {
        (self.stages[0].slots | self.stages[1].slots) >> slot & 1 == 1
    }

    /// Whether it uses an input whose name starts like this.
    pub fn asks(&self, start: &str) -> bool {
        let places = self.stages.iter().flat_map(|s| &s.places);
        places
            .into_iter()
            .any(|p| p.used && p.name.starts_with(start))
    }
}

#[cfg(test)]
mod tests {
    use super::super::gpu::{Card, Gpu};
    use super::*;

    fn files(list: &[(&'static str, &'static str)]) -> Files {
        let mut f = Files::new(Box::new(|_| None));
        for (name, text) in list {
            f.build_in(*name, text.as_bytes());
        }
        f
    }

    const VERTEX: &str = "
        #include \"common.h\"
        uniform mat4 g_ModelViewProjectionMatrix;
        attribute vec3 a_Position;
        attribute vec2 a_TexCoord;
        varying vec4 v_Second;
        varying vec2 v_First;
        void main() {
            gl_Position = mul(vec4(a_Position, 1.0), g_ModelViewProjectionMatrix);
            v_First = a_TexCoord;
            v_Second = CAST4(HALF);
        }";
    const PIXEL: &str = "
        // [COMBO] {\"material\":\"x\",\"combo\":\"mode\",\"default\":1}
        uniform sampler2D g_Texture0; // {\"default\":\"util/white\"}
        uniform sampler2D g_Texture1; // {\"combo\":\"MASK\"}
        uniform float u_Strength; // {\"material\":\"Strength\",\"default\":0.25}
        uniform float g_AudioSpectrum16Left[16];
        varying vec2 v_First;
        varying vec4 v_Second;
        void main() {
            vec4 c = texSample2D(g_Texture0, v_First) * mix(1.0, u_Strength, v_Second.x);
        #if MASK
            c *= texSample2D(g_Texture1, v_First).r;
        #endif
        #if MODE == 1
            c.r += g_AudioSpectrum16Left[int(v_First.x * 15.0)] + mod(v_First.y, 0.5);
        #endif
            gl_FragColor = c;
        }";

    #[test]
    fn translates_and_compiles() {
        let f = files(&[
            ("shaders/common.h", "#define HALF 0.5\n"),
            ("shaders/a.vert", VERTEX),
            ("shaders/a.frag", PIXEL),
        ]);
        let gpu = Gpu::new(Card::Software).unwrap();
        let no = |_: usize| false;
        let p = Program::translated(&gpu.device, &f, ["a", "a"], &Switches::new(), &no).unwrap();
        assert_eq!(p.materials["u_Strength"], ("strength".into(), vec![0.25]));
        assert_eq!(p.pictures[0], (0, Some("util/white".into())));
        assert!(p.reads(0) && !p.reads(1));
        let data = p.stages[1].fill(|name| match name {
            "u_Strength" => Some(vec![2.]),
            "g_AudioSpectrum16Left" => Some((0..16).map(|i| i as f32).collect()),
            _ => None,
        });
        let at = |i: usize| f32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        assert_eq!((at(0), at(16), at(32), at(16 * 16)), (2., 0., 1., 15.));

        let given = Switches::from([("MODE".into(), 0)]);
        let yes = |i: usize| i == 1;
        let p = Program::translated(&gpu.device, &f, ["a", "a"], &given, &yes).unwrap();
        assert!(p.reads(0) && p.reads(1));
    }

    #[test]
    fn keeps_the_values_of_global_variables() {
        let code = "\nconst float A = 1.;\nfloat2 b[2] = { float2(1, 2), float2(3, 4) }, c;\n\
            struct S { float x; };\nstatic const int D = 2;\nfloat f(float x);\n\
            float f(float x) { const float y = x; return y; }\nfloat e;\n";
        let wanted = code
            .replace("const float A", "static const float A")
            .replace("float2 b", "static float2 b")
            .replace("float e;", "static float e;");
        assert_eq!(with_static(code), wanted);
        // The compiler sees no input but the one that is there.
        let code = format!(
            "cbuffer Numbers : register(b0) {{ float u; }}\n{}\n\
             float4 entry() : SV_TARGET {{ return u + A + b[1].x + f(D); }}",
            with_static(code)
        );
        let stage = Stage::read(&compile(&code, "a", "entry", "ps_5_0").unwrap()).unwrap();
        assert_eq!(stage.places.len(), 1);
    }

    #[test]
    fn errors_name_the_line() {
        let code = "float4 color(float2 uv) {\n    float x = uv.x;\n    return glow(x);\n}\n";
        let wrapped = format!(
            "#define ONE 1\n\n#line 1 \"glow.hlsl\"\n{code}\n\
             float4 entry(float4 p : SV_POSITION) : SV_TARGET {{ return color(p.xy); }}"
        );
        let e = compile(&wrapped, "glow.hlsl", "entry", "ps_5_0").unwrap_err();
        let t = trouble("glow.hlsl", &e);
        assert_eq!((t.file.as_str(), t.line), ("glow.hlsl", 3), "{e}");
        assert!(t.text.contains("glow"), "{e}");
        let f = files(&[("shaders/a.vert", VERTEX), ("shaders/a.frag", PIXEL)]);
        let e = translate(&f, ["a", "a"], &Switches::new(), &|_| false, false);
        assert_eq!(e.err().as_deref(), Some("missing shaders/common.h"));
    }
}
