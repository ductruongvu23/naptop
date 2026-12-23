// What the scripts of a Wallpaper Engine scene can use. Rust talks to it through `host` at the end,
// with JSON in both directions. There is nothing here that reaches files, the network or programs.
'use strict';

const number = (v, usual) => { const n = +v; return n === n ? n : usual; };
const DEGREE = Math.PI / 180;

/** A class for vectors with these parts. Every operation gives a new vector. Some wallpapers make
 *  thousands of them for every picture, so what is used the most does without functions in functions. */
function vector(parts) {
  const n = parts.length;
  class V {
    constructor(a, b, c, d) {
      let v = a;
      if (typeof v === 'string') v = v.trim().split(/\s+/);
      if (Array.isArray(v)) { a = v[0]; b = v[1]; c = v[2]; d = v[3]; }
      else if (v && typeof v === 'object') { a = v.x; b = v.y; c = v.z; d = v.w; }
      else if (arguments.length === 1) b = c = d = a;
      this.x = number(a, 0);
      this.y = number(b, 0);
      if (n > 2) this.z = number(c, 0);
      if (n > 3) this.w = number(d, 0);
    }
    each(f) { const r = new V(this); for (const k of parts) r[k] = f(this[k], k); return r; }
    sum(f) { let s = 0; for (const k of parts) s += f(this[k], k); return s; }
    copy() { return new V(this); }
    lengthSqr() { return this.sum(x => x * x); }
    length() { return Math.sqrt(this.lengthSqr()); }
    distanceSqr(o) { return this.subtract(o).lengthSqr(); }
    distance(o) { return this.subtract(o).length(); }
    normalize() { return this.divide(this.length() || 1); }
    negate() { return this.each(x => -x); }
    dot(o) { return this.sum((x, k) => x * number(o[k], 0)); }
    reflect(normal) { return this.subtract(new V(normal).multiply(2 * this.dot(normal))); }
    project(o) { const v = new V(o); return v.multiply(this.dot(v) / (v.lengthSqr() || 1)); }
    mix(o, t) { return this.add(new V(o).subtract(this).multiply(t)); }
    clamp(a, b) { return this.max(a).min(b); }
    smoothStep(a, b) {
      const t = this.subtract(a).divide(new V(b).subtract(a)).clamp(0, 1);
      return t.each(x => x * x * (3 - 2 * x));
    }
    equals(o) { return parts.every(k => Math.abs(this[k] - o[k]) < 1e-6); }
    isFinite() { return parts.every(k => Number.isFinite(this[k])); }
    toString() { return this.x + ' ' + this.y + (n > 2 ? ' ' + this.z : '') + (n > 3 ? ' ' + this.w : ''); }
  }
  // With a number, or with another vector. Parts that the other one does not have stay as they are.
  const two = (name, rest, f) => {
    V.prototype[name] = function (o) {
      const r = new V(this), many = o !== null && typeof o === 'object', all = many ? 0 : +o;
      for (let i = 0; i < n; i++) {
        const k = parts[i], y = many ? o[k] ?? rest : all;
        if (y !== undefined) r[k] = f(this[k], y);
      }
      return r;
    };
  };
  two('add', 0, (a, b) => a + b);
  two('subtract', 0, (a, b) => a - b);
  two('multiply', 1, (a, b) => a * b);
  two('divide', 1, (a, b) => a / b);
  two('min', undefined, Math.min);
  two('max', undefined, Math.max);
  two('mod', undefined, (a, b) => a - b * Math.floor(a / b));
  two('step', undefined, (a, edge) => (a < edge ? 0 : 1));
  for (const name of ['abs', 'sign', 'round', 'floor', 'ceil']) V.prototype[name] = function () { return this.each(Math[name]); };
  V.prototype.fract = function () { return this.each(x => x - Math.floor(x)); };
  ['r', 'g', 'b', 'a'].slice(0, parts.length > 2 ? parts.length : 0).forEach((name, i) => {
    Object.defineProperty(V.prototype, name, { get() { return this[parts[i]]; }, set(v) { this[parts[i]] = v; } });
  });
  return V;
}

const Vec2 = vector(['x', 'y']), Vec3 = vector(['x', 'y', 'z']), Vec4 = vector(['x', 'y', 'z', 'w']);
Object.assign(Vec2.prototype, {
  perpendicular() { return new Vec2(-this.y, this.x); },
  angle() { return Math.atan2(this.y, this.x) / DEGREE; },
  angleBetween(o) { return Math.atan2(this.x * o.y - this.y * o.x, this.dot(o)) / DEGREE; },
  rotate(angle) {
    const s = Math.sin(angle * DEGREE), c = Math.cos(angle * DEGREE);
    return new Vec2(this.x * c - this.y * s, this.x * s + this.y * c);
  },
});
Object.assign(Vec3.prototype, {
  cross(o) { return new Vec3(this.y * o.z - this.z * o.y, this.z * o.x - this.x * o.z, this.x * o.y - this.y * o.x); },
  angleBetween(o) { return Math.acos(Math.max(-1, Math.min(1, this.normalize().dot(new Vec3(o).normalize())))) / DEGREE; },
  refract(normal, eta) {
    const d = this.dot(normal), k = 1 - eta * eta * (1 - d * d);
    return k < 0 ? new Vec3(0) : this.multiply(eta).subtract(new Vec3(normal).multiply(eta * d + Math.sqrt(k)));
  },
  toSpherical() {
    const r = this.length();
    return new Vec3(r, Math.acos(r ? this.y / r : 1) / DEGREE, Math.atan2(this.z, this.x) / DEGREE);
  },
});
Vec3.fromSpherical = (r, theta, phi) => {
  const s = Math.sin(theta * DEGREE);
  return new Vec3(r * s * Math.cos(phi * DEGREE), r * Math.cos(theta * DEGREE), r * s * Math.sin(phi * DEGREE));
};

/** Square matrices, column after column. `multiply` applies the other one first. */
function matrix(n, V, P) {
  const cells = Array.from({ length: n * n }, (_, i) => i);
  const parts = ['x', 'y', 'z', 'w'].slice(0, n);
  class M {
    constructor(v) {
      if (typeof v === 'string') v = v.trim().split(/\s+/).map(Number);
      const from = v && (v.m || v);
      this.m = cells.map(i => from ? number(from[i], 0) : i % (n + 1) ? 0 : 1);
    }
    copy() { return new M(this); }
    add(o) { return new M(this.m.map((x, i) => x + o.m[i])); }
    subtract(o) { return new M(this.m.map((x, i) => x - o.m[i])); }
    multiply(o) {
      if (typeof o === 'number') return new M(this.m.map(x => x * o));
      const cell = (i, at) => parts.reduce((s, _, k) => s + this.m[k * n + i] * at(k), 0);
      if (!o.m) return new V(parts.map((_, i) => cell(i, k => number(o[parts[k]], 0))));
      return new M(cells.map(c => cell(c % n, k => o.m[Math.floor(c / n) * n + k])));
    }
    transpose() { return new M(cells.map(c => this.m[(c % n) * n + Math.floor(c / n)])); }
    /** The inverse and the determinant at once. */
    solve() {
      const a = Array.from({ length: n }, (_, r) => [...parts.map((_, c) => this.m[c * n + r]), ...parts.map((_, c) => +(c === r))]);
      let d = 1;
      for (let i = 0; i < n; i++) {
        let p = i;
        for (let r = i + 1; r < n; r++) if (Math.abs(a[r][i]) > Math.abs(a[p][i])) p = r;
        if (Math.abs(a[p][i]) < 1e-12) return [new M(), 0];
        if (p !== i) { [a[p], a[i]] = [a[i], a[p]]; d = -d; }
        const x = a[i][i];
        d *= x;
        a[i] = a[i].map(v => v / x);
        for (let r = 0; r < n; r++) if (r !== i) { const f = a[r][i]; a[r] = a[r].map((v, k) => v - f * a[i][k]); }
      }
      return [new M(cells.map(c => a[c % n][n + Math.floor(c / n)])), d];
    }
    inverse() { return this.solve()[0]; }
    determinant() { return this.solve()[1]; }
    column(i) { return new Vec3(this.m[i * n], this.m[i * n + 1], this.m[i * n + 2]); }
    right() { return this.column(0); }
    up() { return this.column(1); }
    forward() { return this.column(2); }
    translation(v) {
      const at = n * (n - 1), own = ['x', 'y', 'z'].slice(0, n - 1);
      if (v === undefined) return new P(own.map((_, i) => this.m[at + i]));
      own.forEach((k, i) => { this.m[at + i] = number(v[k], 0); });
      return this;
    }
    translate(v) { return this.multiply(M.fromTranslation(v)); }
    rotate(...a) { return this.multiply(M.fromRotation(...a)); }
    scale(v) { return this.multiply(M.fromScale(v)); }
    transformPoint(v) { return this.transformDirection(v).add(this.translation()); }
    transformDirection(v) {
      const own = ['x', 'y', 'z'].slice(0, n - 1);
      return new P(own.map((_, i) => own.reduce((s, k, c) => s + this.m[c * n + i] * number(v[k], 0), 0)));
    }
    equals(o) { return this.m.every((x, i) => Math.abs(x - o.m[i]) < 1e-6); }
    toString() { return this.m.join(' '); }
    static identity() { return new M(); }
    static fromTranslation(v) { return new M().translation(v); }
    static fromScale(v) {
      const s = new P(v), r = new M();
      ['x', 'y', 'z'].slice(0, n - 1).forEach((k, i) => { r.m[i * (n + 1)] = s[k]; });
      return r;
    }
    static fromBasis(...axes) {
      const r = new M();
      axes.forEach((v, c) => ['x', 'y', 'z'].slice(0, n - 1).forEach((k, i) => { r.m[c * n + i] = v[k]; }));
      return r;
    }
  }
  return M;
}

const Mat3 = matrix(3, Vec3, Vec2), Mat4 = matrix(4, Vec4, Vec3);
Mat3.fromRotation = angle => {
  const s = Math.sin(angle * DEGREE), c = Math.cos(angle * DEGREE);
  return new Mat3([c, s, 0, -s, c, 0, 0, 0, 1]);
};
Mat3.fromMat4 = o => new Mat3([0, 1, 2, 4, 5, 6, 8, 9, 10].map(i => o.m[i]));
Mat3.compose = (at, angle, scale) => Mat3.fromTranslation(at).rotate(angle).scale(scale);
Mat3.prototype.angle = function () { return Math.atan2(this.m[1], this.m[0]) / DEGREE; };
Mat3.prototype.decompose = function () {
  return { translation: this.translation(), rotation: this.angle(), scale: new Vec2(Math.hypot(this.m[0], this.m[1]), Math.hypot(this.m[3], this.m[4])) };
};
Mat4.fromRotation = (angle, axis) => {
  const { x, y, z } = new Vec3(axis).normalize(), s = Math.sin(angle * DEGREE), c = Math.cos(angle * DEGREE), t = 1 - c;
  return new Mat4([t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0, t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0,
    t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0, 0, 0, 0, 1]);
};
Mat4.fromEuler = (x, y, z) => {
  const a = typeof x === 'object' ? x : { x, y, z };
  return Mat4.fromRotation(a.z, new Vec3(0, 0, 1)).rotate(a.y, new Vec3(0, 1, 0)).rotate(a.x, new Vec3(1, 0, 0));
};
Mat4.lookAt = (eye, center, up) => {
  const back = new Vec3(eye).subtract(center).normalize(), right = new Vec3(up).cross(back).normalize();
  return Mat4.fromBasis(right, back.cross(right), back).transpose().translate(new Vec3(eye).negate());
};
Mat4.compose = (at, angles, scale) => Mat4.fromTranslation(at).multiply(Mat4.fromEuler(angles)).scale(scale);
Object.assign(Mat4.prototype, {
  extractEuler() {
    const [x, y, z] = [0, 1, 2].map(i => this.column(i).normalize());
    return new Vec3(Math.atan2(y.z, z.z), Math.asin(Math.max(-1, Math.min(1, -x.z))), Math.atan2(x.y, x.x)).divide(DEGREE);
  },
  normalMatrix() { return Mat3.fromMat4(this).inverse().transpose(); },
  decompose() {
    return { translation: this.translation(), rotation: this.extractEuler(), scale: new Vec3([0, 1, 2].map(i => this.column(i).length())) };
  },
});

const modules = {
  WEMath: {
    smoothStep: (a, b, v) => { const t = Math.max(0, Math.min(1, (v - a) / (b - a))); return t * t * (3 - 2 * t); },
    mix: (a, b, t) => a + (b - a) * t,
    deg2rad: DEGREE,
    rad2deg: 1 / DEGREE,
  },
  WEVector: {
    angleVector2: angle => new Vec2(1, 0).rotate(angle),
    vectorAngle2: v => new Vec2(v).angle(),
  },
  WEColor: {
    rgb2hsv: ({ x, y, z }) => {
      const high = Math.max(x, y, z), d = high - Math.min(x, y, z);
      const h = !d ? 0 : high === x ? ((y - z) / d + 6) % 6 : high === y ? (z - x) / d + 2 : (x - y) / d + 4;
      return new Vec3(h / 6, high ? d / high : 0, high);
    },
    hsv2rgb: ({ x, y, z }) => {
      const part = k => { const t = Math.abs((((x + k) % 1 + 1) % 1) * 6 - 3); return z * (1 + (Math.max(0, Math.min(1, t - 1)) - 1) * y); };
      return new Vec3(part(1), part(2 / 3), part(1 / 3));
    },
    normalizeColor: c => new Vec3(c).divide(255),
    expandColor: c => new Vec3(c).multiply(255),
  },
};

const shared = {}, console = { log() {}, error() {}, warn() {}, info() {} };
const input = { cursorWorldPosition: new Vec3(0), cursorScreenPosition: new Vec2(0), cursorLeftDown: false };
class AnimationEvent {}
Object.assign(AnimationEvent, { LIFECYCLE_ENTER: 'enter', LIFECYCLE_EXIT: 'exit' });
class CameraEvent {}
Object.assign(CameraEvent, {
  TYPE_PATH_STARTED: 'pathstarted', TYPE_PATH_COMPLETED: 'pathcompleted', TYPE_ALL_PATHS_COMPLETED: 'allpathscompleted',
  TYPE_CAMERA_ACTIVATED: 'cameraactivated', TYPE_CAMERA_DEACTIVATED: 'cameradeactivated',
});
class CursorEvent {}
class MediaStatusEvent {}
class MediaTimelineEvent {}
class MediaThumbnailEvent {}
class MediaPlaybackEvent {}
Object.assign(MediaPlaybackEvent, { PLAYBACK_STOPPED: 0, PLAYBACK_PLAYING: 1, PLAYBACK_PAUSED: 2 });
class MediaPropertiesEvent {}
Object.assign(MediaPropertiesEvent, { CONTENT_TYPE_UNKNOWN: '', CONTENT_TYPE_MUSIC: 'music', CONTENT_TYPE_VIDEO: 'video', CONTENT_TYPE_IMAGE: 'image' });

// shortcut: kept only until the wallpaper closes, write it to a file when a wallpaper needs more.
const localStorage = (() => {
  const all = new Map(), key = (k, where) => (where || 'screen') + ' ' + k;
  return {
    LOCATION_GLOBAL: 'global',
    LOCATION_SCREEN: 'screen',
    get: (k, where) => all.has(key(k, where)) ? JSON.parse(all.get(key(k, where))) : undefined,
    set(k, v, where) { const text = JSON.stringify(v); if (text !== undefined && all.size < 1000 && text.length <= 1e5) all.set(key(k, where), text); },
    delete: (k, where) => all.delete(key(k, where)),
    remove: (k, where) => all.delete(key(k, where)),
    clear(where) { for (const k of [...all.keys()]) if (k.startsWith((where || 'screen') + ' ')) all.delete(k); return true; },
  };
})();

function createScriptProperties() {
  const values = {}, builder = { finish: () => values };
  const add = o => { values[o.name] = o.value !== undefined ? o.value : o.options?.[0]?.value; return builder; };
  for (const k of ['addSlider', 'addCheckbox', 'addCombo', 'addText', 'addTextInput', 'addFile', 'addDirectory']) builder[k] = add;
  builder.addColor = o => { values[o.name] = new Vec3(o.value ?? 1); return builder; };
  return builder;
}

const ISoundLayer = { PLAYBACK_LOOP: 'loop', PLAYBACK_RANDOM: 'random', PLAYBACK_SINGLE: 'single' };
const IScene = { BEFORE: 'before', AFTER: 'after' };

const { thisScene, engine } = (() => {
  // What changed since Rust last asked.
  const changes = new Map(), moves = new Map();
  let made = [], gone = [], sorted = false, errors = [];

  const layers = [], scripts = [], timers = [], timelines = [];
  let names = null, running = null, now = 0, ticks = 0, colors = new Set();

  /** Whether two values are the same. Writing numbers as text to compare them takes much longer. */
  const same = (a, b) => a === b || (a instanceof Object && b instanceof Object && a.constructor === b.constructor
    && (a.x === undefined ? String(a) === String(b) : a.x === b.x && a.y === b.y && a.z === b.z && a.w === b.w));
  const copy = v => (typeof v?.copy === 'function' ? v.copy() : v);

  const send = (id, path, v) => changes.set(id + ' ' + path, [id, path, v !== null && typeof v === 'object' ? v.toString() : v]);

  /** Runs a part of a script. One that fails does not stop the others. */
  const attempt = (s, f, ...a) => {
    const before = running;
    running = s;
    try { const r = f(...a); s.bad = 0; return r; } catch (e) {
      s.bad = (s.bad || 0) + 1;
      if (!s.told) { s.told = true; errors.push([s.where, String(e?.message ?? e)]); }
    } finally { running = before; }
  };

  /** Something that plays frames. Rust works out the same frame from the same numbers. */
  class Timeline {
    constructor(key, { name = '', fps = 30, length = 1, mode = 'loop', paused = false }) {
      Object.assign(this, { key, name, fps, mode, frameCount: length, duration: length / fps, state: [0, 0, 1, !paused] });
    }
    put(frame, rate, on) { this.state = [frame, now, rate, on]; moves.set(this.key, [this.key, ...this.state]); }
    raw() { const [frame, since, rate, on] = this.state; return on ? frame + (now - since) * this.fps * rate : frame; }
    getFrame() {
      const f = this.raw(), n = this.frameCount;
      if (this.mode === 'single') return Math.max(0, Math.min(n, f));
      if (this.mode === 'mirror') return n - Math.abs((f % (2 * n) + 2 * n) % (2 * n) - n);
      return (f % n + n) % n;
    }
    ended() { const f = this.raw(); return this.mode === 'single' && (this.state[2] < 0 ? f <= 0 : f >= this.frameCount); }
    isPlaying() { return this.state[3] && !this.ended(); }
    get rate() { return this.state[2]; }
    set rate(r) { r = number(r, 1); if (r !== this.state[2]) this.put(this.getFrame(), r, this.state[3]); }
    play() { if (!this.isPlaying()) this.put(this.ended() && this.state[2] > 0 ? 0 : this.getFrame(), this.state[2], true); }
    pause() { if (this.state[3]) this.put(this.getFrame(), this.state[2], false); }
    stop() { this.put(0, this.state[2], false); }
    setFrame(f) { this.put(number(f, 0), this.state[2], this.state[3]); }
    join() { this.put(now * this.fps, 1, true); }
    addEndedCallback() {}
    getCurrentTime() { return this.getFrame() / this.fps; }
    setCurrentTime(t) { this.setFrame(t * this.fps); }
  }

  const KINDS = {
    origin: Vec3, angles: Vec3, scale: Vec3, color: Vec3, backgroundcolor: Vec3, colorn: Vec3, clearcolor: Vec3, bloomtint: Vec3,
    size: Vec2, parallaxDepth: Vec2, padding: Vec2,
  };
  const USUAL = { scale: 1, color: 1, colorn: 1, parallaxDepth: 1, alpha: 1, brightness: 1, visible: true, solid: true, text: '', rate: 1, count: 1, speed: 1, lifetime: 1 };
  for (let i = 0; i < 8; i++) KINDS['controlpoint' + i] = KINDS['controlpointangle' + i] = Vec3;
  const TEXTS = new Set(['text', 'font', 'alignment', 'horizontalalign', 'verticalalign', 'anchor', 'name']);
  const YES = new Set(['visible', 'solid', 'perspective', 'opaquebackground', 'limitrows', 'limitwidth', 'limituseellipsis', 'bloom', 'cameraparallax']);

  const fit = (key, v) => {
    if (KINDS[key]) return new KINDS[key](v ?? USUAL[key] ?? 0);
    if (TEXTS.has(key)) return String(v ?? USUAL[key] ?? '');
    if (YES.has(key)) return !!(v ?? USUAL[key]);
    return typeof v === 'string' && v !== '' ? number(v, v) : v ?? USUAL[key] ?? 0;
  };

  /** Gives an object properties that tell Rust when they change. */
  const properties = (to, keys, id, prefix) => {
    for (const key of keys) {
      // Files hold angles in radians, scripts think in degrees.
      const unit = key === 'angles' ? DEGREE : 0;
      Object.defineProperty(to, key, {
        enumerable: true,
        get() { const v = this.values[key]; return v === undefined ? fit(key) : copy(v); },
        set(v) {
          const old = this.values[key];
          if (same(old, v)) return;
          v = fit(key, v);
          if (same(old, v) || (typeof v === 'number' && v !== v)) return;
          this.values[key] = v;
          send(id(this), prefix(this) + key, unit ? v.multiply(unit) : v);
        },
      });
    }
  };

  class Material {
    constructor(layer, path, values) { Object.assign(this, { layer, path, values }); }
    getAnimation(name) { return this.layer.getAnimation(name); }
  }
  /** Any name is a number of the shader. Small and capital letters are the same. */
  const material = (layer, path, constants) => {
    const m = new Material(layer, path, {});
    for (const k in constants) m.values[k.toLowerCase()] = guess(constants[k]);
    return new Proxy(m, {
      get(t, k) { return k in t || typeof k !== 'string' ? t[k] : t.values[k.toLowerCase()]; },
      set(t, k, v) { k = String(k).toLowerCase(); t.values[k] = v; send(layer.id, path + k, v); return true; },
    });
  };

  class Effect {
    constructor(layer, index, { name = '', visible = true, passes = [] }) {
      Object.assign(this, { layer, name, values: { visible } });
      this.path = `effects.${index}.`;
      this.materials = passes.map((c, i) => material(layer, `${this.path}passes.${i}.`, c));
    }
    getMaterial(i) { return this.materials[i] ?? null; }
    getMaterialCount() { return this.materials.length; }
    setMaterialProperty(name, v) { for (const m of this.materials) m[name] = v; }
    executeMaterialFunction() {}
    getAnimation(name) { return this.layer.getAnimation(name); }
  }
  properties(Effect.prototype, ['visible'], e => e.layer.id, e => e.path);

  class Instance {
    constructor(layer, values) { Object.assign(this, { layer, values: {} }); for (const k in values) this.values[k] = fit(k, values[k]); }
    getAnimation(name) { return this.layer.getAnimation(name); }
  }
  properties(Instance.prototype, ['alpha', 'size', 'count', 'speed', 'lifetime', 'rate', 'brightness', 'colorn',
    ...[0, 1, 2, 3, 4, 5, 6, 7].flatMap(i => ['controlpoint' + i, 'controlpointangle' + i])], i => i.layer.id, () => 'instance.');

  class PuppetMove {
    constructor(layer, index, values) { Object.assign(this, { layer, index, name: values.name ?? '', values }); }
    play() {} pause() {} stop() {} setFrame() {} addEndedCallback() {}
    getFrame() { return 0; }
    isPlaying() { return this.visible; }
    getAnimation() { return null; }
  }
  properties(PuppetMove.prototype, ['rate', 'blend', 'visible'], a => a.layer.id, a => `animationlayers.${a.index}.`);

  class Layer {
    constructor(o) {
      Object.assign(this, { id: o.id, name: o.name ?? '', first: o.values, values: {}, parent: o.parent, playing: true });
      for (const k in o.values) this.values[k] = fit(k, o.values[k]);
      if (this.values.angles) this.values.angles = this.values.angles.divide(DEGREE);
      this.timelines = (o.timelines ?? []).map(t => (timelines[t.key] = new Timeline(t.key, t)));
      this.texture = o.frames && new Timeline('texture ' + o.id, { fps: o.frames[0] / o.frames[1], length: o.frames[0] });
      this.effects = (o.effects ?? []).map((e, i) => new Effect(this, i, e));
      this.moves = (o.moves ?? []).map((m, i) => new PuppetMove(this, i, m));
      this.instance = new Instance(this, o.instance ?? {});
    }
    getAnimation(name) { return (name === undefined ? this.timelines[0] : this.timelines.find(t => t.name === name)) ?? null; }
    getTextureAnimation() { return this.texture ?? null; }
    getVideoTexture() { return (this.film ??= new Timeline('film ' + this.id, { length: 1e9 })); }
    getEffect(n) { return (typeof n === 'number' ? this.effects[n] : this.effects.find(e => e.name === n)) ?? null; }
    getEffectCount() { return this.effects.length; }
    getAnimationLayer(n) { return (typeof n === 'number' ? this.moves[n] : this.moves.find(m => m.name === n)) ?? null; }
    getAnimationLayerCount() { return this.moves.length; }
    getParent() { return find(this.parent); }
    getChildren() { return layers.filter(l => l.parent === this.id); }
    setParent(p) { this.parent = find(p)?.id; send(this.id, 'parent', this.parent ?? null); }
    getTransformMatrix() {
      const own = Mat4.compose(this.origin, this.angles, this.scale), parent = this.getParent();
      return parent ? parent.getTransformMatrix().multiply(own) : own;
    }
    rotateObjectSpace(a) { this.angles = Mat4.fromEuler(this.angles).multiply(Mat4.fromEuler(new Vec3(a).divide(DEGREE))).extractEuler(); }
    play() { this.playing = true; send(this.id, 'playing', true); }
    pause() { this.playing = false; send(this.id, 'playing', false); }
    stop() { this.pause(); }
    isPlaying() { return this.playing; }
    emitParticles(n = 1) { send(this.id, 'emit', n); }
  }
  properties(Layer.prototype, ['origin', 'angles', 'scale', 'parallaxDepth', 'visible', 'solid', 'size', 'alpha', 'brightness', 'color',
    'alignment', 'perspective', 'text', 'pointsize', 'font', 'padding', 'horizontalalign', 'verticalalign', 'anchor', 'opaquebackground',
    'backgroundcolor', 'backgroundbrightness', 'limitrows', 'maxrows', 'limitwidth', 'maxwidth', 'limituseellipsis', 'volume'], l => l.id, () => '');

  const find = l => {
    if (l === undefined || l === null) return null;
    if (typeof l === 'object') return l;
    if (typeof l === 'string') {
      names ??= new Map([...layers].reverse().map(l => [l.name, l]));
      return names.get(l) ?? layers.find(x => String(x.id) === l) ?? null;
    }
    return layers.find(x => x.id === l) ?? null;
  };
  const insert = (l, index) => { layers.splice(Math.max(0, Math.min(layers.length, index)), 0, l); names = null; sorted = true; };

  class Scene {
    constructor() { this.values = {}; }
    getLayer(l) { return typeof l === 'number' ? layers[l] ?? null : find(l); }
    getLayerByID(id) { return layers.find(l => String(l.id) === String(id)) ?? null; }
    getLayerCount() { return layers.length; }
    enumerateLayers() { return [...layers]; }
    getLayerIndex(l) { return typeof l === 'number' ? (layers[l] ? l : -1) : layers.indexOf(find(l)); }
    getInitialLayerConfig(l) { l = this.getLayer(l) ?? find(l); return l && { ...l.first, name: l.name, like: l.id }; }
    createLayer(o, index) {
      if (typeof o === 'string') o = { image: o };
      o = JSON.parse(JSON.stringify(o ?? {}, (_, v) => v instanceof Vec2 || v instanceof Vec3 || v instanceof Vec4 ? v.toString() : v));
      const from = running?.e?.__workshopId;
      if (from) o.workshop = String(from);
      const values = {};
      for (const k in o) if (k in Layer.prototype && typeof o[k] !== 'object') values[k] = o[k];
      const like = find(o.like), id = 1e9 + thisScene.made++;
      const l = new Layer({ id, name: o.name, values, parent: o.parent ?? like?.parent, effects: like?.effects.map(e => ({ name: e.name, visible: e.visible, passes: e.materials.map(m => ({ ...m.values })) })) });
      const own = running ? layers.indexOf(running.layer) : -1;
      insert(l, index === 'before' && own >= 0 ? own : index === 'after' && own >= 0 ? own + 1 : typeof index === 'number' ? index : layers.length);
      made.push({ ...o, id });
      return l;
    }
    duplicateLayer(l) { l = this.getLayer(l) ?? find(l); return l && this.createLayer(this.getInitialLayerConfig(l), layers.indexOf(l) + 1); }
    sortLayer(l, index) {
      const from = this.getLayerIndex(l);
      if (from < 0) return false;
      const [x] = layers.splice(from, 1);
      insert(x, index);
      return true;
    }
    destroyLayer(l) {
      const at = this.getLayerIndex(l);
      if (at < 0) return false;
      const [x] = layers.splice(at, 1);
      for (const s of scripts) if (s.layer === x) s.off = true;
      names = null;
      gone.push(x.id);
      return true;
    }
    getAnimation() { return null; }
    getActiveCamera() { return null; }
    setActiveCamera() { return false; }
    getCameraTransforms() { return { eye: new Vec3(0, 0, 1), center: new Vec3(0), up: new Vec3(0, 1, 0), zoom: 1 }; }
    setCameraTransforms() { return false; }
    on() {}
    off() {}
  }
  properties(Scene.prototype, ['bloom', 'bloomstrength', 'bloomthreshold', 'bloomtint', 'bloomhdrstrength', 'bloomhdrthreshold', 'bloomhdrscatter',
    'bloomhdrfeather', 'bloomhdriterations', 'clearcolor', 'cameraparallax', 'cameraparallaxamount', 'cameraparallaxdelay', 'cameraparallaxmouseinfluence'], () => null, () => '');
  const thisScene = new Scene();
  thisScene.made = 0;

  const later = (f, ms, every) => {
    if (typeof f !== 'function') return null;
    const t = { f, at: now + number(ms, 0) / 1000, every, script: running ?? { where: '' } };
    timers.push(t);
    return () => { t.f = null; };
  };
  const EASE = {
    linear: t => t, easeIn: t => t * t, easeOut: t => t * (2 - t), easeInOut: t => (t < 0.5 ? 2 * t * t : 1 - 2 * (1 - t) * (1 - t)),
  };
  const engine = {
    AUDIO_RESOLUTION_16: 16,
    AUDIO_RESOLUTION_32: 32,
    AUDIO_RESOLUTION_64: 64,
    frametime: 0,
    runtime: 0,
    timeOfDay: 0,
    userProperties: {},
    canvasSize: new Vec2(0),
    screenResolution: new Vec2(0),
    buffers: {},
    registerAudioBuffers(n = 64) {
      n = n <= 16 ? 16 : n <= 32 ? 32 : 64;
      return (engine.buffers[n] ??= { left: new Float32Array(n), right: new Float32Array(n), average: new Float32Array(n) });
    },
    registerAsset: name => name,
    setTimeout: (f, ms) => later(f, ms, 0),
    setInterval: (f, ms) => (ms > 0 ? later(f, ms, ms / 1000) : null),
    /** (object, name, [from,] to, options) or (get, set, [from,] to, options). */
    animate(a, b, ...rest) {
      const o = rest.pop() ?? {}, to = rest.pop();
      const get = typeof a === 'function' ? a : () => a[b], set = typeof a === 'function' ? b : v => { a[b] = v; };
      const time = number(o.milliseconds ?? o.duration, number(o.seconds, 0) * 1000), wait = number(o.delaymilliseconds ?? o.delay, number(o.delayseconds, 0) * 1000);
      const ease = EASE[o.easing] ?? EASE.linear;
      let from = rest.pop(), start = null, after = [];
      const step = () => {
        start ??= now;
        from ??= get();
        const t = time > 0 ? Math.min(1, (now - start) * 1000 / time) : 1, k = ease(t);
        set(typeof to === 'number' ? from + (to - from) * k : new to.constructor(from).mix(to, k));
        if (t < 1) return;
        cancel();
        o.onComplete?.();
        after.forEach(f => f());
      };
      const cancel = later(step, wait, 1e-6);
      const handle = () => { const on = !after.done; after.done = true; cancel(); if (on) o.onCancelled?.(); return on; };
      handle.then = f => { after.push(f); return handle; };
      after.push(() => { after.done = true; });
      return handle;
    },
    isObjectValid: o => !!o && (!(o instanceof Layer) || layers.includes(o)),
    isDesktopDevice: () => true,
    isMobileDevice: () => false,
    isTabletDevice: () => false,
    isWallpaper: () => true,
    isScreensaver: () => false,
    isRunningInEditor: () => false,
    isPortrait: () => engine.screenResolution.y > engine.screenResolution.x,
    isLandscape: () => engine.screenResolution.y <= engine.screenResolution.x,
    openUserShortcut: () => false,
  };

  /** The value a text stands for: `1 0 0.5` is a vector. */
  const guess = v => {
    if (typeof v !== 'string' || !v.trim()) return v;
    const all = v.trim().split(/\s+/).map(Number);
    if (all.some(x => x !== x) || all.length > 4) return v;
    return all.length === 1 ? all[0] : new [Vec2, Vec3, Vec4][all.length - 2](all);
  };
  const like = (old, v) => typeof old === 'object' && old ? new Vec3(v) : typeof old === 'number' ? number(v, old) : typeof old === 'boolean' ? !!v : v;

  /** Takes over what a script returned for the value it belongs to. */
  const put = (s, v) => {
    if (v === undefined || v !== v) return;
    s.value = v;
    if (s.own) { s.layer[s.key] = v; s.value = s.layer.values[s.key]; return; }
    if (!same(s.last, v)) { s.last = copy(v); send(s.layer.id, s.path, v); }
  };
  const tell = (name, ...a) => { for (const s of [...scripts]) if (!s.off && typeof s.e[name] === 'function') attempt(s, s.e[name], ...a); };
  const colored = o => { for (const k in o) if (colors.has(k)) o[k] = new Vec3(o[k]); return o; };

  /** Turns the text of a script into a function that gives back what the script exports. */
  const compile = text => {
    const own = new Set();
    text = text
      .replace(/import\s*\*\s*as\s+(\w+)\s+from\s+['"](\w+)['"]\s*;?/g, 'const $1 = modules.$2;')
      .replace(/import\s*\{([^}]*)\}\s*from\s+['"](\w+)['"]\s*;?/g, (_, list, from) => `const {${list.replace(/\bas\b/g, ':')}} = modules.${from};`)
      .replace(/export\s*\{([^}]*)\}\s*;?/g, (_, list) => { list.split(',').forEach(n => n.trim() && own.add(n.trim().split(/\s+/)[0])); return ''; })
      .replace(/export\s+(async\s+)?(function|class|let|var|const)\s+(\w+)/g, (_, a, kind, name) => { own.add(name); return `${a ?? ''}${kind} ${name}`; });
    const get = [...own].map(n => `${n}: typeof ${n} === 'undefined' ? undefined : ${n}`).join(', ');
    return (0, eval)(`(function (thisLayer, thisObject) { ${text}\n; return { ${get} }; })`);
  };

  const CURSOR = ['cursorEnter', 'cursorLeave', 'cursorMove', 'cursorDown', 'cursorUp', 'cursorClick'];
  let over = new Map(), pressed = new Set(), mouse = '';
  const cursor = (at, down, hits) => {
    const place = at.toString(), moved = place !== mouse, was = input.cursorLeftDown;
    const on = new Map(hits.map(h => [h[0], new Vec3(h[1], h[2], 0)]));
    mouse = place;
    for (const s of [...scripts]) {
      if (s.off || !s.cursor) continue;
      const id = s.layer.id, here = on.get(id);
      if (!here && !over.has(id) && !pressed.has(id)) continue;
      const e = Object.assign(new CursorEvent(), { worldPosition: at, localPosition: here ?? over.get(id) ?? new Vec3(0) });
      const call = name => { if (typeof s.e[name] === 'function') attempt(s, s.e[name], e); };
      if (here && !over.has(id)) call('cursorEnter');
      if (moved && (here || pressed.has(id))) call('cursorMove');
      if (here && down && !was) call('cursorDown');
      if (!down && was && (here || pressed.has(id))) call('cursorUp');
      if (here && !down && was && pressed.has(id)) call('cursorClick');
      if (!here && over.has(id)) call('cursorLeave');
    }
    if (down && !was) pressed = new Set(on.keys());
    if (!down) pressed = new Set();
    over = on;
    input.cursorLeftDown = down;
  };

  let song = {};
  const none = () => ({ title: '', artist: '', album: '', state: 0, cover: false, colors: [0, 0, 0, 1, 1] });

  globalThis.host = {
    scene(values) { for (const k in values) thisScene.values[k] = fit(k, values[k]); },
    layer(o) { layers.push(new Layer(o)); names = null; },
    /** `path` says which value of the layer it is, `own` whether the layer has a property for it. No
     *  layer means the scene itself. */
    script({ layer, path, own, text, value, properties, follow, timeline }) {
      const l = layer === null ? thisScene : find(layer), key = path.split('.').pop();
      const s = { layer: l, path, own, key, where: `${l.name ?? 'scene'}.${path}`, follow, e: {} };
      const part = /^effects\.(\d+)\.(?:passes\.(\d+)\.)?/.exec(path);
      const effect = part && l.effects[part[1]];
      const home = (part && (part[2] === undefined ? effect : effect?.getMaterial(part[2]))) || (path.startsWith('instance.') ? l.instance : l);
      const thisObject = own ? l : Object.create(home, { getAnimation: { value: name => (name === undefined && timelines[timeline]) || l.getAnimation(name) } });
      if (own && timeline !== undefined) s.timeline = timelines[timeline];
      s.value = own ? l[key] : key === 'visible' ? value !== false : guess(value);
      const target = own && s.timeline ? new Proxy(l, { get: (t, k) => (k === 'getAnimation' ? n => (n === undefined ? s.timeline : t.getAnimation(n)) : t[k]), set: (t, k, v) => { t[k] = v; return true; } }) : thisObject;
      attempt(s, () => {
        s.e = compile(text)(l, target);
        const p = s.e.scriptProperties;
        for (const k in properties) if (p) p[k] = p[k] === undefined ? guess(properties[k]) : like(p[k], properties[k]);
        s.cursor = CURSOR.some(k => typeof s.e[k] === 'function');
        scripts.push(s);
      });
    },
    start({ user, colors: list, canvas, screen }) {
      colors = new Set(list);
      engine.userProperties = colored(user);
      engine.canvasSize = new Vec2(canvas);
      engine.screenResolution = new Vec2(screen);
      for (const s of [...scripts]) {
        if (s.e.init) put(s, attempt(s, s.e.init, s.value));
        if (s.e.applyUserProperties) attempt(s, s.e.applyUserProperties, { ...engine.userProperties });
      }
      tell('mediaStatusChanged', { enabled: true });
      host.song(none());
      const has = k => scripts.some(s => typeof s.e[k] === 'function');
      return { cursor: scripts.filter(s => s.cursor).map(s => s.layer.id), song: ['mediaPropertiesChanged', 'mediaPlaybackChanged', 'mediaThumbnailChanged'].some(has) };
    },
    tick({ step, time, day, at, screen, down, hits, sizes }, levels) {
      now = time;
      Object.assign(engine, { frametime: step, runtime: time, timeOfDay: day });
      input.cursorWorldPosition = new Vec3(at);
      input.cursorScreenPosition = new Vec2(screen);
      for (const [id, w, h] of sizes) { const l = find(id); if (l) l.values.size = new Vec2(w, h); }
      if (levels) for (const n in engine.buffers) {
        const b = engine.buffers[n], k = 64 / n;
        for (let i = 0; i < n; i++) {
          let l = 0, r = 0;
          for (let j = i * k; j < (i + 1) * k; j++) { l = Math.max(l, levels[j]); r = Math.max(r, levels[64 + j]); }
          b.left[i] = l; b.right[i] = r; b.average[i] = (l + r) / 2;
        }
      }
      cursor(input.cursorWorldPosition, down, hits);
      for (const t of [...timers]) {
        if (!t.f || t.at > now) continue;
        const f = t.f;
        if (t.every) t.at = Math.max(t.at + t.every, now); else t.f = null;
        attempt(t.script, f);
      }
      if (timers.length) { const left = timers.filter(t => t.f); timers.length = 0; timers.push(...left); }
      ticks++;
      for (const s of [...scripts]) {
        // One that always fails is only tried now and then: errors take long to make.
        if (!s.e.update || s.off || (s.bad > 100 && ticks % 30)) continue;
        put(s, attempt(s, s.e.update, copy(s.value)));
      }
      return host.news();
    },
    /** Everything that changed since the last time, or nothing. */
    news() {
      if (!changes.size && !moves.size && !made.length && !gone.length && !sorted && !errors.length) return;
      const n = { set: [...changes.values()], moves: [...moves.values()], made, gone, errors, order: sorted ? layers.map(l => l.id) : null };
      changes.clear();
      moves.clear();
      made = []; gone = []; errors = []; sorted = false;
      return n;
    },
    /** The person changed settings. `values` are those of layers that follow one of them. */
    set({ user, values }) {
      const changed = colored(user);
      Object.assign(engine.userProperties, changed);
      for (const [id, key, v] of values) {
        const l = find(id);
        if (!l) continue;
        l.values[key] = key === 'angles' ? fit(key, v).divide(DEGREE) : fit(key, v);
        for (const s of scripts) if (s.own && s.layer === l && s.key === key) s.value = l[key];
      }
      for (const s of scripts) for (const k in s.follow) {
        const p = s.e.scriptProperties;
        if (p && s.follow[k] in user) p[k] = like(p[k], user[s.follow[k]]);
      }
      tell('applyUserProperties', { ...changed });
    },
    song(s) {
      const old = song, first = !('title' in old);
      song = s;
      if (first || ['title', 'artist', 'album'].some(k => old[k] !== s[k])) {
        tell('mediaPropertiesChanged', Object.assign(new MediaPropertiesEvent(), { title: s.title, artist: s.artist, subTitle: '', albumTitle: s.album, albumArtist: s.artist, genres: '', contentType: s.title ? 'music' : '' }));
      }
      if (first || old.state !== s.state) tell('mediaPlaybackChanged', Object.assign(new MediaPlaybackEvent(), { state: s.state }));
      if (first || old.cover !== s.cover) {
        const [primaryColor, secondaryColor, tertiaryColor, textColor, highContrastColor] = s.colors.map(c => new Vec3(c));
        tell('mediaThumbnailChanged', Object.assign(new MediaThumbnailEvent(), { hasThumbnail: !!s.cover, primaryColor, secondaryColor, tertiaryColor, textColor, highContrastColor }));
      }
    },
    resize({ screen }) { engine.screenResolution = new Vec2(screen); tell('resizeScreen', new Vec2(screen)); },
    /** A script ran too long and was cut off. It does not run again. */
    cut() { const s = running; running = null; if (s) { s.off = true; s.e = {}; } return s ? s.where : ''; },
  };
  return { thisScene, engine };
})();
