/**
 * A night Earth that photos glow on, drawn with plain WebGL. The texture is
 * NASA's Black Marble (public domain), bundled with the app, so the globe
 * needs nothing from the internet.
 *
 * Glows and route dots are GL points: each carries the time it appeared, so a
 * replay is just the `time` prop sweeping forward. Points behind the globe are
 * hidden with a ray test in the vertex shader rather than a depth buffer, so
 * flight arcs lifted above the surface hide correctly too.
 */
import { useEffect, useRef } from "react";
import nightUrl from "../assets/night-earth.jpg";
import type { GlobeGlow, GlobeRoute } from "../types";

export interface GlobeFocus {
  lat: number;
  lon: number;
}

const FOV = (36 * Math.PI) / 180;
/** Camera distance at which the globe fills this share of the view's height. */
const fitFor = (fill: number) => Math.sqrt(1 + (1 / (Math.tan(FOV / 2) * fill)) ** 2);
const MIN_DIST = 1.3;
const DAY = 86400;
const rad = (d: number) => (d * Math.PI) / 180;
const reduceMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const GLOBE_VS = `
attribute vec3 aPos;
attribute vec2 aUv;
uniform mat4 uVP;
uniform mat4 uModel;
varying vec2 vUv;
varying vec3 vN;
void main() {
  vUv = aUv;
  vN = (uModel * vec4(aPos, 0.0)).xyz;
  gl_Position = uVP * uModel * vec4(aPos, 1.0);
}`;

const GLOBE_FS = `
precision mediump float;
uniform sampler2D uTex;
uniform float uReady;
varying vec2 vUv;
varying vec3 vN;
void main() {
  vec3 n = normalize(vN);
  float facing = max(n.z, 0.0);
  vec3 c = mix(vec3(0.03, 0.04, 0.09), texture2D(uTex, vUv).rgb * 1.2, uReady);
  // Darken towards the edge, then a thin blue rim of atmosphere.
  c *= 0.45 + 0.55 * smoothstep(0.0, 0.5, facing);
  c += vec3(0.22, 0.42, 0.95) * pow(1.0 - facing, 4.0) * 0.6;
  gl_FragColor = vec4(c, 1.0);
}`;

const DOT_VS = `
attribute vec3 aPos;
attribute float aSize;
attribute float aT;
attribute float aKind;
uniform mat4 uVP;
uniform mat4 uModel;
uniform float uDist;
uniform float uTime;
uniform float uPx;
uniform float uPop;
varying float vKind;
varying float vFresh;
void main() {
  vec4 wp = uModel * vec4(aPos, 1.0);
  // Hidden when the ray from the camera meets the unit sphere first.
  vec3 C = vec3(0.0, 0.0, uDist);
  vec3 D = wp.xyz - C;
  float a = dot(D, D);
  float b = 2.0 * dot(C, D);
  float c = dot(C, C) - 1.0;
  float disc = b * b - 4.0 * a * c;
  float hidden = 0.0;
  if (disc > 0.0) {
    float t = (-b - sqrt(disc)) / (2.0 * a);
    if (t > 0.0 && t < 0.996) hidden = 1.0;
  }
  float age = uTime - aT;
  float shown = step(0.0, age);
  vFresh = shown * exp(-max(age, 0.0) * uPop);
  vKind = aKind;
  gl_PointSize = aSize * uPx * (1.0 + 1.6 * vFresh) * shown * (1.0 - hidden);
  gl_Position = uVP * wp;
}`;

const DOT_FS = `
precision mediump float;
varying float vKind;
varying float vFresh;
void main() {
  float d = length(gl_PointCoord - 0.5) * 2.0;
  if (d > 1.0) discard;
  float core = 1.0 - d;
  vec3 warm = vec3(1.0, 0.72, 0.36);
  vec3 hot = vec3(1.0, 0.95, 0.82);
  float alpha;
  vec3 col;
  if (vKind < 0.5) {
    // A place: a soft halo around a bright core.
    alpha = pow(core, 2.2);
    col = mix(warm, hot, pow(core, 5.0));
  } else if (vKind < 1.5) {
    // A route dot: smaller and warmer.
    alpha = pow(core, 1.6) * 0.75;
    col = mix(vec3(1.0, 0.6, 0.25), hot, pow(core, 4.0));
  } else {
    // Home: cool white.
    alpha = pow(core, 1.8);
    col = mix(vec3(0.7, 0.82, 1.0), vec3(1.0), pow(core, 3.0));
  }
  col = mix(col, vec3(1.0), vFresh * 0.6);
  gl_FragColor = vec4(col, alpha);
}`;

function shader(gl: WebGLRenderingContext, type: number, src: string) {
  const s = gl.createShader(type)!;
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader");
  return s;
}

function program(gl: WebGLRenderingContext, vs: string, fs: string) {
  const p = gl.createProgram()!;
  gl.attachShader(p, shader(gl, gl.VERTEX_SHADER, vs));
  gl.attachShader(p, shader(gl, gl.FRAGMENT_SHADER, fs));
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) ?? "link");
  return p;
}

/** lat/lon → a point on the unit sphere, with lon 0 facing +z. */
function xyz(lat: number, lon: number, r = 1): [number, number, number] {
  const la = rad(lat);
  const lo = rad(lon);
  return [r * Math.cos(la) * Math.sin(lo), r * Math.sin(la), r * Math.cos(la) * Math.cos(lo)];
}

// Column-major 4×4 helpers, just what the globe needs.
type M4 = Float32Array;
function mul(a: M4, b: M4): M4 {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++)
    for (let r = 0; r < 4; r++) {
      let s = 0;
      for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k];
      o[c * 4 + r] = s;
    }
  return o;
}
function perspective(aspect: number, near: number, far: number, offsetX: number, offsetY: number): M4 {
  const f = 1 / Math.tan(FOV / 2);
  const o = new Float32Array(16);
  o[0] = f / aspect;
  o[5] = f;
  // Shift the picture in clip space: right by offsetX, up by offsetY.
  o[8] = -offsetX;
  o[9] = -offsetY;
  o[10] = (far + near) / (near - far);
  o[11] = -1;
  o[14] = (2 * far * near) / (near - far);
  return o;
}
function translateZ(z: number): M4 {
  const o = new Float32Array(16);
  o[0] = o[5] = o[10] = o[15] = 1;
  o[14] = z;
  return o;
}
/** Rotates the point at (lat, lon) to face the camera. */
function facing(lat: number, lon: number): M4 {
  const a = -rad(lon);
  const b = rad(lat);
  const ry = new Float32Array([Math.cos(a), 0, -Math.sin(a), 0, 0, 1, 0, 0, Math.sin(a), 0, Math.cos(a), 0, 0, 0, 0, 1]);
  const rx = new Float32Array([1, 0, 0, 0, 0, Math.cos(b), Math.sin(b), 0, 0, -Math.sin(b), Math.cos(b), 0, 0, 0, 0, 1]);
  return mul(rx, ry);
}

function sphereMesh(rows = 64, cols = 128) {
  const pos: number[] = [];
  const uv: number[] = [];
  for (let i = 0; i <= rows; i++) {
    const lat = 90 - (180 * i) / rows;
    for (let j = 0; j <= cols; j++) {
      const lon = -180 + (360 * j) / cols;
      pos.push(...xyz(lat, lon));
      uv.push(j / cols, i / rows);
    }
  }
  const idx: number[] = [];
  for (let i = 0; i < rows; i++)
    for (let j = 0; j < cols; j++) {
      const a = i * (cols + 1) + j;
      const b = a + cols + 1;
      idx.push(a, b, a + 1, b, b + 1, a + 1);
    }
  return { pos: new Float32Array(pos), uv: new Float32Array(uv), idx: new Uint16Array(idx) };
}

/** Points along the great circle from a to b, lifted into an arc for flights. */
function hop(a: [number, number], b: [number, number], flight: boolean) {
  const A = xyz(a[0], a[1]);
  const B = xyz(b[0], b[1]);
  const dot = Math.min(1, Math.max(-1, A[0] * B[0] + A[1] * B[1] + A[2] * B[2]));
  const ang = Math.acos(dot);
  const step = rad(flight ? 0.7 : 0.06);
  const n = Math.max(2, Math.ceil(ang / step));
  const out: { p: [number, number, number]; s: number }[] = [];
  for (let i = 0; i <= n; i++) {
    const s = i / n;
    let p: [number, number, number];
    if (ang < 1e-6) p = A;
    else {
      const k1 = Math.sin((1 - s) * ang) / Math.sin(ang);
      const k2 = Math.sin(s * ang) / Math.sin(ang);
      p = [k1 * A[0] + k2 * B[0], k1 * A[1] + k2 * B[1], k1 * A[2] + k2 * B[2]];
    }
    const lift = flight ? 1.004 + 0.14 * Math.sin(Math.PI * s) * Math.min(1, ang / rad(35)) : 1.004;
    out.push({ p: [p[0] * lift, p[1] * lift, p[2] * lift], s });
  }
  return out;
}

export default function NightGlobe({
  glows,
  routes,
  home,
  time,
  focus,
  offsetX,
  offsetY = 0,
  fill = 0.84,
  label,
  onFail,
}: {
  glows: GlobeGlow[];
  routes: GlobeRoute[];
  home: GlobeFocus | null;
  /** Unix seconds to show the world as of, or null for everything. */
  time: number | null;
  /** Where to turn towards during a replay. */
  focus: GlobeFocus | null;
  /** Shift the globe right by this share of half the width (room for the cards). */
  offsetX: number;
  /** Shift it up by this share of half the height. */
  offsetY?: number;
  /** How much of the view's height the globe fills before any zoom. */
  fill?: number;
  label: string;
  onFail: () => void;
}) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // Everything the render loop reads, kept out of React state.
  const st = useRef({
    lat: 20,
    lon: 0,
    dist: fitFor(0.84),
    fit: fitFor(0.84),
    zoomed: false,
    rPx: 200,
    /** Fling velocity in degrees per second. */
    vLat: 0,
    vLon: 0,
    auto: !reduceMotion(),
    dragging: false,
    time: null as number | null,
    t0: 0,
    focus: null as GlobeFocus | null,
    offsetX: 0,
    offsetY: 0,
    kick: () => {},
    setDots: (_g: GlobeGlow[], _r: GlobeRoute[], _h: GlobeFocus | null) => {},
  });
  const failRef = useRef(onFail);
  failRef.current = onFail;

  // Set up WebGL once.
  useEffect(() => {
    const canvas = canvasRef.current!;
    const wrap = wrapRef.current!;
    const gl = canvas.getContext("webgl", { antialias: true, alpha: true, premultipliedAlpha: false });
    if (!gl) {
      failRef.current();
      return;
    }
    let globeP: WebGLProgram, dotP: WebGLProgram;
    try {
      globeP = program(gl, GLOBE_VS, GLOBE_FS);
      dotP = program(gl, DOT_VS, DOT_FS);
    } catch (e) {
      console.error("globe shaders", e);
      failRef.current();
      return;
    }
    const s = st.current;

    const mesh = sphereMesh();
    const buf = (data: BufferSource, target: number = gl.ARRAY_BUFFER) => {
      const b = gl.createBuffer()!;
      gl.bindBuffer(target, b);
      gl.bufferData(target, data, gl.STATIC_DRAW);
      return b;
    };
    const posB = buf(mesh.pos);
    const uvB = buf(mesh.uv);
    const idxB = buf(mesh.idx, gl.ELEMENT_ARRAY_BUFFER);

    // A dark pixel until the night image has loaded.
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([8, 10, 22, 255]));
    let ready = 0;
    const img = new Image();
    img.onload = () => {
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, img);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      ready = 1;
      s.kick();
    };
    img.src = nightUrl;

    // Dots: places, route trails and home, rebuilt when the data changes.
    let dotB: WebGLBuffer | null = null;
    let dotCount = 0;
    s.setDots = (gs, rs, h) => {
      let t0 = Infinity;
      for (const g of gs) t0 = Math.min(t0, g.ts);
      for (const r of rs) for (const p of r.points) t0 = Math.min(t0, p[2]);
      s.t0 = Number.isFinite(t0) ? t0 : 0;
      const T = (ts: number) => (ts - s.t0) / DAY;
      const data: number[] = [];
      for (const r of rs)
        for (let i = 1; i < r.points.length; i++) {
          const a = r.points[i - 1];
          const b = r.points[i];
          for (const { p, s: f } of hop([a[0], a[1]], [b[0], b[1]], r.flights[i])) {
            data.push(...p, r.flights[i] ? 2.2 : 2.4, T(a[2] + (b[2] - a[2]) * f), 1);
          }
        }
      for (const g of gs) data.push(...xyz(g.lat, g.lon, 1.004), 5 + 3.2 * Math.log2(1 + g.n), T(g.ts), 0);
      if (h) data.push(...xyz(h.lat, h.lon, 1.004), 9, -1e6, 2);
      if (dotB) gl.deleteBuffer(dotB);
      dotB = buf(new Float32Array(data));
      dotCount = data.length / 6;
      s.kick();
    };

    let w = 0;
    let h = 0;
    let cssH = 1;
    const resize = () => {
      const r = wrap.getBoundingClientRect();
      cssH = Math.max(1, r.height);
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      w = Math.max(1, Math.round(r.width * dpr));
      h = Math.max(1, Math.round(r.height * dpr));
      canvas.width = w;
      canvas.height = h;
      s.kick();
    };
    const ro = new ResizeObserver(resize);
    ro.observe(wrap);

    const draw = () => {
      gl.viewport(0, 0, w, h);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      const aspect = w / h;
      const vp = mul(perspective(aspect, 0.05, 10, s.offsetX, s.offsetY), translateZ(-s.dist));
      const model = facing(s.lat, s.lon);

      // Screen size of the globe, for the CSS atmosphere behind the canvas.
      const rPx = cssH / 2 / Math.tan(FOV / 2) / Math.sqrt(s.dist * s.dist - 1);
      s.rPx = rPx;
      wrap.style.setProperty("--globe-r", `${rPx.toFixed(1)}px`);
      wrap.style.setProperty("--globe-x", `${(50 + s.offsetX * 50).toFixed(2)}%`);
      wrap.style.setProperty("--globe-y", `${(50 - s.offsetY * 50).toFixed(2)}%`);

      gl.enable(gl.DEPTH_TEST);
      gl.disable(gl.BLEND);
      gl.useProgram(globeP);
      gl.uniformMatrix4fv(gl.getUniformLocation(globeP, "uVP"), false, vp);
      gl.uniformMatrix4fv(gl.getUniformLocation(globeP, "uModel"), false, model);
      gl.uniform1f(gl.getUniformLocation(globeP, "uReady"), ready);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.uniform1i(gl.getUniformLocation(globeP, "uTex"), 0);
      const aPos = gl.getAttribLocation(globeP, "aPos");
      const aUv = gl.getAttribLocation(globeP, "aUv");
      gl.bindBuffer(gl.ARRAY_BUFFER, posB);
      gl.enableVertexAttribArray(aPos);
      gl.vertexAttribPointer(aPos, 3, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, uvB);
      gl.enableVertexAttribArray(aUv);
      gl.vertexAttribPointer(aUv, 2, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxB);
      gl.drawElements(gl.TRIANGLES, mesh.idx.length, gl.UNSIGNED_SHORT, 0);
      gl.disableVertexAttribArray(aUv);

      if (dotB && dotCount) {
        gl.disable(gl.DEPTH_TEST);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.SRC_ALPHA, gl.ONE);
        gl.useProgram(dotP);
        const u = (n: string) => gl.getUniformLocation(dotP, n);
        gl.uniformMatrix4fv(u("uVP"), false, vp);
        gl.uniformMatrix4fv(u("uModel"), false, model);
        gl.uniform1f(u("uDist"), s.dist);
        gl.uniform1f(u("uTime"), s.time === null ? 1e9 : (s.time - s.t0) / DAY);
        // Dots grow a little as the globe comes closer.
        gl.uniform1f(u("uPx"), Math.min(window.devicePixelRatio || 1, 2) * Math.pow(s.fit / s.dist, 0.6));
        // The flash on arrival lasts about a week of replay time; none otherwise.
        gl.uniform1f(u("uPop"), s.time === null || reduceMotion() ? 1e6 : 0.5);
        gl.bindBuffer(gl.ARRAY_BUFFER, dotB);
        const stride = 6 * 4;
        const at = (name: string, size: number, off: number) => {
          const l = gl.getAttribLocation(dotP, name);
          gl.enableVertexAttribArray(l);
          gl.vertexAttribPointer(l, size, gl.FLOAT, false, stride, off * 4);
          return l;
        };
        const ls = [at("aPos", 3, 0), at("aSize", 1, 3), at("aT", 1, 4), at("aKind", 1, 5)];
        gl.drawArrays(gl.POINTS, 0, dotCount);
        ls.forEach((l) => gl.disableVertexAttribArray(l));
      }
    };

    // Render only while something moves; otherwise draw once and rest.
    let raf = 0;
    let last = 0;
    let visible = true;
    let idleSince = performance.now();
    const moving = () =>
      s.dragging || Math.abs(s.vLat) + Math.abs(s.vLon) > 0.5 || (s.auto && visible) || s.focus !== null;
    const frame = (now: number) => {
      const dt = Math.min(0.05, (now - last) / 1000 || 0.016);
      last = now;
      if (!s.dragging) {
        s.lon += s.vLon * dt;
        s.lat = Math.max(-75, Math.min(75, s.lat + s.vLat * dt));
        s.vLon *= Math.pow(0.04, dt);
        s.vLat *= Math.pow(0.04, dt);
        if (s.focus) {
          // Ease towards the replay's current place, the short way round.
          const dLon = ((s.focus.lon - s.lon + 540) % 360) - 180;
          const k = 1 - Math.pow(0.12, dt);
          s.lon += dLon * k;
          s.lat += (Math.max(-60, Math.min(60, s.focus.lat)) - s.lat) * k;
        } else if (s.auto && now - idleSince > 2500) {
          s.lon += 4 * dt;
        }
      }
      draw();
      raf = moving() ? requestAnimationFrame(frame) : 0;
    };
    s.kick = () => {
      if (raf) return;
      last = performance.now();
      raf = requestAnimationFrame(frame);
    };

    // Drag to turn, pinch or scroll to zoom, arrows and +/− from the keyboard.
    const pointers = new Map<number, { x: number; y: number }>();
    let pinch = 0;
    let lastMove = 0;
    // A drag of one globe radius turns it about a radian.
    const degPerPx = () => 57.3 / Math.max(60, s.rPx);
    const down = (e: PointerEvent) => {
      try {
        canvas.setPointerCapture(e.pointerId);
      } catch {
        // A pointer the browser no longer tracks; dragging still works without capture.
      }
      pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
      s.dragging = true;
      s.auto = false;
      lastMove = performance.now();
      s.vLat = s.vLon = 0;
      if (pointers.size === 2) {
        const [a, b] = [...pointers.values()];
        pinch = Math.hypot(a.x - b.x, a.y - b.y);
      }
      s.kick();
    };
    const move = (e: PointerEvent) => {
      const p = pointers.get(e.pointerId);
      if (!p) return;
      const dx = e.clientX - p.x;
      const dy = e.clientY - p.y;
      p.x = e.clientX;
      p.y = e.clientY;
      if (pointers.size === 2) {
        const [a, b] = [...pointers.values()];
        const d = Math.hypot(a.x - b.x, a.y - b.y);
        if (pinch) s.dist = Math.max(MIN_DIST, Math.min(s.fit * 1.25, s.dist * (pinch / d)));
        s.zoomed = true;
        pinch = d;
        return;
      }
      const k = degPerPx();
      s.lon -= dx * k;
      s.lat = Math.max(-75, Math.min(75, s.lat + dy * k));
      // Velocity from time, not events, so a 120 Hz mouse flings like a 60 Hz one.
      const now = performance.now();
      const span = Math.max(8, now - lastMove) / 1000;
      lastMove = now;
      const cap = 360;
      s.vLon = 0.5 * s.vLon + 0.5 * Math.max(-cap, Math.min(cap, (-dx * k) / span));
      s.vLat = 0.5 * s.vLat + 0.5 * Math.max(-cap, Math.min(cap, (dy * k) / span));
    };
    const up = (e: PointerEvent) => {
      pointers.delete(e.pointerId);
      if (pointers.size < 2) pinch = 0;
      if (pointers.size === 0) {
        s.dragging = false;
        idleSince = performance.now();
        // Held still before letting go: no fling.
        if (reduceMotion() || performance.now() - lastMove > 80) s.vLat = s.vLon = 0;
      }
      s.kick();
    };
    // Only a pinch zooms (trackpads send it as a ctrl-wheel); a plain scroll
    // moves the page, which the globe sits at the top of.
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      s.dist = Math.max(MIN_DIST, Math.min(s.fit * 1.25, s.dist * Math.exp(e.deltaY * 0.0015)));
      s.zoomed = true;
      s.auto = false;
      s.kick();
    };
    const key = (e: KeyboardEvent) => {
      const step = 8;
      if (e.key === "ArrowLeft") s.lon -= step;
      else if (e.key === "ArrowRight") s.lon += step;
      else if (e.key === "ArrowUp") s.lat = Math.min(75, s.lat + step);
      else if (e.key === "ArrowDown") s.lat = Math.max(-75, s.lat - step);
      else if (e.key === "+" || e.key === "=") s.dist = Math.max(MIN_DIST, s.dist / 1.2);
      else if (e.key === "-") s.dist = Math.min(s.fit * 1.25, s.dist * 1.2);
      else return;
      if (e.key === "+" || e.key === "=" || e.key === "-") s.zoomed = true;
      e.preventDefault();
      s.auto = false;
      s.kick();
    };
    canvas.addEventListener("pointerdown", down);
    canvas.addEventListener("pointermove", move);
    canvas.addEventListener("pointerup", up);
    canvas.addEventListener("pointercancel", up);
    canvas.addEventListener("wheel", wheel, { passive: false });
    // WebKit reports trackpad pinches as gesture events, with a running scale.
    let gestureDist = 0;
    const gstart = (e: Event) => {
      e.preventDefault();
      gestureDist = s.dist;
    };
    const gchange = (e: Event) => {
      e.preventDefault();
      const scale = (e as Event & { scale?: number }).scale ?? 1;
      s.dist = Math.max(MIN_DIST, Math.min(s.fit * 1.25, gestureDist / scale));
      s.zoomed = true;
      s.auto = false;
      s.kick();
    };
    canvas.addEventListener("gesturestart", gstart);
    canvas.addEventListener("gesturechange", gchange);
    canvas.addEventListener("keydown", key);

    // Pause the spin while scrolled away or in a hidden window.
    const io = new IntersectionObserver(([e]) => {
      visible = e.isIntersecting && !document.hidden;
      if (visible) s.kick();
    });
    io.observe(wrap);
    const vis = () => {
      visible = !document.hidden;
      if (visible) s.kick();
    };
    document.addEventListener("visibilitychange", vis);
    const lost = (e: Event) => {
      e.preventDefault();
      failRef.current();
    };
    canvas.addEventListener("webglcontextlost", lost);

    resize();
    return () => {
      cancelAnimationFrame(raf);
      raf = 0;
      ro.disconnect();
      io.disconnect();
      document.removeEventListener("visibilitychange", vis);
      canvas.removeEventListener("pointerdown", down);
      canvas.removeEventListener("pointermove", move);
      canvas.removeEventListener("pointerup", up);
      canvas.removeEventListener("pointercancel", up);
      canvas.removeEventListener("wheel", wheel);
      canvas.removeEventListener("gesturestart", gstart);
      canvas.removeEventListener("gesturechange", gchange);
      canvas.removeEventListener("keydown", key);
      canvas.removeEventListener("webglcontextlost", lost);
      s.kick = () => {};
      s.setDots = () => {};
    };
  }, []);

  // New data: rebuild the dots and turn to face the photos.
  useEffect(() => {
    const s = st.current;
    s.setDots(glows, routes, home);
    const anchor = home ?? glows.reduce<GlobeFocus | null>((best, g) => best ?? { lat: g.lat, lon: g.lon }, null);
    if (anchor) {
      s.lat = Math.max(-50, Math.min(50, anchor.lat * 0.8));
      s.lon = anchor.lon;
    }
    s.kick();
  }, [glows, routes, home]);

  useEffect(() => {
    const s = st.current;
    s.time = time;
    s.focus = reduceMotion() ? null : focus;
    if (focus) s.auto = false;
    s.kick();
  }, [time, focus]);

  useEffect(() => {
    const s = st.current;
    s.offsetX = offsetX;
    s.offsetY = offsetY;
    s.fit = fitFor(fill);
    if (!s.zoomed) s.dist = s.fit;
    s.kick();
  }, [offsetX, offsetY, fill]);

  return (
    <div className="night-globe" ref={wrapRef}>
      <div className="night-globe-air" aria-hidden />
      <canvas
        ref={canvasRef}
        className="night-globe-canvas"
        tabIndex={0}
        role="application"
        aria-roledescription="globe"
        aria-label={`${label} Drag or use the arrow keys to turn it; pinch, or press plus or minus, to zoom.`}
      />
    </div>
  );
}
