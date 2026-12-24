//! A scene that plays: its layers, its scripts, and what happens from one picture to the next.

mod stage;

use self::stage::Stage;
use super::bloom::Glow;
use super::compose::{Found, PLAIN, Studio, Tone, Use, Wish, quad};
use super::files::Files;
use super::film::Film;
use super::gpu::{Blend, Gpu, Target};
use super::layer::{Layer, Material, Name, Notes, Piece, Reading, describe, timelines};
use super::math::*;
use super::native::{self, Date};
use super::particle::Now;
use super::script::{Mistake, Script};
use super::setting::{Clock, Clocks, Setting, User};
use super::shader::{Program, Source, Switches, trouble};
use super::tex::{self, Frame, Picture};
use super::text::Fonts;
use super::value::list;
use super::{Trouble, Wants};
use crate::look::Fit;
use crate::song::{Playback, Song};
use crate::text::Lang;
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA, ERROR_NOT_SUPPORTED};
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::IWICImagingFactory;
use windows_core::{Error, Result};

/// Parents of parents that are looked at. More are a mistake, or a circle.
const DEPTH: usize = 64;
/// The longest step that things move at once, for instance after a pause.
const LONGEST_STEP: f64 = 0.1;
/// The setting that holds the video to play in place of the picture at the back.
pub const BACK: &str = "$back";
const VIDEOS: [&str; 7] = ["mp4", "webm", "m4v", "mov", "wmv", "avi", "mkv"];

/// What was decided before a scene starts.
pub struct Start {
    /// The scene file.
    pub main: String,
    /// What the person picked, and the author's value for everything else.
    pub values: User,
    /// Those of `values` that are colours.
    pub colors: Vec<String>,
    /// A video to play in place of the picture at the back.
    pub back: Option<String>,
    /// Lies on top of another wallpaper, so nothing of it is black where it has no layers. Then `back`
    /// is a picture or video of that wallpaper.
    pub over: bool,
    pub fit: Fit,
    /// Of the picture to draw, and of the display.
    pub size: (u32, u32),
    pub display: (u32, u32),
    /// Samples for each pixel.
    pub smooth: u32,
    /// For the names of days and months.
    pub lang: Lang,
}

/// What happens around a scene at this moment.
pub struct Input<'a> {
    /// Seconds since the start, without the pauses.
    pub time: f64,
    pub step: f64,
    /// 0 at midnight, 1 at the next one.
    pub day: f64,
    pub date: Date,
    pub levels: &'a [f32; 128],
    /// 0 to 1 from the top left corner.
    pub mouse: [f32; 2],
    pub down: bool,
}

/// How the scene lies on the picture that is drawn.
pub struct View {
    pub size: (u32, u32),
    /// From the units of the scene to -1 to 1, with y up.
    pub matrix: Matrix,
    /// Pixels for one unit, across and down.
    pub scale: [f32; 2],
}

impl View {
    fn new(canvas: [f32; 2], size: (u32, u32), fit: Fit, zoom: f32) -> View {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let (across, down) = (w / canvas[0], h / canvas[1]);
        let scale = match fit {
            Fit::Cover => [across.max(down); 2],
            Fit::Contain => [across.min(down); 2],
            Fit::Stretch => [across, down],
        };
        let scale = scale.map(|s| s * zoom);
        let to_middle = moved(-canvas[0] / 2., -canvas[1] / 2., 0.);
        let matrix = multiply(
            &to_middle,
            &scaled(2. * scale[0] / w, 2. * scale[1] / h, 1.),
        );
        View {
            size,
            matrix,
            scale,
        }
    }

    /// The same for particles with depth, seen from in front of the middle of the screen, where the
    /// plane at 0 looks as large as without. The other number says how far in front.
    pub fn deep(&self, degrees: f32) -> (Matrix, f32) {
        let half = self.size.1 as f32 / self.scale[1] / 2.;
        let far = half / (degrees.clamp(1., 179.) / 2.).to_radians().tan();
        let mut lens = IDENTITY;
        lens[2] = [0., 0., 0., -1. / far];
        (multiply(&self.matrix, &lens), far)
    }
}

pub struct Scene {
    pub gpu: Gpu,
    pub wic: IWICImagingFactory,
    pub files: Files,
    pub fonts: Fonts,
    pub notes: Notes,
    pub studio: Studio,
    pub glow: Glow,
    pub white: ID3D11ShaderResourceView,
    /// Puts a finished layer on the screen, as it is or mixed with what lies behind it.
    pub copying: Material,
    pub mixing: Material,
    filling: Material,

    /// From the back to the front.
    pub layers: Vec<Layer>,
    places: HashMap<i64, usize>,
    general: HashMap<String, Setting>,
    clocks: Clocks,
    user: User,
    script: Option<Script>,
    /// What a wallpaper made in Naptop has on top.
    own: Option<Stage>,
    own_day: (f64, Date),
    /// Layers whose scripts want to know about the mouse.
    cursor: Vec<i64>,
    /// Sizes of texts that scripts were not told yet.
    pub sizes: RefCell<Vec<(i64, [f32; 2])>>,
    pictures: RefCell<HashMap<Name, Option<Rc<Picture>>>>,
    /// Pictures that say where an effect works.
    guards: HashSet<Name>,
    /// The pictures of this song and of the one before.
    covers: [Option<Rc<Picture>>; 2],
    cover: Vec<u8>,
    wants: Cell<Wants>,

    /// In units of the scene.
    pub canvas: [f32; 2],
    fit: Fit,
    pub view: View,
    pub smooth: u32,
    /// Of all pictures on the way to the screen.
    pub format: DXGI_FORMAT,
    display: (u32, u32),
    /// What layers are drawn on.
    screen: Option<Rc<Target>>,
    /// The name of the last picture that was shown.
    shown: u64,

    pub time: f64,
    pub step: f32,
    pub day: f32,
    pub levels: [f32; 128],
    pub mouse: [f32; 2],
    pub last_mouse: [f32; 2],
    pub down: bool,
    /// How far the camera has followed the mouse, 0.5 in the middle, with y up.
    pub leaning: [f32; 2],
    pub ambient: [f32; 3],
    pub skylight: [f32; 3],
    /// The frame that a script wants for the layer that is drawn right now.
    pub frames: Cell<Option<Clock>>,
}

/// The shaders that come with Naptop.
fn build_in(files: &mut Files) {
    const FLAT: &str = include_str!("shaders/copy.vert");
    for (name, vertex, pixel) in [
        ("copy", FLAT, include_str!("shaders/copy.frag")),
        ("blend", FLAT, include_str!("shaders/blend.frag")),
        ("text", FLAT, include_str!("shaders/text.frag")),
        ("clear", FLAT, include_str!("shaders/clear.frag")),
        ("fill", FLAT, include_str!("shaders/fill.frag")),
        ("picture", FLAT, include_str!("shaders/picture.frag")),
        ("color", FLAT, include_str!("shaders/color.frag")),
        ("bars", FLAT, include_str!("shaders/bars.frag")),
        ("ring", FLAT, include_str!("shaders/ring.frag")),
        ("dial", FLAT, include_str!("shaders/dial.frag")),
        (
            "flake",
            include_str!("shaders/flake.vert"),
            include_str!("shaders/flake.frag"),
        ),
    ] {
        files.build_in(format!("shaders/naptop_{name}.vert"), vertex.as_bytes());
        files.build_in(format!("shaders/naptop_{name}.frag"), pixel.as_bytes());
    }
    let shape = include_str!("shaders/shape.h");
    files.build_in("shaders/naptop_shape.h", shape.as_bytes());
    let rope = include_str!("shaders/rope.vert");
    files.build_in("shaders/naptop_rope.vert", rope.as_bytes());
}

/// A shader that the author of the wallpaper wrote, with what it can use around it.
fn own_shader(text: &str) -> Source {
    let vertex = "cbuffer Numbers : register(b0) { float4x4 g_ModelViewProjectionMatrix; };\n\
        struct Links { float4 at : SV_POSITION; float2 uv : TEXCOORD0; };\n\
        struct Point { float3 at : POINT0; float2 uv : POINT1; };\n\
        Links entry(Point p) { Links l; l.uv = p.uv;\n\
        l.at = mul(float4(p.at, 1.0), g_ModelViewProjectionMatrix); return l; }\n";
    let pixel = format!(
        "{}#line 1 \"own\"\n{text}\n#line 1 \"naptop\"\n\
         float4 entry(Links l) : SV_TARGET {{ float4 c = color(l.uv); return float4(c.rgb, c.a * g_Color4.a); }}\n",
        include_str!("shaders/own.hlsl")
    );
    Source::plain(
        vertex,
        &pixel,
        &[("float3", "a_Position"), ("float2", "a_TexCoord")],
    )
}

fn broken(why: &str) -> Error {
    Error::new(ERROR_INVALID_DATA.to_hresult(), why)
}

fn on_the_way(p: &Picture) -> bool {
    p.film.as_ref().is_some_and(|f| !f.started)
}

impl Scene {
    pub fn load(mut files: Files, start: &Start, gpu: Gpu) -> Result<Scene> {
        build_in(&mut files);
        if !files.has(&start.main) {
            return Err(ERROR_FILE_NOT_FOUND.into());
        }
        let white = gpu.picture(&[255; 4], (1, 1), DXGI_FORMAT_R8G8B8A8_UNORM, 4)?;
        let mut s = Scene {
            wic: tex::factory()?,
            fonts: Fonts::new()?,
            gpu,
            files,
            notes: Notes::default(),
            studio: Studio::default(),
            glow: Glow::default(),
            white,
            copying: Material::new("naptop_copy", Blend::Alpha),
            mixing: Material::new("naptop_blend", Blend::Alpha),
            filling: Material::new("naptop_fill", Blend::Off),
            layers: Vec::new(),
            places: HashMap::new(),
            general: HashMap::new(),
            clocks: Clocks::default(),
            user: start.values.clone(),
            script: None,
            own: None,
            own_day: (0., Date::default()),
            cursor: Vec::new(),
            sizes: RefCell::default(),
            pictures: RefCell::default(),
            guards: HashSet::new(),
            covers: [None, None],
            cover: Vec::new(),
            wants: Cell::default(),
            canvas: [1920., 1080.],
            fit: start.fit,
            view: View::new([1920., 1080.], start.size, start.fit, 1.),
            smooth: start.smooth,
            format: DXGI_FORMAT_R8G8B8A8_UNORM,
            display: start.display,
            screen: None,
            shown: 0,
            time: 0.,
            step: 0.,
            day: 0.,
            levels: [0.; 128],
            mouse: [0.5; 2],
            last_mouse: [0.5; 2],
            down: false,
            leaning: [0.5; 2],
            ambient: [0.3; 3],
            skylight: [0.3; 3],
            frames: Cell::new(None),
        };
        if start.main == native::FILE {
            s.open_own(start)?;
            return Ok(s);
        }
        let file = s.files.json(&start.main);
        let mut file = file.ok_or_else(|| broken("the scene file is broken"))?;
        if let Some(path) = &start.back {
            s.user.insert(BACK.into(), json!(path));
        }
        s.open(&mut file, &start.colors)?;
        Ok(s)
    }

    fn open(&mut self, file: &mut Value, colors: &[String]) -> Result<()> {
        let mut pieces: Vec<(Option<i64>, Piece)> = Vec::new();
        let mut general = file["general"].take();
        let flat = general["orthogonalprojection"].take();
        if flat.is_null() || flat == false {
            return Err(ERROR_NOT_SUPPORTED.into());
        }
        let reading = self.reading();
        let own = reading.take_out(&mut general);
        let settings: HashMap<String, Setting> = general
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), reading.setting(v)))
            .collect();
        let mut layers = Vec::new();
        if let Value::Array(objects) = file["objects"].take() {
            for (i, o) in objects.into_iter().enumerate() {
                let id = o["id"].as_i64().unwrap_or(-2 - i as i64);
                let (layer, scripts) = reading.layer(o, id);
                layers.push(layer);
                pieces.extend(scripts.into_iter().map(|p| (Some(id), p)));
            }
        }
        pieces.extend(own.into_iter().map(|p| (None, p)));
        self.general = settings;
        self.layers = layers;
        self.sort_out();
        let side = |key: &str| flat[key].as_f64().filter(|x| *x >= 1.).map(|x| x as f32);
        if let (Some(w), Some(h)) = (side("width"), side("height")) {
            self.canvas = [w, h];
        } else if let Some(l) = self.layers.iter().find(|l| l.shows_file()) {
            self.canvas = self.size(l).map(|x| x.max(1.));
        }
        self.ambient = self.about_three("ambientcolor", 0.3);
        self.skylight = self.about_three("skylightcolor", 0.3);
        self.look();
        self.put_back();
        self.start_scripts(pieces, colors);
        self.listen();
        Ok(())
    }

    pub fn reading(&self) -> Reading<'_> {
        Reading {
            files: &self.files,
            user: &self.user,
            clocks: &self.clocks,
            notes: &self.notes,
        }
    }

    /// Works out again what follows from the list of layers.
    fn sort_out(&mut self) {
        let places = self.layers.iter().enumerate();
        self.places = places.map(|(i, l)| (l.id, i)).collect();
        let effects = self.layers.iter().flat_map(|l| &l.effects);
        let guards = effects.filter_map(|e| e.guard()).map(|g| g.0.clone());
        self.guards = guards.collect();
    }

    fn look(&mut self) {
        let zoom = self.about("zoom", 1.).clamp(0.01, 100.);
        self.view = View::new(self.canvas, self.view.size, self.fit, zoom);
    }

    /// Lets the video of the person take the place of the picture at the back.
    fn put_back(&mut self) {
        if !self.user.contains_key(BACK) {
            return;
        }
        let first = self.layers.iter().position(|l| l.shows_file());
        let [w, h] = first.map_or(self.canvas, |i| self.size(&self.layers[i]));
        // Finding out the size can load the old picture.
        self.pictures.borrow_mut().clear();
        let new = |old| Name::Picked(BACK.into(), old);
        if let Some(i) = first {
            let l = &mut self.layers[i];
            l.put("size", json!(format!("{w} {h}")));
            if let Some(m) = &mut l.material {
                m.pictures[0] = Some(new(m.pictures[0].take().map(Box::new)));
            }
            return;
        }
        let mut l = Layer::new(-1, new(None));
        l.put("size", json!(format!("{w} {h}")));
        l.put("origin", json!(format!("{} {} 0", w / 2., h / 2.)));
        self.layers.insert(0, l);
        self.sort_out();
    }

    fn start_scripts(&mut self, pieces: Vec<(Option<i64>, Piece)>, colors: &[String]) {
        if pieces.is_empty() {
            // Only scripts look at what the files said about a layer.
            self.layers.iter_mut().for_each(Layer::forget_json);
            return;
        }
        let script = match Script::new(include_str!("prelude.js")) {
            Ok(s) => s,
            Err(e) => return self.notes.add("", e.text),
        };
        let frames = pieces
            .iter()
            .any(|p| p.1.text.contains("getTextureAnimation"));
        let general: Map<String, Value> = self
            .general
            .iter()
            .map(|(k, s)| (k.clone(), s.value().clone()))
            .collect();
        self.call(&script, "scene", &Value::Object(general));
        for l in &self.layers {
            let mut all = Vec::new();
            timelines(l.json(), &mut all);
            let picture = l.material.as_ref().filter(|_| frames && l.shows_file());
            let picture = picture.and_then(|m| self.picture(m.pictures[0].as_ref()?));
            let frames = picture.filter(|p| !p.frames.is_empty()).map(|p| {
                let seconds = p.frames.iter().map(|f| f.time).sum();
                [p.frames.len() as f32, seconds]
            });
            let about = describe(l, &all, self.size(l), frames);
            self.call(&script, "layer", &about);
        }
        let mut wants = self.wants.get();
        for (layer, p) in &pieces {
            wants.sound |= p.text.contains("registerAudioBuffers");
            let mouse = [
                "input.cursor",
                "cursorWorldPosition",
                "cursorScreenPosition",
            ];
            wants.mouse |= mouse.iter().any(|w| p.text.contains(w));
            let own = !p.path.contains('.');
            let about = json!({ "layer": layer, "path": p.path, "own": own, "text": p.text,
                "value": p.value, "properties": p.properties, "follow": p.follow, "timeline": p.clock });
            self.call(&script, "script", &about);
        }
        let [w, h] = self.canvas;
        let about = json!({ "user": self.user, "colors": colors, "canvas": format!("{w} {h}"),
            "screen": format!("{} {}", self.display.0, self.display.1) });
        let answer = self.call(&script, "start", &about);
        let cursor = list(&answer["cursor"]).iter().filter_map(Value::as_i64);
        self.cursor = cursor.collect();
        wants.mouse |= !self.cursor.is_empty();
        wants.song |= answer["song"] == true;
        self.wants.set(wants);
        self.script = Some(script);
    }

    /// Calls a function of the scripts' own world, and writes down what went wrong.
    fn call(&self, script: &Script, name: &str, value: &Value) -> Value {
        let levels = (name == "tick").then_some(&self.levels[..]);
        match script.call(name, value, levels) {
            Ok(v) => v,
            Err(Mistake { endless: true, .. }) => {
                let cut = script.call("cut", &Value::Null, None).unwrap_or_default();
                let file = cut.as_str().unwrap_or("");
                self.notes
                    .add(file, "this script took too long and was stopped");
                Value::Null
            }
            Err(m) => {
                self.notes.push(Trouble {
                    file: String::new(),
                    line: m.line,
                    text: m.text,
                });
                Value::Null
            }
        }
    }

    /// Finds out what the files of the scene listen to. Shaders tell it when they are built.
    fn listen(&self) {
        let mut wants = self.wants.get();
        for l in &self.layers {
            if let Some(p) = &l.particles {
                wants.mouse |= p.system.kind.follows_mouse();
                wants.sound |= p.system.kind.follows_sound();
            }
            let pictures = l.materials().flat_map(|m| m.pictures.iter().flatten());
            wants.song |= pictures
                .into_iter()
                .any(|n| matches!(n, Name::Picked(key, _) if key.starts_with("$media")));
        }
        wants.mouse |= self.follows_mouse();
        self.wants.set(wants);
    }

    fn follows_mouse(&self) -> bool {
        self.yes("cameraparallax") && self.about("cameraparallaxmouseinfluence", 0.) != 0.
    }

    pub fn wants(&self) -> Wants {
        self.wants.get()
    }

    pub fn troubles(&self) -> Vec<Trouble> {
        self.notes.all()
    }

    /// Whether a video inside of the scene has not shown its first picture yet.
    pub fn waits(&self) -> bool {
        let pictures = self.pictures.borrow();
        pictures.values().flatten().any(|p| on_the_way(p))
    }

    /// A number that belongs to the whole scene.
    pub fn about(&self, key: &str, usual: f32) -> f32 {
        let setting = self.general.get(key);
        setting.map_or(usual, |s| s.number(self.time, usual))
    }

    pub fn about_three(&self, key: &str, usual: f32) -> [f32; 3] {
        let few = self.general.get(key).map(|s| s.few(self.time));
        few.map_or([usual; 3], |f| f.three([usual; 3]))
    }

    fn yes(&self, key: &str) -> bool {
        self.general.get(key).is_some_and(|s| s.yes(self.time))
    }

    pub fn layer(&self, id: i64) -> Option<&Layer> {
        self.places.get(&id).map(|&i| &self.layers[i])
    }

    fn parents<'a>(&'a self, l: &'a Layer) -> impl Iterator<Item = &'a Layer> {
        let up = |l: &&Layer| l.parent.and_then(|p| self.layer(p));
        std::iter::successors(Some(l), up).take(DEPTH)
    }

    /// The outermost layer that this one belongs to.
    pub fn top<'a>(&'a self, l: &'a Layer) -> &'a Layer {
        self.parents(l).last().unwrap_or(l)
    }

    /// Whether something that can be seen needs the picture of this layer.
    fn lends(&self, id: i64, deep: u32) -> bool {
        let mut users = self.layers.iter().filter(|l| l.uses.contains(&id));
        deep < 4 && users.any(|l| self.visible_now(l) || self.lends(l.id, deep + 1))
    }

    fn visible_now(&self, l: &Layer) -> bool {
        self.parents(l).all(|l| l.yes("visible", self.time, true))
    }

    /// From the units of a layer to those of the scene.
    pub fn world(&self, l: &Layer) -> Matrix {
        if let Some(m) = l.world.get() {
            return m;
        }
        let mut m = IDENTITY;
        for l in self.parents(l) {
            let mut scale = l.three("scale", self.time, 1.);
            if scale[2] == 0. {
                // Flat things have no depth anyway, and this keeps the way back.
                scale[2] = 1.;
            }
            let at = l.three("origin", self.time, 0.);
            let own = placed(at, l.three("angles", self.time, 0.), scale);
            m = multiply(&m, &own);
        }
        let [x, y] = self.lean(self.top(l));
        let [a, b] = if l.is_text { self.anchor(l) } else { [0.; 2] };
        let m = multiply(&m, &moved(x + a, y + b, 0.));
        l.world.set(Some(m));
        m
    }

    /// How far a layer moves because the camera follows the mouse.
    pub fn lean(&self, l: &Layer) -> [f32; 2] {
        if !self.yes("cameraparallax") {
            return [0.; 2];
        }
        let depth = l.two("parallaxDepth", self.time).unwrap_or([1.; 2]);
        let at = l.three("origin", self.time, 0.);
        let amount = self.about("cameraparallaxamount", 0.5);
        [0, 1].map(|i| {
            let mouse = (0.5 - self.leaning[i]) * self.canvas[i];
            (at[i] - self.canvas[i] / 2. + mouse) * depth[i] * amount
        })
    }

    /// Texts can stay at an edge of the screen when the scene is cut off there.
    fn anchor(&self, l: &Layer) -> [f32; 2] {
        let edge = l.text("anchor");
        let side = |less: &str, more: &str| {
            f32::from(u8::from(edge.contains(less))) - f32::from(u8::from(edge.contains(more)))
        };
        let seen = self.in_view();
        let cut = [0, 1].map(|i| (self.canvas[i] - seen[i]) / 2.);
        [
            cut[0] * side("left", "right"),
            cut[1] * side("bottom", "top"),
        ]
    }

    /// How much of the scene is on the screen, in its units.
    pub fn in_view(&self) -> [f32; 2] {
        let [x, y] = self.view.scale;
        [self.view.size.0 as f32 / x, self.view.size.1 as f32 / y]
    }

    pub fn size(&self, l: &Layer) -> [f32; 2] {
        if let Some([x0, y0, x1, y1]) = l.square {
            return [x1 - x0, y1 - y0].map(|x| x * self.canvas[1]);
        }
        if let Some(s) = l.two("size", self.time).filter(|_| !l.full) {
            return s;
        }
        let file = l.shows_file().then_some(l.material.as_ref()).flatten();
        let picture = file.and_then(|m| self.picture(m.pictures[0].as_ref()?));
        match picture {
            Some(p) => match p.frames.first() {
                Some(f) => [f.w, f.h],
                None => p.size,
            },
            None => self.canvas,
        }
    }

    /// The frame of a moving picture that is due now.
    pub fn frame_of<'a>(&self, p: &'a Picture) -> Option<&'a Frame> {
        let Some(clock) = self.frames.get() else {
            return p.frame_at((self.time % 28800.) as f32);
        };
        let count = p.frames.len() as f64;
        let seconds: f64 = p.frames.iter().map(|f| f64::from(f.time)).sum();
        let frame = clock.at(self.time, count / seconds.max(1e-3));
        p.frames.get(frame.rem_euclid(count.max(1.)) as usize)
    }

    /// The larger side of the display.
    fn side(&self) -> u32 {
        self.display.0.max(self.display.1)
    }

    pub fn picture(&self, name: &Name) -> Option<Rc<Picture>> {
        let held = self.pictures.borrow().get(name).cloned();
        let p = held.unwrap_or_else(|| {
            let p = self.open_picture(name);
            self.pictures.borrow_mut().insert(name.clone(), p.clone());
            p
        });
        match name {
            // The author's own when nothing was picked. It is not kept under both names: a video only
            // goes on when its picture has a single owner.
            Name::Picked(key, Some(old)) if p.is_none() && !key.starts_with("$media") => {
                self.picture(old)
            }
            _ => p,
        }
    }

    fn open_picture(&self, name: &Name) -> Option<Rc<Picture>> {
        let (file, picture) = match name {
            Name::File(file) => (&**file, self.open_file(file, self.guards.contains(name))),
            Name::Picked(key, _) => {
                let song = match &**key {
                    "$mediaThumbnail" => self.covers[0].clone(),
                    "$mediaPreviousThumbnail" => self.covers[1].clone(),
                    _ => None,
                };
                let value = self.user.get(&**key).and_then(Value::as_str);
                let own = match value.filter(|v| !v.is_empty()) {
                    Some(v) if song.is_none() => self.open_picked(v),
                    _ => return song,
                };
                if own.is_err() {
                    self.notes.add(key, "the picked file cannot be opened");
                    return None;
                }
                (&**key, own)
            }
            _ => return None,
        };
        match picture {
            Ok(p) => {
                // It may lie where one was that is gone.
                p.views.iter().for_each(|v| self.plan().renew(v));
                Some(Rc::new(p))
            }
            Err(e) => {
                self.notes.add(file, e);
                None
            }
        }
    }

    fn open_file(&self, file: &str, guard: bool) -> std::result::Result<Picture, String> {
        let missing = || "missing".to_string();
        let (head, _) = self.files.head(file, tex::HEAD).ok_or_else(missing)?;
        if let Some(v) = tex::video(&head) {
            let (at, start, _) = self.files.part(file).ok_or_else(missing)?;
            let size = v.size.map(|x| x as f32);
            return self.film((at, start + v.at, v.len), Some(size));
        }
        let bytes = self.files.read(file).ok_or_else(missing)?;
        if file.ends_with(".tex") {
            tex::load(&self.gpu, &self.wic, &bytes, self.side(), guard)
        } else {
            self.still(&bytes).map_err(|e| e.message())
        }
    }

    /// Something that the person picked.
    fn open_picked(&self, value: &str) -> std::result::Result<Picture, String> {
        let missing = || "missing".to_string();
        let end = value.rsplit('.').next().unwrap_or("").to_lowercase();
        let (file, size) = self.files.picked(value).ok_or_else(missing)?;
        if VIDEOS.contains(&&*end) {
            return self.film((file, 0, size), None);
        }
        let bytes = Files::all(file, size).ok_or_else(missing)?;
        self.still(&bytes).map_err(|e| e.message())
    }

    fn still(&self, bytes: &[u8]) -> Result<Picture> {
        // In a wallpaper made in Naptop a large photo can be shown small.
        let own = self.own.is_some();
        let i = tex::decode(&self.wic, bytes, tex::spare(self.side()), own)?;
        let size = (i.w, i.h);
        let view = if own {
            self.gpu.shrinking(&i.rgba, size)?
        } else {
            self.gpu
                .picture(&i.rgba, size, DXGI_FORMAT_R8G8B8A8_UNORM, i.w * 4)?
        };
        Ok(Picture::plain(view, i.full.0 as f32, i.full.1 as f32))
    }

    fn film(
        &self,
        from: (std::fs::File, u64, u64),
        size: Option<[f32; 2]>,
    ) -> std::result::Result<Picture, String> {
        let film = Film::open(&self.gpu, from, size, self.display).map_err(|e| e.message())?;
        let mut p = Picture::plain(film.view.clone(), film.full[0], film.full[1]);
        p.film = Some(film);
        Ok(p)
    }

    pub fn build(
        &self,
        shader: &[Rc<str>; 2],
        switches: &Switches,
        have: u32,
    ) -> Option<Rc<Program>> {
        let pair = [&*shader[0], &*shader[1]];
        let have = |slot| have >> slot & 1 == 1;
        let own = pair[1].strip_prefix(stage::OWN);
        let own = own.and_then(|n| Some(n.split_once(':')?.1));
        let made = match own {
            Some(file) => {
                let source = own_shader(&self.files.text(file).unwrap_or_default());
                Program::new(&self.gpu.device, source, ["naptop", "own"])
            }
            None => Program::translated(&self.gpu.device, &self.files, pair, switches, &have),
        };
        match made {
            Ok(p) => {
                let mut wants = self.wants.get();
                let asks = |names: &[&str]| names.iter().any(|n| p.asks(n));
                wants.sound |= asks(&["g_AudioSpectrum", "naptop_Levels"]);
                wants.mouse |= asks(&["g_Pointer", "g_Parallax"]);
                if own.is_some() {
                    wants.sound |= p.asks("sound");
                    wants.mouse |= p.asks("mouse");
                }
                self.wants.set(wants);
                Some(Rc::new(p))
            }
            Err(e) => {
                self.notes.push(match own {
                    // What Naptop put around it is right, so the function must be missing.
                    Some(file) if e.contains("naptop(") => Trouble {
                        file: file.into(),
                        line: 0,
                        text: "there has to be a function float4 color(float2 uv)".into(),
                    },
                    Some(file) => trouble(file, &e),
                    None => trouble(&format!("shaders/{}", shader[1]), &e),
                });
                None
            }
        }
    }

    pub fn screen(&self) -> Option<Rc<Target>> {
        self.screen.clone()
    }

    /// Draws the next picture on `to`, which has the size of the view. False when it would be the
    /// same as the last one: then `to` was not touched.
    pub fn frame(&mut self, now: &Input, to: &Rc<Target>) -> Result<bool> {
        self.advance(now);
        self.paint(to)
    }

    /// Whether it is a wallpaper that was made in Naptop.
    pub fn made_here(&self) -> bool {
        self.own.is_some()
    }

    /// Whether colours can be brighter than white.
    pub fn deep(&self) -> bool {
        self.format == DXGI_FORMAT_R16G16B16A16_FLOAT
    }

    fn paint(&mut self, to: &Rc<Target>) -> Result<bool> {
        self.studio.begin();
        let bloom = self.yes("bloom");
        // Takes twice the memory, so it is only for the better pictures, as in Wallpaper Engine.
        let deep = bloom && self.smooth > 1 && self.yes("hdr");
        let format = if deep {
            DXGI_FORMAT_R16G16B16A16_FLOAT
        } else {
            DXGI_FORMAT_R8G8B8A8_UNORM
        };
        if format != self.format {
            self.format = format;
            self.studio.empty();
        }
        let (w, h) = self.view.size;
        self.screen = if self.smooth > 1 || deep {
            self.target(Use::Screen, w, h, None)
        } else {
            Some(to.clone())
        };
        let Some(screen) = self.screen() else {
            return Err(broken("no room for the picture"));
        };
        let [r, g, b] = self.about_three("clearcolor", 0.);
        let over = self.own.as_ref().is_some_and(Stage::is_over);
        let empty = if over { [0.; 4] } else { [r, g, b, 1.] };
        self.plan().clear(&screen, empty);
        for l in &self.layers {
            // What it has to give is the screen as it is at its turn, not when others ask for it.
            if l.behind && self.lends(l.id, 0) {
                self.finish(l.id);
            }
            if self.visible_now(l) {
                self.show(l);
            }
        }
        // When something for the glow is missing, the picture comes without it.
        if !(deep && self.deep_glow(to).is_some()) {
            if bloom && !deep {
                self.glow(&screen);
            }
            if !Rc::ptr_eq(&screen, to) {
                self.plan().copy(&screen, to, None, false);
            }
        }
        if self.fit == Fit::Contain {
            self.bars(to);
        }
        let mut plan = self.studio.plan.borrow_mut();
        let name = plan.seen(&to.view);
        if name == self.shown {
            plan.drop_all();
            return Ok(false);
        }
        plan.run(&self.gpu)?;
        drop(plan);
        self.shown = name;
        Ok(true)
    }

    /// Black where the scene ends before the screen does.
    fn bars(&self, to: &Rc<Target>) -> Option<()> {
        let m = &self.view.matrix;
        let from = apply(m, 0., 0.);
        let end = apply(m, self.canvas[0], self.canvas[1]);
        let mut vertices = Vec::new();
        let mut bar = |x0: f32, y0: f32, x1: f32, y1: f32| {
            if x1 - x0 > 1e-3 && y1 - y0 > 1e-3 {
                for mut v in quad(x1 - x0, y1 - y0, ALL) {
                    v.at[0] += (x0 + x1) / 2.;
                    v.at[1] += (y0 + y1) / 2.;
                    vertices.push(v);
                }
            }
        };
        bar(-1., -1., from[0], 1.);
        bar(end[0], -1., 1., 1.);
        bar(-1., -1., 1., from[1]);
        bar(-1., end[1], 1., 1.);
        if vertices.is_empty() {
            return None;
        }
        let d = self.draw(Wish {
            vertices,
            tone: Tone {
                color: [0.; 3],
                ..PLAIN
            },
            ..Wish::new(&self.filling, &|_, _| Found::Nothing)
        })?;
        self.plan().paint(d, to, None);
        Some(())
    }

    /// The next picture is drawn even when nothing changed.
    pub fn again(&mut self) {
        self.shown = 0;
    }

    /// Nothing holds the picture that was drawn on any more after this.
    pub fn resize(&mut self, size: (u32, u32), smooth: u32, fit: Fit) {
        self.screen = None;
        self.view.size = size;
        self.smooth = smooth;
        self.fit = fit;
        self.look();
        self.studio.empty();
        self.again();
    }

    fn advance(&mut self, now: &Input) {
        self.time = now.time;
        self.step = now.step.clamp(0., LONGEST_STEP) as f32;
        self.day = now.day as f32;
        self.levels = *now.levels;
        self.last_mouse = std::mem::replace(&mut self.mouse, now.mouse);
        self.down = now.down;
        self.follow_mouse();
        for l in &self.layers {
            l.world.set(None);
        }
        self.run_scripts();
        self.act(now);
        self.move_particles();
        let mut pictures = self.pictures.borrow_mut();
        // Nobody else holds a picture between two frames.
        for p in pictures.values_mut().flatten().filter_map(Rc::get_mut) {
            let Some(f) = &mut p.film else { continue };
            match f.step(&self.gpu, self.step) {
                Ok(true) => {
                    p.views[0].clone_from(&f.view);
                    (p.size, p.stored) = (f.full, f.full);
                    self.studio.plan.borrow_mut().renew(&f.view);
                }
                Ok(false) => {}
                Err(e) => self.notes.add("video", e.message()),
            }
        }
    }

    fn follow_mouse(&mut self) {
        let influence = match self.follows_mouse() {
            true => self.about("cameraparallaxmouseinfluence", 0.),
            false => 0.,
        };
        let delay = self.about("cameraparallaxdelay", 0.1).max(1e-3);
        let part = 1. - (-self.step / delay).exp();
        for (i, at) in [self.mouse[0], 1. - self.mouse[1]].into_iter().enumerate() {
            let goal = 0.5 + (at - 0.5) * influence;
            let left = goal - self.leaning[i];
            // Close enough counts as there, or a still picture would be drawn for ever.
            let near = left.abs() < 1e-4;
            self.leaning[i] = if near {
                goal
            } else {
                self.leaning[i] + left * part
            };
        }
    }

    /// Where the mouse is, in units of the scene.
    fn mouse_at(&self) -> [f32; 2] {
        let back = back(&self.view.matrix).unwrap_or(IDENTITY);
        apply(&back, self.mouse[0] * 2. - 1., 1. - self.mouse[1] * 2.)
    }

    /// Where the mouse is on a layer, measured from its middle.
    fn hit(&self, id: i64) -> Option<Value> {
        let l = self.layer(id)?;
        if !self.visible_now(l) || !l.yes("solid", self.time, true) {
            return None;
        }
        let sh = self.shape(l)?;
        let p = apply(
            &back(&sh.place)?,
            self.mouse[0] * 2. - 1.,
            1. - self.mouse[1] * 2.,
        );
        let inside = p[0].abs() <= sh.size[0] / 2. && p[1].abs() <= sh.size[1] / 2.;
        inside.then(|| json!([id, p[0], p[1]]))
    }

    fn run_scripts(&mut self) {
        let Some(script) = self.script.take() else {
            return;
        };
        let [x, y] = self.mouse_at();
        let hits: Vec<Value> = self.cursor.iter().filter_map(|&id| self.hit(id)).collect();
        let sizes = self.sizes.take();
        let sizes = sizes.iter().map(|(id, s)| json!([id, s[0], s[1]]));
        let (w, h) = (self.display.0 as f32, self.display.1 as f32);
        let about = json!({ "step": self.step, "time": self.time, "day": self.day,
            "at": format!("{x} {y} 0"), "screen": format!("{} {}", self.mouse[0] * w, self.mouse[1] * h),
            "down": self.down, "hits": hits, "sizes": sizes.collect::<Value>() });
        let news = self.call(&script, "tick", &about);
        self.script = Some(script);
        if !news.is_null() {
            self.obey(news);
            for l in &self.layers {
                l.world.set(None);
            }
        }
    }

    /// Does what the scripts want.
    fn obey(&mut self, mut news: Value) {
        for (file, text) in list(&news["errors"]).iter().map(|e| (&e[0], &e[1])) {
            let text = text.as_str().unwrap_or("");
            self.notes.add(file.as_str().unwrap_or(""), text);
        }
        if let Value::Array(made) = news["made"].take() {
            made.into_iter().for_each(|o| self.create(o));
        }
        let gone: Vec<i64> = list(&news["gone"])
            .iter()
            .filter_map(Value::as_i64)
            .collect();
        if let Some(order) = news["order"].as_array() {
            let place: HashMap<i64, usize> = order
                .iter()
                .enumerate()
                .filter_map(|(i, id)| Some((id.as_i64()?, i)))
                .collect();
            self.layers.sort_by_key(|l| place.get(&l.id).copied());
        }
        if !gone.is_empty() {
            self.layers.retain(|l| !gone.contains(&l.id));
            gone.iter().for_each(|&id| self.studio.forget_layer(id));
        }
        self.sort_out();
        if let Value::Array(set) = news["set"].take() {
            for mut change in set {
                let (id, value) = (change[0].take(), change[2].take());
                let path = change[1].as_str().unwrap_or("");
                match id.as_i64() {
                    None => self.put(path, value),
                    Some(id) => {
                        if let Some(&i) = self.places.get(&id) {
                            self.layers[i].put(path, value);
                        }
                    }
                }
            }
        }
        for m in list(&news["moves"]) {
            let Some(clock) = m.as_array().and_then(|m| Clock::read(m.get(1..)?)) else {
                continue;
            };
            if let Some(key) = m[0].as_u64() {
                if let Some(c) = self.clocks.borrow().get(key as usize) {
                    c.set(clock);
                }
            } else if let Some((what, id)) = m[0].as_str().and_then(|k| k.split_once(' ')) {
                let layer = id.parse().ok().and_then(|id| self.layer(id));
                match (what, layer) {
                    ("texture", Some(l)) => l.frames.set(Some(clock)),
                    ("film", Some(l)) => self.play_film(l, clock.on),
                    _ => {}
                }
            }
        }
    }

    fn put(&mut self, key: &str, value: Value) {
        match self.general.get_mut(key) {
            Some(s) => s.put(value),
            None => drop(self.general.insert(key.into(), Setting::fixed(value))),
        }
    }

    // shortcut: a script can stop and start a video, but not jump in it. Add it when a wallpaper does.
    fn play_film(&self, l: &Layer, on: bool) {
        let picture = l.material.as_ref().filter(|_| l.shows_file());
        let picture = picture.and_then(|m| self.picture(m.pictures[0].as_ref()?));
        if let Some(f) = picture.as_ref().and_then(|p| p.film.as_ref()) {
            f.playing.set(on);
        }
    }

    /// Adds a layer that a script made, perhaps like another one.
    fn create(&mut self, o: Value) {
        let Some(id) = o["id"].as_i64() else { return };
        let like = o["like"].as_i64().and_then(|id| self.layer(id));
        let mut all = like.map_or(json!({}), |l| l.json().clone());
        if let (Value::Object(all), Value::Object(o)) = (&mut all, o) {
            all.extend(o);
        }
        // A script from the Workshop calls its files by the names they had before they came into a
        // folder of their own.
        let from = all["workshop"].as_str().unwrap_or("").to_string();
        for key in ["image", "particle"] {
            let file = all[key].as_str().unwrap_or("");
            let own = file.replacen('/', &format!("/workshop/{from}/"), 1);
            if !from.is_empty() && self.files.has(&own) {
                all[key] = json!(own);
            }
        }
        // Its animations get clocks of their own.
        forget_clocks(&mut all);
        let (layer, _) = self.reading().layer(all, id);
        self.layers.push(layer);
    }

    fn move_particles(&mut self) {
        let at = self.mouse_at();
        for i in 0..self.layers.len() {
            let l = &self.layers[i];
            if l.particles.is_none() || l.stopped || !self.visible_now(l) {
                continue;
            }
            let [x, y] = self.lean(self.top(l));
            let tuning = l.tuning(self.time, self.deep());
            let now = Now {
                mouse: [at[0] - x, at[1] - y],
                levels: &self.levels,
                frame: multiply(&self.world(l), &moved(-x, -y, 0.)),
            };
            if let Some(p) = &mut self.layers[i].particles {
                p.system.step(self.step, &tuning, &now);
            }
        }
    }

    /// The person picked something else.
    pub fn set(&mut self, key: &str, value: Value) {
        self.user.insert(key.into(), value.clone());
        for s in self.general.values_mut() {
            s.renew(key, &self.user);
        }
        let mut changed = Vec::new();
        for l in &mut self.layers {
            let values = l.renew(key, &self.user);
            changed.extend(values.into_iter().map(|(k, v)| json!([l.id, k, v])));
        }
        let own = |n: &Name| matches!(n, Name::Picked(k, _) if **k == *key);
        self.pictures.borrow_mut().retain(|n, _| !own(n));
        self.look();
        self.listen();
        if let Some(script) = self.script.take() {
            let about = json!({ "user": { key: value }, "values": changed });
            self.call(&script, "set", &about);
            self.script = Some(script);
        }
    }

    pub fn song(&mut self, song: &Song) {
        let mut colors = [[0.; 3], [0.; 3], [0.; 3], [1.; 3], [1.; 3]];
        if let Ok(small) = tex::decode(&self.wic, &song.cover, 64, false) {
            colors = palette(&small.rgba);
        }
        if song.cover != self.cover {
            self.cover.clone_from(&song.cover);
            let new = self.still(&song.cover).ok().map(Rc::new);
            let old = std::mem::replace(&mut self.covers[0], new);
            self.covers[1] = old;
            let own = |n: &Name| matches!(n, Name::Picked(k, _) if k.starts_with("$media"));
            self.pictures.borrow_mut().retain(|n, _| !own(n));
        }
        if let Some(own) = &mut self.own {
            own.song(song);
        }
        if let Some(script) = self.script.take() {
            let state = match song.state {
                Playback::Stopped => 0,
                Playback::Playing => 1,
                Playback::Paused => 2,
            };
            let colors = colors.map(|c| format!("{} {} {}", c[0], c[1], c[2]));
            let about = json!({ "title": song.title, "artist": song.artist, "album": song.album,
                "state": state, "cover": self.covers[0].is_some(), "colors": colors });
            self.call(&script, "song", &about);
            self.script = Some(script);
        }
    }
}

fn forget_clocks(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("clock");
            m.values_mut().for_each(forget_clocks);
        }
        Value::Array(a) => a.iter_mut().for_each(forget_clocks),
        _ => {}
    }
}

/// The colours of a picture: the three that it has most of, then two that can be read on the first.
fn palette(rgba: &[u8]) -> [[f32; 3]; 5] {
    let mut groups: HashMap<[u8; 3], (u32, [u32; 3])> = HashMap::new();
    for p in rgba.as_chunks::<4>().0 {
        let g = groups.entry([p[0] >> 5, p[1] >> 5, p[2] >> 5]).or_default();
        g.0 += 1;
        for (sum, x) in g.1.iter_mut().zip(p) {
            *sum += u32::from(*x);
        }
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    groups.sort_by_key(|g| (std::cmp::Reverse(g.0), g.1));
    let color = |g: &(u32, [u32; 3])| g.1.map(|x| x as f32 / g.0 as f32 / 255.);
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>() > 0.4;
    let mut picked: Vec<[f32; 3]> = Vec::new();
    for c in groups.iter().map(color) {
        if picked.len() < 3 && picked.iter().all(|p| far(*p, c)) {
            picked.push(c);
        }
    }
    let first = picked.first().copied().unwrap_or_default();
    let light = first[0] * 0.299 + first[1] * 0.587 + first[2] * 0.114;
    let text = if light > 0.5 { [0.; 3] } else { [1.; 3] };
    let get = |i: usize| picked.get(i).copied().unwrap_or(first);
    [first, get(1), get(2), text, text]
}

#[cfg(test)]
mod tests {
    use super::super::files::from_folders;
    use super::super::gpu::{Card, Timer};
    use super::*;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn what_is_nearer_looks_larger() {
        let view = View::new([1600., 800.], (800, 400), Fit::Cover, 1.);
        let (deep, far) = view.deep(90.);
        assert!((far - 400.).abs() < 0.1);
        let place = |m: &Matrix, z: f32| {
            let p = land(m, [1000., 600., z]);
            [p[0] / p[3], p[1] / p[3]].map(|x| (x * 100.).round())
        };
        assert_eq!(place(&view.matrix, 0.), [25., 50.]);
        // Halfway to the eye all is twice as large, and as far again behind the scene half as large.
        assert_eq!(
            [0., 200., -400.].map(|z| place(&deep, z)),
            [[25., 50.], [50., 100.], [13., 25.]]
        );
    }

    pub(super) fn com() {
        #[allow(unsafe_code)]
        // SAFETY: Each test thread starts COM once for itself.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }

    /// A small wallpaper: a picture, a plain colour, and effects that are easy to check.
    const FILES: &[(&str, &str)] = &[
        ("models/pic.json", r#"{"material":"materials/pic.json"}"#),
        (
            "materials/pic.json",
            r#"{"passes":[{"shader":"naptop_copy","blending":"translucent","textures":["file:pic.bmp"]}]}"#,
        ),
        ("models/mine.json", r#"{"material":"materials/mine.json"}"#),
        (
            "materials/mine.json",
            r#"{"passes":[{"shader":"naptop_copy","blending":"translucent","textures":["file:pic.bmp"],
                "usertextures":[{"name":"mine","type":"scenetexture"}]}]}"#,
        ),
        (
            "models/color.json",
            r#"{"material":"materials/color.json","solidlayer":true}"#,
        ),
        (
            "materials/color.json",
            r#"{"passes":[{"shader":"naptop_fill","blending":"translucent"}]}"#,
        ),
        (
            "models/behind.json",
            r#"{"material":"materials/behind.json","passthrough":true}"#,
        ),
        (
            "models/screen.json",
            r#"{"material":"materials/behind.json","passthrough":true,"fullscreen":true}"#,
        ),
        (
            "materials/behind.json",
            r#"{"passes":[{"shader":"behind","textures":["_rt_FullFrameBuffer"]}]}"#,
        ),
        ("shaders/behind.vert", include_str!("shaders/copy.vert")),
        (
            "shaders/behind.frag",
            "uniform sampler2D g_Texture0;\nvarying vec3 v_Screen;\nvoid main() {\n\
             gl_FragColor = texSample2D(g_Texture0, v_Screen.xy / v_Screen.z * 0.5 + 0.5);\n}\n",
        ),
        (
            "effects/shift/effect.json",
            r#"{"passes":[{"material":"materials/shift.json"}]}"#,
        ),
        ("materials/shift.json", r#"{"passes":[{"shader":"shift"}]}"#),
        (
            "effects/lightshafts/effect.json",
            r#"{"passes":[{"material":"materials/light.json"}]}"#,
        ),
        ("materials/light.json", r#"{"passes":[{"shader":"light"}]}"#),
        ("shaders/light.vert", include_str!("shaders/copy.vert")),
        (
            "shaders/light.frag",
            "uniform vec2 g_Point0; // {\"material\":\"point0\"}\nvarying vec2 v_TexCoord;\n\
             void main() {\n  float near = step(distance(v_TexCoord, g_Point0), 0.1);\n\
             gl_FragColor = vec4(1.0, near, 0.0, 0.5);\n}\n",
        ),
        (
            "models/workshop/7/bar.json",
            r#"{"material":"materials/color.json","solidlayer":true}"#,
        ),
        ("shaders/shift.vert", include_str!("shaders/copy.vert")),
        (
            "shaders/shift.frag",
            "// [COMBO] {\"combo\":\"MOVES\",\"default\":0}\n\
             uniform sampler2D g_Texture0; // {\"hidden\":true}\n\
             uniform sampler2D g_Texture1;\n\
             uniform float g_Time;\n\
             uniform vec2 u_by; // {\"material\":\"by\",\"default\":\"0.1 0\"}\n\
             varying vec2 v_TexCoord;\n\
             void main() {\n  vec2 by = u_by;\n#if MOVES\n  by *= sin(g_Time * 3.0);\n#endif\n\
             vec4 c = texSample2D(g_Texture0, frac(v_TexCoord + by));\n\
             c.rgb *= texSample2D(g_Texture1, v_TexCoord).rgb;\n  gl_FragColor = c;\n}\n",
        ),
        (
            "effects/half/effect.json",
            r#"{"fbos":[{"name":"_rt_half","scale":2}],"passes":[
                {"material":"materials/half.json","target":"_rt_half"},
                {"material":"materials/join.json","bind":[{"index":1,"name":"_rt_half"}]}]}"#,
        ),
        (
            "materials/half.json",
            r#"{"passes":[{"shader":"naptop_copy"}]}"#,
        ),
        ("materials/join.json", r#"{"passes":[{"shader":"join"}]}"#),
        ("shaders/join.vert", include_str!("shaders/copy.vert")),
        (
            "shaders/join.frag",
            "uniform sampler2D g_Texture0;\nuniform sampler2D g_Texture1;\nvarying vec2 v_TexCoord;\n\
             void main() {\n  vec4 c = texSample2D(g_Texture0, v_TexCoord);\n\
             c.rgb = 1.0 - 0.5 * (c.rgb + texSample2D(g_Texture1, v_TexCoord).rgb);\n\
             gl_FragColor = c;\n}\n",
        ),
    ];

    /// The files above with this scene, in a folder of its own.
    fn wallpaper(name: &str, scene: &str) -> PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-files");
        let folder = folder.join(name);
        let _ = std::fs::remove_dir_all(&folder);
        for (name, text) in FILES.iter().chain([&("scene.json", scene)]) {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        // Red at the top left, green beside it, blue and white below.
        let color = |i: usize| match (i % 32 < 16, i < 32 * 16) {
            (true, true) => [0, 0, 255, 255],
            (false, true) => [0, 255, 0, 255],
            (true, false) => [255, 0, 0, 255],
            (false, false) => [255; 4],
        };
        let all: Vec<u8> = (0..32 * 32).flat_map(color).collect();
        bmp(&folder.join("pic.bmp"), &all, 32, 32);
        folder
    }

    pub(super) fn start(size: (u32, u32), smooth: u32) -> Start {
        Start {
            main: "scene.json".into(),
            values: User::new(),
            colors: Vec::new(),
            back: None,
            over: false,
            fit: Fit::Cover,
            size,
            display: size,
            smooth,
            lang: Lang::Vi,
        }
    }

    pub(super) fn load(folder: PathBuf, start: &Start) -> (Scene, Rc<Target>) {
        com();
        let gpu = Gpu::new(Card::Software).unwrap();
        let scene = Scene::load(Files::new(from_folders(vec![folder])), start, gpu).unwrap();
        let to = target(&scene, start.size);
        (scene, to)
    }

    pub(super) fn target(scene: &Scene, (w, h): (u32, u32)) -> Rc<Target> {
        let to = scene.gpu.target(w, h, 1, DXGI_FORMAT_R8G8B8A8_UNORM);
        Rc::new(to.unwrap())
    }

    pub(super) fn at(time: f64) -> Input<'static> {
        Input {
            time,
            step: 0.1,
            day: 0.5,
            date: Date::default(),
            levels: &[0.5; 128],
            mouse: [0.5; 2],
            down: false,
        }
    }

    /// Red, green and blue of a pixel.
    pub(super) fn pixel(scene: &Scene, to: &Target, x: u32, y: u32) -> [u8; 3] {
        let all = scene.gpu.read(&to.texture).unwrap();
        let i = ((y * to.w + x) * 4) as usize;
        [all[i + 2], all[i + 1], all[i]]
    }

    /// How much the last picture differs from one where nothing was left out.
    fn difference(scene: &mut Scene, to: &Rc<Target>) -> u8 {
        let old = scene.gpu.read(&to.texture).unwrap();
        scene.studio.empty();
        scene.again();
        assert!(scene.paint(to).unwrap());
        let new = scene.gpu.read(&to.texture).unwrap();
        let off = old.iter().zip(&new).map(|(a, b)| a.abs_diff(*b));
        off.max().unwrap()
    }

    #[test]
    fn a_still_scene_is_drawn_once() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":64,"height":64},
            "clearcolor":"0 0 1"},"objects":[
            {"id":1,"image":"models/pic.json","origin":"32 32 0","size":"32 32"},
            {"id":2,"image":"models/color.json","origin":"8 56 0","size":"16 16",
             "color":"1 0.5 0","alpha":0.5}]}"#;
        let folder = wallpaper("still", scene);
        let (mut s, to) = load(folder.clone(), &start((64, 64), 1));
        assert!(s.frame(&at(0.), &to).unwrap());
        assert!(!s.frame(&at(1.), &to).unwrap());
        assert_eq!(pixel(&s, &to, 20, 20), [255, 0, 0]);
        assert_eq!(pixel(&s, &to, 44, 20), [0, 255, 0]);
        assert_eq!(pixel(&s, &to, 60, 60), [0, 0, 255]);
        let [r, g, b] = pixel(&s, &to, 4, 4);
        assert!(r.abs_diff(128) < 3 && g.abs_diff(64) < 3 && b.abs_diff(128) < 3);
        assert!(s.troubles().is_empty(), "{:?}", s.troubles());
        // A wide display: all of the scene, and black beside it.
        let wide = Start {
            fit: Fit::Contain,
            ..start((128, 64), 4)
        };
        let (mut s, to) = load(folder, &wide);
        assert!(s.frame(&at(0.), &to).unwrap());
        assert_eq!(pixel(&s, &to, 10, 30), [0, 0, 0]);
        assert_eq!(pixel(&s, &to, 34, 60), [0, 0, 255]);
        assert_eq!(pixel(&s, &to, 52, 20), [255, 0, 0]);
    }

    #[test]
    fn a_text_with_effects_gets_thinner_as_in_wallpaper_engine() {
        // Half red over blue. For the effect it is mixed with the blue, and its alpha a quarter.
        let effect = r#"[{"file":"effects/shift/effect.json",
            "passes":[{"constantshadervalues":{"by":"0 0"}}]}]"#;
        for (effects, color) in [("[]", [128u8, 0, 128]), (effect, [32, 0, 223])] {
            let scene = format!(
                r#"{{"general":{{"orthogonalprojection":{{"width":64,"height":64}},"clearcolor":"0 0 1"}},
                "objects":[{{"id":1,"text":"I","pointsize":40,"origin":"24 32 0","color":"1 0 0",
                "alpha":0.5,"effects":{effects}}}]}}"#
            );
            let folder = wallpaper("thin", &scene);
            for smooth in [1, 4] {
                let (mut s, to) = load(folder.clone(), &start((64, 64), smooth));
                assert!(s.frame(&at(0.1), &to).unwrap());
                let there = pixel(&s, &to, 32, 32);
                let off = there.iter().zip(color).map(|(a, b)| a.abs_diff(b)).max();
                assert!(off <= Some(2), "{smooth}: {there:?} {color:?}");
            }
        }
    }

    #[test]
    fn brightness_counts_only_where_colours_can_be_brighter_than_white() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":64,"height":64},"hdr":true,"bloom":true},
            "objects":[{"id":1,"image":"models/color.json","origin":"32 32 0","size":"64 64",
            "color":"0.4 0.2 0.1","brightness":2}]}"#;
        let folder = wallpaper("bright", scene);
        for (smooth, color) in [(1, [102u8, 51, 26]), (4, [204, 102, 51])] {
            let (mut s, to) = load(folder.clone(), &start((64, 64), smooth));
            assert!(s.frame(&at(0.1), &to).unwrap());
            let there = pixel(&s, &to, 32, 32);
            let off = there.iter().zip(color).map(|(a, b)| a.abs_diff(b)).max();
            assert!(off <= Some(1), "{smooth}: {there:?} {color:?}");
        }
    }

    #[test]
    fn what_lies_behind_a_layer_is_what_was_there_at_its_turn() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":64,"height":64},
            "clearcolor":"0 0 0"},"objects":[
            {"id":1,"image":"models/pic.json","origin":"32 32 0","size":"64 64"},
            {"id":2,"image":"models/behind.json","origin":"32 32 0","size":"64 64"},
            {"id":3,"image":"models/color.json","origin":"32 32 0","size":"64 64","color":"0 1 1"},
            {"id":4,"image":"models/color.json","origin":"32 32 0","size":"32 32","effects":[
             {"file":"effects/shift/effect.json","visible":true,
              "passes":[{"textures":[null,"_rt_imageLayerComposite_2_a"]}]}]}]}"#;
        let (mut s, to) = load(wallpaper("turn", scene), &start((64, 64), 1));
        assert!(s.frame(&at(0.), &to).unwrap());
        assert_eq!(pixel(&s, &to, 4, 4), [0, 255, 255]);
        assert_eq!(pixel(&s, &to, 24, 24), [255, 0, 0]);
        assert_eq!(pixel(&s, &to, 40, 24), [0, 255, 0]);
        assert_eq!(difference(&mut s, &to), 0);
    }

    #[test]
    fn a_shape_adds_its_light_and_may_reach_out_of_its_square() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":128,"height":64},
            "clearcolor":"0 0 0.5"},"objects":[
            {"id":1,"shape":"quad","origin":"64 32 0","effects":[{"file":"effects/lightshafts/effect.json",
             "visible":true,"passes":[{"constantshadervalues":{"point0":"-0.25 0.5","point1":"1 1"}}]}]}]}"#;
        let (mut s, to) = load(wallpaper("shape", scene), &start((128, 64), 1));
        assert!(s.frame(&at(0.), &to).unwrap());
        // Its square goes from 32 to 96, and the first corner lies at 16.
        let seen = [8, 18, 28, 64, 90, 100].map(|x| pixel(&s, &to, x, 32));
        let seen = seen.map(|p| p.map(|x| (f32::from(x) / 64.).round() as u8));
        let (dark, light) = ([0, 0, 2], [2, 0, 2]);
        assert_eq!(seen, [dark, [2, 2, 2], light, light, light, dark]);
    }

    #[test]
    fn a_script_from_the_workshop_finds_its_files() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":64,"height":64},
            "clearcolor":"0 0 0"},"objects":[{"id":1,"image":"models/color.json","origin":"8 8 0",
            "size":"8 8","visible":{"value":true,"script":"export let __workshopId = '7';\n export function init() { const l = thisScene.createLayer('models/bar.json'); l.origin = new Vec3(48, 48, 0); l.size = new Vec2(8, 8); l.color = new Vec3(0, 1, 0); }"}}]}"#;
        let (mut s, to) = load(wallpaper("workshop", scene), &start((64, 64), 1));
        assert!(s.frame(&at(0.), &to).unwrap());
        assert_eq!(pixel(&s, &to, 48, 16), [0, 255, 0]);
        assert!(s.troubles().is_empty(), "{:?}", s.troubles());
    }

    #[test]
    fn the_picture_of_the_author_stays_until_one_is_picked() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":32,"height":32}},"objects":[
            {"id":1,"image":"models/mine.json","origin":"16 16 0","size":"32 32"}]}"#;
        let folder = wallpaper("mine", scene);
        bmp(&folder.join("blue.bmp"), &[255, 0, 0, 255], 1, 1);
        let (mut s, to) = load(folder, &start((32, 32), 1));
        for (value, color) in [
            (None, [255, 0, 0]),
            (Some("nothing.png"), [255, 0, 0]),
            (Some("blue.bmp"), [0, 0, 255]),
            (Some(""), [255, 0, 0]),
        ] {
            if let Some(v) = value {
                s.set("mine", json!(v));
                s.again();
            }
            assert!(s.frame(&at(0.), &to).unwrap());
            assert_eq!(pixel(&s, &to, 4, 4), color, "{value:?}");
            // Or else no video would go on.
            let all = s.pictures.borrow();
            assert!(all.values().flatten().all(|p| Rc::strong_count(p) == 1));
        }
        assert_eq!(s.troubles().len(), 1, "{:?}", s.troubles());
    }

    #[test]
    fn the_choices_of_the_person_count() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":32,"height":32}},"objects":[
            {"id":1,"image":"models/pic.json","origin":"16 16 0"},
            {"id":2,"image":"models/color.json","origin":"4 28 0","size":"8 8",
             "color":{"user":"tint","value":"1 0 0"},"visible":{"user":"there","value":true}}]}"#;
        let folder = wallpaper("choices", scene);
        bmp(&folder.join("blue.bmp"), &[255, 0, 0, 255], 1, 1);
        let with = Start {
            back: Some("blue.bmp".into()),
            ..start((32, 32), 1)
        };
        let (mut s, to) = load(folder, &with);
        for (key, value, color) in [
            ("other", json!(1), [255, 0, 0]),
            ("tint", json!("0 1 0"), [0, 255, 0]),
            ("there", json!(false), [0, 0, 255]),
        ] {
            s.set(key, value);
            assert!(s.frame(&at(0.), &to).unwrap(), "{key}");
            assert_eq!(pixel(&s, &to, 2, 2), color, "{key}");
            // The picture at the back is no longer the author's, but as large.
            for (x, y) in [(28, 2), (2, 28), (28, 28)] {
                assert_eq!(pixel(&s, &to, x, y), [0, 0, 255], "{key}");
            }
        }
        assert!(s.troubles().is_empty(), "{:?}", s.troubles());
    }

    #[test]
    fn work_that_is_left_out_changes_nothing() {
        let shift = |by: &str, moves: u8| {
            format!(
                r#"{{"file":"effects/shift/effect.json","visible":true,"passes":[
                {{"combos":{{"MOVES":{moves}}},"constantshadervalues":{{"by":"{by}"}}}}]}}"#
            )
        };
        let half = r#"{"file":"effects/half/effect.json","visible":true}"#;
        let scene = format!(
            r#"{{"general":{{"orthogonalprojection":{{"width":160,"height":90}},"clearcolor":"0.2 0.1 0.4"}},
            "objects":[
            {{"id":1,"image":"models/pic.json","origin":"80 45 0","size":"160 90","effects":[{a},{b}]}},
            {{"id":2,"image":"models/pic.json","origin":"50 40 0","size":"40 40","angles":"0 0 0.5",
              "effects":[{b},{half},{a}]}},
            {{"id":3,"image":"models/pic.json","origin":"110 50 0","size":"40 30","alpha":0.7,
              "effects":[{b},{half}]}},
            {{"id":4,"image":"models/color.json","origin":"20 70 0","size":"30 20","effects":[
              {{"file":"effects/shift/effect.json","visible":true,
                "passes":[{{"textures":[null,"_rt_imageLayerComposite_2_a"]}}]}}]}},
            {{"id":5,"image":"models/behind.json","origin":"80 20 0","size":"60 30","effects":[{half}]}},
            {{"id":6,"image":"models/color.json","size":"12 12","color":"1 1 0",
              "origin":{{"value":"10 10 0","script":"export function update(v) {{ v.x = 80 + 60 * Math.sin(engine.runtime * 2); return v; }}"}}}},
            {{"id":7,"origin":"130 15 0","font":"systemfont_arial","pointsize":4,"color":"1 1 1",
              "horizontalalign":"center","verticalalign":"center",
              "text":{{"value":"0","script":"export function update() {{ return String(Math.floor(engine.runtime * 2)); }}"}}}}
            ]}}"#,
            a = shift("0.2 0", 1),
            b = shift("0 0.3", 0),
        );
        let (mut s, mut to) = load(wallpaper("left-out", &scene), &start((160, 90), 1));
        let mut last = Vec::new();
        for i in 0..40 {
            if i == 20 {
                s.resize((120, 68), 4, Fit::Cover);
                to = target(&s, (120, 68));
            }
            assert!(s.frame(&at(f64::from(i) * 0.1), &to).unwrap(), "{i}");
            if i % 5 == 4 {
                let now = s.gpu.read(&to.texture).unwrap();
                assert_ne!(now, last, "{i}");
                last = now;
                let off = difference(&mut s, &to);
                assert!(off <= 1, "picture {i} is off by {off}");
            }
        }
        assert!(s.troubles().is_empty(), "{:?}", s.troubles());
    }

    #[test]
    fn a_layer_for_the_whole_screen_does_not_stretch_it() {
        let scene = r#"{"general":{"orthogonalprojection":{"width":160,"height":90}},"objects":[
            {"id":1,"image":"models/pic.json","origin":"80 45 0","size":"40 40"},
            {"id":2,"image":"models/screen.json","effects":[{"file":"effects/shift/effect.json",
              "visible":true,"passes":[{"constantshadervalues":{"by":"0 0"}}]}]}]}"#;
        // A narrow display, where the sides of the scene are cut off.
        let (mut s, to) = load(wallpaper("screen", scene), &start((90, 90), 1));
        assert!(s.frame(&at(0.), &to).unwrap());
        for (x, color) in [
            (23, [0; 3]),
            (27, [255, 0, 0]),
            (62, [0, 255, 0]),
            (67, [0; 3]),
        ] {
            assert_eq!(pixel(&s, &to, x, 35), color, "{x}");
        }
        assert!(s.troubles().is_empty(), "{:?}", s.troubles());
    }

    pub(super) fn bmp(path: &Path, bgra: &[u8], w: u32, h: u32) {
        let mut b = b"BM".to_vec();
        for x in [
            54 + bgra.len() as u32,
            0,
            54,
            40,
            w,
            0u32.wrapping_sub(h),
            1 | 32 << 16,
        ] {
            b.extend(x.to_le_bytes());
        }
        b.extend([0; 24]);
        b.extend(bgra);
        std::fs::write(path, b).unwrap();
    }

    /// Plays the scenes of the Wallpaper Engine on this PC and saves a picture of each. Set
    /// NAPTOP_SCENES to a file with one line for each: folder, preset folder or -, picture to write.
    /// NAPTOP_CARD picks another card than the usual one, 0 is the first.
    #[test]
    #[ignore = "needs Wallpaper Engine, its wallpapers and a graphics card"]
    fn plays_local_scenes() {
        com();
        let var = |name: &str| std::env::var(name).ok();
        let list = std::fs::read_to_string(var("NAPTOP_SCENES").unwrap()).unwrap();
        let number =
            |name: &str, usual: f64| var(name).and_then(|v| v.parse().ok()).unwrap_or(usual);
        let (at, seconds) = (number("NAPTOP_AT", 3.), number("NAPTOP_SECONDS", 4.));
        let loud = number("NAPTOP_LOUD", 1.);
        let size = (
            number("NAPTOP_W", 1920.) as u32,
            number("NAPTOP_H", 1200.) as u32,
        );
        let assets = PathBuf::from(var("NAPTOP_ASSETS").unwrap_or_default());
        for line in list.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            let folder = PathBuf::from(parts[0]);
            let read = |f: &Path| -> Value {
                if f.join(native::FILE).exists() {
                    return json!({ "file": native::FILE });
                }
                let text = std::fs::read_to_string(f.join("project.json")).unwrap();
                super::super::files::read_json(text.trim_start_matches('\u{feff}')).unwrap()
            };
            let project = read(&folder);
            let mut values = User::new();
            for (k, v) in project["general"]["properties"]
                .as_object()
                .into_iter()
                .flatten()
            {
                values.insert(k.clone(), v["value"].clone());
            }
            if parts[1] != "-" {
                for (k, v) in read(Path::new(parts[1]))["preset"]
                    .as_object()
                    .into_iter()
                    .flatten()
                {
                    values.insert(k.clone(), v.clone());
                }
            }
            let folders = vec![PathBuf::from(parts[1]), folder, assets.clone()];
            let mut files = Files::new(from_folders(folders));
            let main = project["file"].as_str().unwrap_or("scene.json");
            let _ = files.mount(&main.replace(".json", ".pkg"));
            let begun = Instant::now();
            let card = var("NAPTOP_CARD").map(|n| Card::Number(n.parse().unwrap()));
            let gpu = Gpu::new(card.unwrap_or(Card::Usual)).unwrap();
            let start = Start {
                main: main.into(),
                values,
                ..start(size, 1)
            };
            let mut scene = match Scene::load(files, &start, gpu) {
                Ok(s) => s,
                Err(e) => {
                    println!("{} does not play: {}", parts[0], e.message());
                    continue;
                }
            };
            let loaded = begun.elapsed();
            let cover = var("NAPTOP_COVER").map(|f| std::fs::read(f).unwrap());
            scene.song(&Song {
                title: "A song".into(),
                artist: "Somebody".into(),
                state: cover
                    .as_ref()
                    .map_or(Playback::Stopped, |_| Playback::Playing),
                cover: cover.unwrap_or_default(),
                ..Default::default()
            });
            let to = scene
                .gpu
                .target(size.0, size.1, 1, DXGI_FORMAT_R8G8B8A8_UNORM)
                .unwrap();
            let to = Rc::new(to);
            let mut timer = Timer::new(&scene.gpu);
            let mut times: Vec<Duration> = Vec::new();
            let (mut frames, mut changed, mut most) = (0, 0, Duration::ZERO);
            let step = 1. / 30.;
            let mut picture = None;
            // Where the mouse is at first, and how it moves in a second.
            let way = var("NAPTOP_MOUSE").unwrap_or("0.5 0.5 0 0".into());
            let way: Vec<f32> = way.split(' ').map(|x| x.parse().unwrap()).collect();
            while f64::from(frames) * step < seconds {
                let time = f64::from(frames) * step;
                let levels = std::array::from_fn(|i| {
                    let k = (i % 64) as f64;
                    let wave = (time * 3.1 + k * 0.35).sin() * 0.5 + 0.5;
                    let wave = wave * ((time * 1.7 + k * 0.11).cos() * 0.3 + 0.7);
                    (wave * (1. - k / 90.) * loud) as f32
                });
                let input = Input {
                    time,
                    step,
                    day: 0.4,
                    date: Date::default(),
                    levels: &levels,
                    mouse: [0, 1].map(|i| way[i] + way[i + 2] * time as f32),
                    down: false,
                };
                let first = Instant::now();
                let new = timer.measure(|| scene.frame(&input, &to)).unwrap();
                scene.gpu.flush();
                most = most.max(if frames > 2 {
                    first.elapsed()
                } else {
                    Duration::ZERO
                });
                changed += u32::from(new);
                frames += 1;
                if time >= at && picture.is_none() {
                    picture = Some(scene.gpu.read(&to.texture).unwrap());
                }
                std::thread::sleep(Duration::from_millis(3));
                times.extend(std::iter::from_fn(|| timer.next()));
            }
            let late: Vec<f64> = times
                .iter()
                .skip(times.len() / 3)
                .map(|t| t.as_secs_f64() * 1e3)
                .collect();
            let average = late.iter().sum::<f64>() / late.len().max(1) as f64;
            let off = difference(&mut scene, &to);
            println!(
                "{}: loaded in {loaded:.1?}, {} layers, card {average:.2} ms, processor at most {most:.1?}, {changed} of {frames} new, card memory {} MB, scripts {} KB, off by {off}, {:?}",
                Path::new(parts[2]).file_stem().unwrap().display(),
                scene.layers.len(),
                scene.gpu.memory().unwrap_or(0) >> 20,
                scene.script.as_ref().map_or(0, |s| s.memory() >> 10),
                scene.wants(),
            );
            for t in scene.troubles() {
                println!("    {}:{} {}", t.file, t.line, t.text);
            }
            bmp(Path::new(parts[2]), &picture.unwrap(), size.0, size.1);
        }
    }
}
