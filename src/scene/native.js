'use strict';
// What the script of a self-made wallpaper can use: `layer`, `audio`, `mouse`, `time` and `song`.
// Naptop calls the functions of `host`.
(() => {
  const layers = new Map();
  let changes = [];
  let update = null;
  const audio = { bass: 0, mid: 0, treble: 0, volume: 0, bands: new Float32Array(64) };
  const mouse = { x: 0, y: 0, down: false };
  const time = { hour: 0, minute: 0, second: 0, day: 1, month: 1, year: 2000, weekday: 0, passed: 0 };
  const song = { title: '', artist: '', album: '', state: 'stopped' };

  const wanted = { number: 'a number', boolean: 'true or false', string: 'a text' };
  const fixed = ['name', 'type', 'file'];

  const find = (name) => {
    const l = layers.get(String(name));
    if (!l) throw new ReferenceError(`there is no layer "${name}"`);
    return l;
  };
  const show = (name, values) => {
    const known = (key) => {
      const { choices } = find(name);
      if (!Object.hasOwn(values, key)) throw new TypeError(`layer "${name}" has no "${String(key)}"`);
      return choices[key];
    };
    return new Proxy(values, {
      get(all, key) {
        if (typeof key === 'symbol' || key in Object.prototype || key === 'toJSON') return all[key];
        known(key);
        return all[key];
      },
      set(all, key, value) {
        const list = known(key);
        if (fixed.includes(key)) throw new TypeError(`a script cannot change "${key}" of a layer`);
        const old = all[key];
        if (typeof old === 'string' && typeof value === 'number') value = String(value);
        if (typeof value !== typeof old || (typeof value === 'number' && !Number.isFinite(value))) {
          throw new TypeError(`"${key}" of layer "${name}" has to be ${wanted[typeof old]}`);
        }
        if (key.startsWith('color') && !/^#[0-9a-f]{6}$/i.test(value)) {
          throw new TypeError(`"${key}" of layer "${name}" has to be a color like "#FFC48A"`);
        }
        if (list && !list.includes(value)) {
          throw new TypeError(`"${key}" of layer "${name}" has to be one of ${list.join(', ')}`);
        }
        if (value !== old) {
          all[key] = value;
          changes.push([name, key, value]);
        }
        return true;
      },
    });
  };

  // Plain properties, so that a script can still use these names for something of its own.
  Object.assign(globalThis, {
    audio, mouse, time, song,
    layer: (name) => find(name).shown,
    host: {
      layers(list) {
        changes = [];
        const old = new Map(layers);
        layers.clear();
        for (const { name, values, choices } of list) {
          // A script may keep a layer in a constant, so it stays the same object with new values.
          const l = old.get(name) ?? { values };
          if (l.values !== values) {
            for (const key of Object.keys(l.values)) delete l.values[key];
            Object.assign(l.values, values);
          }
          l.choices = choices;
          l.shown ??= show(name, l.values);
          layers.set(name, l);
        }
      },
      take(f) { update = f; },
      song(now) { Object.assign(song, now); },
      tick(now, bands) {
        Object.assign(time, now.time);
        Object.assign(mouse, now.mouse);
        Object.assign(audio, now.audio, { bands });
        if (update) update();
        const all = changes;
        changes = [];
        return all.length ? all : undefined;
      },
    },
  });
})();
