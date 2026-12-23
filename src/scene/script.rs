//! Runs the scripts of a wallpaper. They see what the prelude gives them and nothing else: no files,
//! no network, no programs.

use rquickjs::context::EvalOptions;
use rquickjs::function::Args;
use rquickjs::{Context, Ctx, Error, Function, Object, Runtime, TypedArray};
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const MEMORY: usize = 64 << 20;
const STACK: usize = 512 << 10;
/// A call that takes longer is cut off.
const PATIENCE: Duration = Duration::from_secs(1);

pub struct Script {
    context: Context,
    until: Rc<Cell<Instant>>,
}

/// What went wrong, with the line of the file where it is known.
#[derive(Debug, PartialEq, Eq)]
pub struct Mistake {
    pub text: String,
    pub line: u32,
    /// It ran too long.
    pub endless: bool,
}

/// The line of `name` that the engine blames, from the list of calls it gives.
fn line(calls: &str, name: &str) -> u32 {
    let at = calls.find(&format!("{name}:")).map(|i| i + name.len() + 1);
    let digits = at.map(|i| calls[i..].chars().take_while(char::is_ascii_digit));
    digits.map_or(0, |d| d.collect::<String>().parse().unwrap_or(0))
}

impl Script {
    pub fn new(prelude: &str) -> Result<Script, Mistake> {
        let broken = |e: Error| Mistake {
            text: e.to_string(),
            line: 0,
            endless: false,
        };
        let runtime = Runtime::new().map_err(broken)?;
        runtime.set_memory_limit(MEMORY);
        runtime.set_max_stack_size(STACK);
        let until = Rc::new(Cell::new(Instant::now()));
        let limit = until.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > limit.get())));
        let script = Script {
            context: Context::full(&runtime).map_err(broken)?,
            until,
        };
        script.run(prelude, "prelude.js")?;
        Ok(script)
    }

    fn mistake(&self, c: &Ctx, e: Error, name: &str) -> Mistake {
        let endless = Instant::now() > self.until.get();
        let caught = c.catch();
        let known = caught.as_exception();
        let calls = known.and_then(|x| x.stack()).unwrap_or_default();
        let text = known.and_then(|x| x.message());
        Mistake {
            text: text.unwrap_or_else(|| e.to_string()),
            line: line(&calls, name),
            endless,
        }
    }

    /// Runs a file.
    pub fn run(&self, text: &str, name: &str) -> Result<(), Mistake> {
        self.until.set(Instant::now() + PATIENCE);
        self.context.with(|c| {
            let mut how = EvalOptions::default();
            how.strict = false;
            how.filename = Some(name.into());
            c.eval_with_options::<(), _>(text, how)
                .map_err(|e| self.mistake(&c, e, name))
        })
    }

    /// Calls a function of `host` with one value, and with the sound levels where it wants them.
    /// Gives back what it returned, `Null` for nothing.
    pub fn call(
        &self,
        name: &str,
        value: &Value,
        levels: Option<&[f32]>,
    ) -> Result<Value, Mistake> {
        self.until.set(Instant::now() + PATIENCE);
        self.context.with(|c| {
            let run = || -> rquickjs::Result<Option<String>> {
                let host: Object = c.globals().get("host")?;
                let f: Function = host.get(name)?;
                let mut args = Args::new(c.clone(), 2);
                args.this(host)?;
                args.push_arg(c.json_parse(value.to_string())?)?;
                if let Some(x) = levels {
                    args.push_arg(TypedArray::<f32>::new_copy(c.clone(), x)?)?;
                }
                let result: rquickjs::Value = f.call_arg(args)?;
                if result.is_undefined() {
                    return Ok(None);
                }
                c.json_stringify(result)?.map(|s| s.to_string()).transpose()
            };
            let text = run().map_err(|e| self.mistake(&c, e, "script.js"))?;
            Ok(text.map_or(Value::Null, |t| {
                serde_json::from_str(&t).unwrap_or_default()
            }))
        })
    }

    /// Bytes that all scripts use together.
    #[cfg(test)]
    pub fn memory(&self) -> usize {
        let usage = self.context.runtime().memory_usage();
        usage.malloc_size.max(0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const QUIET: &[f32] = &[0.; 128];

    fn engine() -> Script {
        Script::new(include_str!("prelude.js")).unwrap()
    }

    fn layer(s: &Script, id: i64, name: &str, values: Value) {
        let o = json!({ "id": id, "name": name, "values": values });
        s.call("layer", &o, None).unwrap();
    }

    fn script(s: &Script, layer: i64, path: &str, text: &str) {
        let o = json!({ "layer": layer, "path": path, "own": !path.contains('.'), "text": text,
            "value": "1 2 3", "properties": {}, "follow": {} });
        s.call("script", &o, None).unwrap();
    }

    fn start(s: &Script) -> Value {
        let o = json!({ "user": { "big": true, "tone": "1 0 0" }, "colors": ["tone"], "canvas": "1920 1080", "screen": "960 540" });
        s.call("start", &o, None).unwrap()
    }

    fn tick(s: &Script, time: f64, more: Value) -> Result<Value, Mistake> {
        let mut o = json!({ "step": 0.1, "time": time, "day": 0.5, "at": "0 0 0", "screen": "0 0", "down": false, "hits": [], "sizes": [] });
        for (k, v) in more.as_object().into_iter().flatten() {
            o[k] = v.clone();
        }
        s.call("tick", &o, Some(QUIET))
    }

    #[test]
    fn changes_text_adds_layers_and_waits() {
        let s = engine();
        layer(&s, 5, "clock", json!({ "text": "old", "origin": "1 2 3" }));
        script(
            &s,
            5,
            "text",
            "'use strict';
             import * as WEMath from 'WEMath';
             export var scriptProperties = createScriptProperties().addSlider({ name: 'n', value: 2 }).finish();
             let count = 0;
             export function init() { engine.setTimeout(() => { thisScene.createLayer('models/bar.json').origin = new Vec3(4, 5, 0); }, 250); }
             export function update(value) { count++; return 'n' + Math.min(count, 2) + WEMath.mix(0, scriptProperties.n, 0.5); }",
        );
        assert_eq!(start(&s), json!({ "cursor": [], "song": false }));
        let n = tick(&s, 0.1, Value::Null).unwrap();
        assert_eq!(n["set"], json!([[5, "text", "n11"]]));
        tick(&s, 0.2, Value::Null).unwrap();
        // The text stays the same from here on, so there is nothing to tell.
        assert_eq!(tick(&s, 0.24, Value::Null).unwrap(), Value::Null);
        let n = tick(&s, 0.3, Value::Null).unwrap();
        assert_eq!(
            n["made"],
            json!([{ "image": "models/bar.json", "id": 1_000_000_000 }])
        );
        assert_eq!(n["set"], json!([[1_000_000_000, "origin", "4 5 0"]]));
        assert_eq!(n["order"], json!([5, 1_000_000_000]));
    }

    #[test]
    fn reads_sound_mouse_song_and_settings() {
        let s = engine();
        layer(
            &s,
            1,
            "a",
            json!({ "scale": "1 1 1", "angles": "0 0 3.14159265" }),
        );
        script(
            &s,
            1,
            "scale",
            "const b = engine.registerAudioBuffers(16);
             export function update(v) { v.x = b.average[0]; return v; }",
        );
        script(
            &s,
            1,
            "effects.0.passes.1.strength",
            "let said = [];
             export function applyUserProperties(p) { if (p.hasOwnProperty('tone')) said.push('tone' + p.tone.x); }
             export function mediaPropertiesChanged(e) { said.push(e.title); }
             export function cursorEnter(e) { said.push('in' + e.localPosition.x); }
             export function cursorClick() { said.push('click'); }
             export function cursorLeave() { said.push('out'); }
             export function update() { const s = said.join(' ') + ' ' + Math.round(thisLayer.angles.z); said = []; return s; }",
        );
        assert_eq!(start(&s), json!({ "cursor": [1], "song": true }));
        let mut levels = [0.; 128];
        (levels[3], levels[65]) = (0.5, 1.);
        let o = json!({ "step": 0.1, "time": 0.1, "day": 0.5, "at": "9 0 0", "screen": "0 0", "down": false, "hits": [[1, 7, 0]], "sizes": [] });
        let n = s.call("tick", &o, Some(&levels)).unwrap();
        assert_eq!(n["set"][0], json!([1, "scale", "0.75 1 1"]));
        assert_eq!(n["set"][1][2], json!("tone1  in7 180"));
        let hit = json!({ "hits": [[1, 7, 0]], "down": true });
        tick(&s, 0.2, hit).unwrap();
        let song = json!({ "title": "Bài hát", "artist": "", "album": "", "state": 1, "cover": false, "colors": [0, 0, 0, 1, 1] });
        s.call("song", &song, None).unwrap();
        s.call(
            "set",
            &json!({ "user": { "tone": "0.5 0 0" }, "values": [[1, "angles", "0 0 0"]] }),
            None,
        )
        .unwrap();
        let n = tick(&s, 0.3, json!({ "hits": [[1, 7, 0]] })).unwrap();
        assert_eq!(
            n["set"].as_array().unwrap().last().unwrap()[2],
            json!("Bài hát tone0.5 click 0")
        );
        let n = tick(&s, 0.4, Value::Null).unwrap();
        assert_eq!(n["set"][0][2], json!("out 0"));
    }

    #[test]
    fn only_what_changed_is_told() {
        let s = engine();
        layer(&s, 1, "a", json!({ "color": "1 1 1" }));
        let back = |what: &str| format!("export function update(v) {{ return {what}; }}");
        script(&s, 1, "effects.0.passes.0.list", &back("[1, 2]"));
        script(&s, 1, "effects.0.passes.0.still", &back("new Vec2(3, 4)"));
        script(&s, 1, "effects.0.passes.0.moves", &back("v.add(1)"));
        script(&s, 1, "color", &back("new Vec3(v)"));
        start(&s);
        let all = tick(&s, 0.1, Value::Null).unwrap();
        assert_eq!(
            all["set"],
            json!([
                [1, "effects.0.passes.0.list", "1,2"],
                [1, "effects.0.passes.0.still", "3 4"],
                [1, "effects.0.passes.0.moves", "2 3 4"]
            ])
        );
        let next = tick(&s, 0.2, Value::Null).unwrap();
        assert_eq!(
            next,
            json!({ "set": [[1, "effects.0.passes.0.moves", "3 4 5"]], "moves": [], "made": [], "gone": [], "errors": [], "order": null })
        );
    }

    #[test]
    fn plays_animations_like_the_drawing_side() {
        let s = engine();
        let o = json!({ "id": 1, "name": "a", "values": {}, "timelines": [{ "key": 0, "name": "hover", "fps": 10, "length": 5, "mode": "single", "paused": true }] });
        s.call("layer", &o, None).unwrap();
        let o = json!({ "layer": 1, "path": "alpha", "own": true, "text": "
            const a = thisLayer.getAnimation('hover');
            engine.setTimeout(() => a.play(), 100); engine.setTimeout(() => { a.rate = -1; a.play(); }, 300);
            export function update() { return a.getFrame() + (a.isPlaying() ? 100 : 0); }", "value": 1, "properties": {}, "follow": {}, "timeline": 0 });
        s.call("script", &o, None).unwrap();
        start(&s);
        let n = tick(&s, 0.1, Value::Null).unwrap();
        assert_eq!(
            (&n["moves"], &n["set"][0][2]),
            (&json!([[0, 0, 0.1, 1, true]]), &json!(100))
        );
        let n = tick(&s, 0.3, Value::Null).unwrap();
        assert_eq!(n["moves"][0][3], json!(-1));
        assert!((n["set"][0][2].as_f64().unwrap() - 102.).abs() < 1e-6);
        assert_eq!(tick(&s, 1., Value::Null).unwrap()["set"][0][2], json!(0));
    }

    #[test]
    fn an_endless_script_is_cut_off() {
        let s = engine();
        layer(&s, 1, "a", json!({}));
        script(
            &s,
            1,
            "alpha",
            "export function update() { while (true) {} }",
        );
        script(
            &s,
            1,
            "visible",
            "export function update() { return false; }",
        );
        script(
            &s,
            1,
            "text",
            "export function update() { return nothing.at.all; }",
        );
        start(&s);
        assert!(tick(&s, 0.1, Value::Null).unwrap_err().endless);
        assert_eq!(s.call("cut", &Value::Null, None).unwrap(), json!("a.alpha"));
        let n = tick(&s, 0.2, Value::Null).unwrap();
        assert_eq!(n["set"], json!([[1, "visible", false]]));
        assert_eq!(n["errors"][0][0], json!("a.text"));
        assert!(s.memory() < 4 << 20);
        let big = "let a = []; for (;;) a.push(new Float64Array(1e6));";
        assert!(!s.run(big, "script.js").unwrap_err().endless);
    }

    #[test]
    fn mistakes_name_the_line_and_nothing_leads_out() {
        let s = engine();
        assert_eq!(
            s.run("let a = 1;\nlet b = ;\n", "script.js")
                .unwrap_err()
                .line,
            2
        );
        assert_eq!(
            s.run("let c = 1;\n\nc.x.y = 1;\n", "script.js")
                .unwrap_err()
                .line,
            3
        );
        for name in [
            "require",
            "process",
            "fetch",
            "XMLHttpRequest",
            "std",
            "os",
            "Deno",
        ] {
            assert!(s.run(&format!("{name}.x;"), "x").is_err(), "{name}");
        }
        assert!(s.run("import('fs');", "x").is_ok());
    }

    #[test]
    fn matrices_agree_with_each_other() {
        let s = engine();
        let check = "
            const near = (a, b) => { if (!a.equals(b)) throw new Error(a + ' is not ' + b); };
            const m = Mat4.compose(new Vec3(10, 20, 0), new Vec3(0, 0, 90), new Vec3(2, 3, 1));
            near(m.transformPoint(new Vec3(1, 0, 0)), new Vec3(10, 22, 0));
            near(m.multiply(m.inverse()), new Mat4());
            near(m.decompose().rotation, new Vec3(0, 0, 90));
            near(m.decompose().scale, new Vec3(2, 3, 1));
            near(Mat4.fromEuler(10, 20, 30).extractEuler(), new Vec3(10, 20, 30));
            near(Mat3.compose(new Vec2(1, 2), 90, 2).transformPoint(new Vec2(1, 0)), new Vec2(1, 4));
            near(new Vec2(1, 0).rotate(90), new Vec2(0, 1));
            near(modules.WEColor.hsv2rgb(modules.WEColor.rgb2hsv(new Vec3(0.2, 0.4, 0.6))), new Vec3(0.2, 0.4, 0.6));
            near(new Vec3('3 4 5').add(new Vec2(1, 1)).multiply(2), new Vec3(8, 10, 10));
            near(new Vec4([1, 2, 3, 4]).add({ y: 1 }).max(3), new Vec4(3, 3, 3, 4));
            const texts = [new Vec3(), new Vec3(2), new Vec3({ x: 1, z: 'no' }), new Vec3(new Vec2(1, 2)), new Vec2(null), new Vec4(1, 2)];
            if (texts.join() !== '0 0 0,2 2 2,1 0 0,1 2 0,0 0,1 2 0 0') throw new Error(texts.join());
            near(Vec3.fromSpherical(2, 90, 0).toSpherical(), new Vec3(2, 90, 0));";
        s.run(check, "check").unwrap();
    }
}
