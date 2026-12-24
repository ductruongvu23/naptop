((cfg) => {
  'use strict';

  if (!cfg.online) {
    for (const k of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel', 'WebTransport']) {
      try { delete window[k]; } catch {}
      try { Object.defineProperty(window, k, { value: undefined, configurable: false, writable: false }); } catch {}
    }
  }

  // It takes so many turns of drawing for one picture, when the page may use less of the graphics card.
  // Frames inside the page draw too, and they hear it only from the page around them.
  let turns = cfg.every;
  const slowDown = (n) => { turns = n; for (let i = 0; i < frames.length; i++) frames[i].postMessage({ naptop: n }, '*'); };
  if (window !== window.top) addEventListener('message', (e) => {
    if (e.source !== parent || !(e.data?.naptop >= 1)) return;
    e.stopImmediatePropagation();
    slowDown(e.data.naptop);
  });

  const nativeRaf = window.requestAnimationFrame.bind(window);
  const nativeTimer = window.setTimeout.bind(window);
  // Two turns of drawing say that the page is ready. Only this says that a picture of it has left the
  // browser, which can take longer when its graphics process has just started.
  let painted = false, onPaint = null;
  try {
    new PerformanceObserver(() => { painted = true; onPaint?.(); }).observe({ type: 'paint', buffered: true });
  } catch { painted = true; }
  if (cfg.fps > 0 && cfg.fps < 1000) {
    const every = 1000 / cfg.fps;
    let last = 0, next = 1, on = false, wait = new Map();
    const turn = (now) => {
      on = false;
      if (now - last < every * turns - 2) { on = true; return nativeRaf(turn); }
      last = now;
      const batch = wait;
      wait = new Map();
      for (const fn of batch.values()) { try { fn(now); } catch (e) { reportError(e); } }
    };
    window.requestAnimationFrame = (fn) => {
      wait.set(next, fn);
      if (!on) { on = true; nativeRaf(turn); }
      return next++;
    };
    window.cancelAnimationFrame = (id) => { wait.delete(id); };
  }

  const fixUrl = (v) =>
    typeof v === 'string' && /^file:\/\/\/+/i.test(v)
      ? 'https://files.naptop/' + v.replace(/^file:\/\/\/+/i, '').replace(/\\/g, '/')
      : v;
  const fixCss = (v) =>
    typeof v === 'string' && /file:\/\/\/+/i.test(v)
      ? v.replace(/file:\/\/\/+/gi, 'https://files.naptop/')
      : v;
  const patchProp = (proto, name, map) => {
    const d = proto && Object.getOwnPropertyDescriptor(proto, name);
    if (d && d.set) Object.defineProperty(proto, name, { ...d, set(v) { d.set.call(this, map(v)); } });
  };
  patchProp(HTMLImageElement.prototype, 'src', fixUrl);
  patchProp(HTMLMediaElement.prototype, 'src', fixUrl);
  patchProp(HTMLSourceElement.prototype, 'src', fixUrl);
  if (window.SVGAnimatedString) patchProp(SVGAnimatedString.prototype, 'baseVal', fixUrl);
  patchProp(CSSStyleDeclaration.prototype, 'background', fixCss);
  patchProp(CSSStyleDeclaration.prototype, 'backgroundImage', fixCss);
  patchProp(CSSStyleDeclaration.prototype, 'cssText', fixCss);
  const origSetProp = CSSStyleDeclaration.prototype.setProperty;
  CSSStyleDeclaration.prototype.setProperty = function (k, v, p) { return origSetProp.call(this, k, fixCss(v), p); };
  const origSetAttr = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (k, v) {
    const low = String(k).toLowerCase();
    if (low === 'src' || low === 'href' || low === 'xlink:href') v = fixUrl(v);
    else if (low === 'style') v = fixCss(v);
    return origSetAttr.call(this, k, v);
  };
  const origSetAttrNS = Element.prototype.setAttributeNS;
  Element.prototype.setAttributeNS = function (ns, k, v) {
    const low = String(k).toLowerCase();
    if (low === 'href' || low.endsWith(':href') || low === 'src') v = fixUrl(v);
    return origSetAttrNS.call(this, ns, k, v);
  };
  const origFetch = window.fetch.bind(window);
  window.fetch = (input, init) =>
    origFetch(typeof input === 'string' ? fixUrl(input) : input instanceof URL ? fixUrl(input.href) : input, init);
  const origXhrOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (m, u, ...rest) {
    return origXhrOpen.call(this, m, typeof u === 'string' ? fixUrl(u) : u instanceof URL ? fixUrl(u.href) : u, ...rest);
  };

  if (window !== window.top) return;

  if (cfg.clear) {
    addEventListener('DOMContentLoaded', () => {
      const s = document.createElement('style');
      s.textContent = 'html, body { background: transparent !important }';
      (document.head || document.documentElement).append(s);
    });
  }

  const wv = window.chrome && window.chrome.webview;
  const post = (m) => { if (wv) wv.postMessage(m); };
  const call = (fn, ...a) => { if (typeof fn === 'function') try { fn(...a); } catch (e) { reportError(e); } };
  // Many pages keep their things in the object that listens, so it has to be `this`.
  const ask = (o, name, ...a) => { if (typeof o?.[name] === 'function') try { o[name](...a); } catch (e) { reportError(e); } };

  let troubles = 0;
  const report = (file, line, text) => {
    if (troubles >= 5) return;
    troubles++;
    const base = String(file || '').split('/').pop().split('?')[0];
    const loc = base ? `${base}:${line || 0} ` : '';
    post({ t: 'trouble', m: (loc + String(text || '')).slice(0, 300) });
  };
  addEventListener('error', (e) => {
    const msg = e.message || ('load failed ' + ((e.target && (e.target.src || e.target.href)) || ''));
    report(e.filename, e.lineno, msg);
  }, true);
  addEventListener('unhandledrejection', (e) => {
    const r = e.reason;
    const m = r && r.stack && String(r.stack).match(/([^\s(/]+):(\d+):\d+/);
    report(m ? m[1] : '', m ? m[2] : 0, (r && r.message) || r);
  });
  const origErr = console.error;
  console.error = (...a) => {
    report('', 0, a.map((x) => (x && x.message) || String(x)).join(' '));
    origErr.apply(console, a);
  };

  const audioFn = [], mediaStatus = [], mediaProps = [], mediaPlay = [], mediaThumb = [];
  const folders = Object.assign({}, cfg.folders);
  let wantSound = false, wantSong = false, loaded = false, paused = false;
  let curProps = null, curPlay = null, curThumb = null, thumbSeq = 0, lastAudio = 0;

  const syncWants = () => {
    const sound = audioFn.length > 0 || typeof window.livelyAudioListener === 'function';
    const song = mediaStatus.length > 0 || mediaProps.length > 0 || mediaPlay.length > 0 ||
      mediaThumb.length > 0 || typeof window.livelyCurrentTrack === 'function';
    if (sound !== wantSound || song !== wantSong) {
      wantSound = sound; wantSong = song;
      post({ t: 'wants', sound, song });
    }
  };

  window.wallpaperMediaIntegration = { PLAYBACK_STOPPED: 0, PLAYBACK_PLAYING: 1, PLAYBACK_PAUSED: 2 };
  window.wallpaperRegisterAudioListener = (f) => { if (typeof f === 'function') { audioFn.push(f); syncWants(); } };
  window.wallpaperRegisterMediaStatusListener = (f) => { if (typeof f === 'function') { mediaStatus.push(f); syncWants(); call(f, { enabled: true }); } };
  window.wallpaperRegisterMediaPropertiesListener = (f) => { if (typeof f === 'function') { mediaProps.push(f); syncWants(); if (curProps) call(f, curProps); } };
  window.wallpaperRegisterMediaPlaybackListener = (f) => { if (typeof f === 'function') { mediaPlay.push(f); syncWants(); if (curPlay) call(f, curPlay); } };
  window.wallpaperRegisterMediaThumbnailListener = (f) => { if (typeof f === 'function') { mediaThumb.push(f); syncWants(); if (curThumb) call(f, curThumb); } };
  window.wallpaperRegisterMediaTimelineListener = () => {};
  window.wallpaperRequestRandomFileForProperty = (key, f) => {
    const list = folders[key] || [];
    call(f, key, list.length ? list[Math.floor(Math.random() * list.length)] : '');
  };

  const rgb = (c) => `rgb(${c[0]}, ${c[1]}, ${c[2]})`;
  const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
  const pickColors = (dataUrl, cb) => {
    const empty = { thumbnail: '', primaryColor: 'rgb(0, 0, 0)', secondaryColor: 'rgb(0, 0, 0)',
      tertiaryColor: 'rgb(0, 0, 0)', textColor: 'rgb(255, 255, 255)', highContrastColor: 'rgb(255, 255, 255)' };
    if (!dataUrl) return cb(empty);
    const seq = ++thumbSeq, img = new Image();
    img.onload = () => {
      if (seq !== thumbSeq) return;
      const c = document.createElement('canvas');
      c.width = c.height = 32;
      const ctx = c.getContext('2d');
      ctx.drawImage(img, 0, 0, 32, 32);
      const d = ctx.getImageData(0, 0, 32, 32).data, buckets = new Map();
      for (let i = 0; i < d.length; i += 4) {
        if (d[i + 3] < 128) continue;
        const k = ((d[i] >> 4) << 8) | ((d[i + 1] >> 4) << 4) | (d[i + 2] >> 4);
        const b = buckets.get(k) || [0, 0, 0, 0];
        b[0]++; b[1] += d[i]; b[2] += d[i + 1]; b[3] += d[i + 2];
        buckets.set(k, b);
      }
      const ranked = [...buckets.values()].sort((a, b) => b[0] - a[0])
        .map((b) => [Math.round(b[1] / b[0]), Math.round(b[2] / b[0]), Math.round(b[3] / b[0])]);
      const p = ranked[0] || [0, 0, 0];
      const s = ranked.find((x) => dist(x, p) >= 60) || ranked[1] || p;
      const t = ranked.find((x) => dist(x, p) >= 60 && dist(x, s) >= 60) || ranked[2] || s;
      const text = 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2] > 140 ? 'rgb(0, 0, 0)' : 'rgb(255, 255, 255)';
      cb({ thumbnail: dataUrl, primaryColor: rgb(p), secondaryColor: rgb(s),
        tertiaryColor: rgb(t), textColor: text, highContrastColor: text });
    };
    img.onerror = () => { if (seq === thumbSeq) cb(empty); };
    img.src = dataUrl;
  };

  if (wv) {
    wv.addEventListener('message', (ev) => {
      const m = ev.data;
      if (!m || typeof m !== 'object') return;
      if (m.t === 'sound') {
        const now = performance.now();
        if (now - lastAudio < 33) return;
        lastAudio = now;
        for (const f of audioFn) call(f, m.v);
        if (typeof window.livelyAudioListener === 'function') {
          // Lively's list is one row from low to high, not one for each side.
          const both = Array.from({ length: 65 }, (_, i) => (m.v[Math.min(i, 63)] + m.v[Math.min(i, 63) + 64]) / 2);
          const row = m.v.map((_, i) => (both[i >> 1] + both[(i + 1) >> 1]) / 2);
          ask(window, 'livelyAudioListener', row);
        }
      } else if (m.t === 'song') {
        const s = m.v;
        curProps = { title: s.title, artist: s.artist, subTitle: '', albumTitle: s.album, albumArtist: '', genres: '', contentType: 'music' };
        curPlay = { state: s.state };
        for (const f of mediaProps) call(f, curProps);
        for (const f of mediaPlay) call(f, curPlay);
        pickColors(s.cover ? `data:${s.mime};base64,${s.cover}` : '', (th) => { curThumb = th; for (const f of mediaThumb) call(f, th); });
        if (typeof window.livelyCurrentTrack === 'function') {
          const payload = s.state === 0 && !s.title ? null : JSON.stringify({ Title: s.title, Artist: s.artist,
            AlbumTitle: s.album, AlbumArtist: '', Subtitle: '', Genres: [], PlaybackType: s.state, Thumbnail: s.cover || null });
          ask(window, 'livelyCurrentTrack', payload);
        }
      } else if (m.t === 'set') {
        const wl = window.wallpaperPropertyListener;
        for (const [k, list] of Object.entries(m.folders || {})) {
          folders[k] = list;
          if (loaded) ask(wl, 'userDirectoryFilesAddedOrChanged', k, list);
        }
        if (m.we && Object.keys(m.we).length) {
          if (loaded) ask(wl, 'applyUserProperties', m.we);
          else Object.assign(cfg.we, m.we);
        }
        if (m.lively && Object.keys(m.lively).length) {
          if (loaded) { for (const [k, v] of Object.entries(m.lively)) ask(window, 'livelyPropertyListener', k, v); }
          else Object.assign(cfg.lively, m.lively);
        }
      } else if (m.t === 'every') {
        slowDown(m.v);
      } else if (m.t === 'pause') {
        paused = !!m.v;
        // The picture of the page's sleep lies above it. A little longer does no harm.
        if (!paused) nativeRaf(() => nativeRaf(() => nativeTimer(() => post({ t: 'awake' }), 80)));
        if (loaded) {
          ask(window.wallpaperPropertyListener, 'setPaused', paused);
          ask(window, 'livelyWallpaperPlaybackChanged', JSON.stringify({ IsPaused: paused }));
        }
      }
    });
  }

  addEventListener('load', () => {
    loaded = true;
    const wl = window.wallpaperPropertyListener;
    ask(wl, 'applyGeneralProperties', { fps: cfg.fps });
    ask(wl, 'applyUserProperties', cfg.we);
    for (const [k, list] of Object.entries(folders)) if (list.length) ask(wl, 'userDirectoryFilesAddedOrChanged', k, list);
    if (paused) ask(wl, 'setPaused', true);
    for (const [k, v] of Object.entries(cfg.lively)) ask(window, 'livelyPropertyListener', k, v);
    if (paused) ask(window, 'livelyWallpaperPlaybackChanged', JSON.stringify({ IsPaused: true }));
    syncWants();
    nativeRaf(() => nativeRaf(() => {
      let told = false;
      const tell = () => { if (!told) { told = true; post({ t: 'shown' }); } };
      if (painted) return tell();
      onPaint = tell;
      nativeTimer(tell, 1000); // An empty page never has a picture.
    }));
  });
})(__INIT__);
