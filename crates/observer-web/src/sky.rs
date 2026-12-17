//! The sky (Dec 16, Markus asked for 60 fps on his iPhone): every star, cluster shape and bond is
//! drawn on one canvas instead of hundreds of page elements. The page keeps an invisible button
//! per node for taps, keyboard and screen readers; the canvas only paints.

use std::cell::{Cell, RefCell};
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement, Path2d, WebGlBuffer, WebGlProgram, WebGlRenderingContext as GL, WebGlUniformLocation};

/// One shape to paint, in world units (scaled with the view when painted).
pub struct Op {
    pub path: Path2d,
    pub fill: Option<String>,
    pub stroke: Option<String>,
    pub width: f64,
    pub alpha: f64,
}

impl Op {
    pub fn new(d: &str, fill: Option<String>, stroke: Option<String>, width: f64, alpha: f64) -> Option<Op> {
        if d.is_empty() || alpha <= 0.001 {
            return None;
        }
        Path2d::new_with_path_string(d).ok().map(|path| Op { path, fill, stroke, width, alpha })
    }
}

/// The page's colours (style.css: --ink, --bg, --acc), light or dark.
#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub ink: [f64; 3],
    pub bg: [f64; 3],
    pub acc: [f64; 3],
}

pub fn hex(s: &str) -> [f64; 3] {
    let s = s.trim_start_matches('#');
    let v = |i: usize| u8::from_str_radix(s.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f64;
    [v(0), v(2), v(4)]
}

pub fn rgba(c: [f64; 3], a: f64) -> String {
    format!("rgba({:.0},{:.0},{:.0},{:.3})", c[0], c[1], c[2], a)
}

impl Theme {
    pub fn now() -> Theme {
        let dark = web_sys::window()
            .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .is_some_and(|m| m.matches());
        if dark {
            Theme { ink: hex("#ecebe7"), bg: hex("#18181a"), acc: hex("#8ea6ff") }
        } else {
            Theme { ink: hex("#23211d"), bg: hex("#fefefd"), acc: hex("#2350e6") }
        }
    }
    /// `c` at `p` (0..1) over the background, like color-mix(in srgb, c p%, var(--bg)).
    pub fn mix(&self, c: [f64; 3], p: f64) -> String {
        let m = |i: usize| c[i] * p + self.bg[i] * (1.0 - p);
        rgba([m(0), m(1), m(2)], 1.0)
    }
}

/// One star to paint, in screen px.
pub struct Star {
    pub x: f64,
    pub y: f64,
    /// Core radius.
    pub r: f64,
    /// 1, or less when an aspect is in focus and this node isn't in it.
    pub alpha: f64,
    /// Half-length of the Flare look's rays (0 = none).
    pub rays: f64,
    /// 0 none, 1 open, 2 pinned, 3 being moved.
    pub ring: u8,
    /// Only the ring shows (zoomed in, the node's icon stands for it).
    pub hidden: bool,
}

const VS: &str = r#"
attribute vec2 a_pos; attribute float a_r; attribute float a_alpha; attribute float a_rays; attribute float a_ring; attribute float a_size;
uniform vec2 u_screen; uniform float u_dpr;
varying float v_r; varying float v_alpha; varying float v_rays; varying float v_ring; varying float v_size;
void main() {
  vec2 c = a_pos / u_screen * 2.0 - 1.0;
  gl_Position = vec4(c.x, -c.y, 0.0, 1.0);
  gl_PointSize = a_size * u_dpr;
  v_r = a_r; v_alpha = a_alpha; v_rays = a_rays; v_ring = a_ring; v_size = a_size;
}"#;

// Everything in screen px. Ink: glow, then core, then rays; a ring goes over them.
const FS: &str = r#"
precision mediump float;
uniform vec3 u_ink; uniform vec3 u_acc; uniform vec3 u_bg; uniform float u_melt; uniform float u_flare;
varying float v_r; varying float v_alpha; varying float v_rays; varying float v_ring; varying float v_size;
float band(float d, float at, float w) { return clamp(w * 0.5 + 0.5 - abs(d - at), 0.0, 1.0); }
void main() {
  vec2 p = (gl_PointCoord - 0.5) * v_size;
  float d = length(p);
  float ink = 0.0;
  if (v_r > 0.0) {
    float g = v_r * mix(3.0, 2.4, u_flare) + 2.0 * (1.0 - u_melt);
    float t = d / g;
    float ga = t < 0.35 ? mix(0.3, 0.1, t / 0.35) : mix(0.1, 0.0, clamp((t - 0.35) / 0.65, 0.0, 1.0));
    ga *= mix(0.9, 0.55, u_flare);
    float core = clamp(v_r + 0.5 - d, 0.0, 1.0);
    float ray = 0.0;
    if (v_rays > 0.0) {
      float lx = clamp(1.0 - abs(p.y), 0.0, 1.0) * step(abs(p.x), v_rays);
      float ly = clamp(1.0 - abs(p.x), 0.0, 1.0) * step(abs(p.y), v_rays);
      ray = max(lx, ly) * 0.55;
    }
    ink = 1.0 - (1.0 - ga) * (1.0 - core) * (1.0 - ray);
  }
  vec3 rc = u_acc; float ra = 0.0;
  float R = abs(v_r);
  if (v_ring > 0.5 && v_ring < 1.5) { ra = band(d, R + 2.0, 4.0) * 0.35; }
  else if (v_ring > 1.5 && v_ring < 2.5) {
    float a1 = band(d, R + 1.25, 2.5); float a2 = band(d, R + 3.25, 1.5);
    rc = mix(u_bg, u_ink, a2 / max(a1 + a2, 0.001)); ra = max(a1, a2) * (1.0 - u_melt);
  }
  else if (v_ring > 2.5) { ra = band(d, R + 2.5, 5.0) * 0.4; }
  vec3 col = rc * ra + u_ink * ink * (1.0 - ra);
  float a = ra + ink * (1.0 - ra);
  gl_FragColor = vec4(col, a) * v_alpha;
}"#;

/// Stars on the graphics chip: one draw call for all of them (Dec 16, 60 fps on phones).
pub struct Gl {
    gl: GL,
    prog: WebGlProgram,
    buf: WebGlBuffer,
    u_screen: Option<WebGlUniformLocation>,
    u_dpr: Option<WebGlUniformLocation>,
    u_ink: Option<WebGlUniformLocation>,
    u_acc: Option<WebGlUniformLocation>,
    u_bg: Option<WebGlUniformLocation>,
    u_melt: Option<WebGlUniformLocation>,
    u_flare: Option<WebGlUniformLocation>,
}

impl Gl {
    fn new(canvas: &HtmlCanvasElement) -> Option<Gl> {
        let opts = js_sys::Object::new();
        for (k, v) in [("alpha", true), ("antialias", false), ("premultipliedAlpha", true), ("preserveDrawingBuffer", false)] {
            let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into());
        }
        let gl: GL = canvas.get_context_with_context_options("webgl", &opts).ok().flatten()?.dyn_into().ok()?;
        let sh = |kind: u32, src: &str| {
            let s = gl.create_shader(kind)?;
            gl.shader_source(&s, src);
            gl.compile_shader(&s);
            gl.get_shader_parameter(&s, GL::COMPILE_STATUS).as_bool().unwrap_or(false).then_some(s)
        };
        let (vs, fs) = (sh(GL::VERTEX_SHADER, VS)?, sh(GL::FRAGMENT_SHADER, FS)?);
        let prog = gl.create_program()?;
        gl.attach_shader(&prog, &vs);
        gl.attach_shader(&prog, &fs);
        gl.link_program(&prog);
        if !gl.get_program_parameter(&prog, GL::LINK_STATUS).as_bool().unwrap_or(false) {
            return None;
        }
        gl.use_program(Some(&prog));
        let buf = gl.create_buffer()?;
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&buf));
        let stride = 7 * 4;
        for (name, size, off) in [("a_pos", 2, 0), ("a_r", 1, 2), ("a_alpha", 1, 3), ("a_rays", 1, 4), ("a_ring", 1, 5), ("a_size", 1, 6)] {
            let loc = gl.get_attrib_location(&prog, name);
            if loc >= 0 {
                gl.enable_vertex_attrib_array(loc as u32);
                gl.vertex_attrib_pointer_with_i32(loc as u32, size, GL::FLOAT, false, stride, off * 4);
            }
        }
        gl.enable(GL::BLEND);
        gl.blend_func(GL::ONE, GL::ONE_MINUS_SRC_ALPHA);
        let u = |n: &str| gl.get_uniform_location(&prog, n);
        Some(Gl {
            u_screen: u("u_screen"),
            u_dpr: u("u_dpr"),
            u_ink: u("u_ink"),
            u_acc: u("u_acc"),
            u_bg: u("u_bg"),
            u_melt: u("u_melt"),
            u_flare: u("u_flare"),
            gl,
            prog,
            buf,
        })
    }
}

pub struct Sky {
    pub canvas: HtmlCanvasElement,
    /// Drawing stars with the graphics chip (WebGL), or else with the plain 2D canvas.
    gl: Option<Gl>,
    ctx: Option<CanvasRenderingContext2d>,
    /// Cluster shapes, bonds and centre dots: rebuilt only when they change (draw_groups).
    pub ops: RefCell<Vec<Op>>,
    pub queued: Cell<bool>,
    size: Cell<(f64, f64, f64)>,
    theme: Cell<Option<Theme>>,
    glow: RefCell<Option<(HtmlCanvasElement, [f64; 3])>>,
    /// The shapes, painted once into their own canvas and stamped each frame (they change only
    /// every few frames, and a pan just slides them). Bumped when the shapes change.
    pub ops_gen: Cell<u64>,
    pub layer: HtmlCanvasElement,
    layer_ctx: CanvasRenderingContext2d,
    /// (gen, zoom, x, y, margin, ratio) the layer was painted for.
    layer_for: Cell<Option<(u64, f64, f64, f64, f64, f64)>>,
}

impl Sky {
    /// A canvas filling the screen, put just before `before` (the world), so it sits under the
    /// page's buttons and above the background.
    pub fn new(before: &Element) -> Sky {
        let doc = web_sys::window().unwrap().document().unwrap();
        let canvas: HtmlCanvasElement = doc.create_element("canvas").unwrap().unchecked_into();
        canvas.set_id("sky");
        let _ = canvas.set_attribute("aria-hidden", "true");
        let _ = before.before_with_node_1(&canvas);
        // ?sky=2d forces the plain canvas (for comparing).
        let force_2d = web_sys::window().and_then(|w| w.location().search().ok()).is_some_and(|q| q.contains("sky=2d"));
        let gl = if force_2d { None } else { Gl::new(&canvas) };
        let ctx: Option<CanvasRenderingContext2d> =
            if gl.is_some() { None } else { canvas.get_context("2d").ok().flatten().map(|c| c.unchecked_into()) };
        let layer: HtmlCanvasElement = doc.create_element("canvas").unwrap().unchecked_into();
        layer.set_id("sky-shapes");
        let _ = layer.set_attribute("aria-hidden", "true");
        let _ = canvas.before_with_node_1(&layer);
        let layer_ctx: CanvasRenderingContext2d = layer.get_context("2d").ok().flatten().unwrap().unchecked_into();
        Sky {
            canvas,
            gl,
            ctx,
            ops: RefCell::new(Vec::new()),
            queued: Cell::new(false),
            size: Cell::new((0.0, 0.0, 0.0)),
            theme: Cell::new(None),
            glow: RefCell::new(None),
            ops_gen: Cell::new(0),
            layer,
            layer_ctx,
            layer_for: Cell::new(None),
        }
    }

    /// New shapes to paint.
    pub fn set_ops(&self, ops: Vec<Op>) {
        *self.ops.borrow_mut() = ops;
        self.ops_gen.set(self.ops_gen.get() + 1);
    }

    /// Shows the shapes for this view on their own canvas (under the stars). They are painted again
    /// only if they changed, the zoom changed, or a pan went past the spare edge around the screen;
    /// otherwise a pan just slides the canvas (the browser does that without painting).
    pub fn paint_shapes(&self, k: f64, vx: f64, vy: f64, w: f64, h: f64, dpr: f64, alpha: f64) {
        let st = self.layer.style();
        if self.ops.borrow().is_empty() {
            if self.layer_for.get().is_some() {
                self.layer_for.set(None);
                let _ = st.set_property("display", "none");
            }
            return;
        }
        let a = format!("{alpha}");
        if st.get_property_value("opacity").ok().as_deref() != Some(a.as_str()) {
            let _ = st.set_property("opacity", &a);
        }
        let gen = self.ops_gen.get();
        let m = 96.0;
        let fresh = self.layer_for.get().filter(|&(g, lk, lx, ly, lm, r)| {
            g == gen && lk == k && (vx - lx).abs() <= lm && (vy - ly).abs() <= lm && r == dpr
        });
        let (lx, ly) = match fresh {
            Some((_, _, lx, ly, _, _)) => (lx, ly),
            None => {
                let r = dpr;
                let (lw, lh) = (((w + 2.0 * m) * r).round() as u32, ((h + 2.0 * m) * r).round() as u32);
                if self.layer.width() != lw || self.layer.height() != lh {
                    self.layer.set_width(lw);
                    self.layer.set_height(lh);
                    let _ = st.set_property("width", &format!("{}px", w + 2.0 * m));
                    let _ = st.set_property("height", &format!("{}px", h + 2.0 * m));
                    let _ = st.set_property("left", &format!("{}px", -m));
                    let _ = st.set_property("top", &format!("{}px", -m));
                }
                if self.layer_for.get().is_none() {
                    let _ = st.set_property("display", "block");
                }
                let c = &self.layer_ctx;
                let _ = c.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
                c.clear_rect(0.0, 0.0, lw as f64, lh as f64);
                let _ = c.set_transform(r * k, 0.0, 0.0, r * k, r * (vx + m), r * (vy + m));
                c.set_line_join("round");
                c.set_line_cap("round");
                for op in self.ops.borrow().iter() {
                    c.set_global_alpha(op.alpha);
                    if let Some(f) = &op.fill {
                        c.set_fill_style_str(f);
                        c.fill_with_path_2d(&op.path);
                    }
                    if let Some(s) = &op.stroke {
                        c.set_stroke_style_str(s);
                        c.set_line_width(op.width);
                        c.stroke_with_path(&op.path);
                    }
                }
                self.layer_for.set(Some((gen, k, vx, vy, m, r)));
                (vx, vy)
            }
        };
        let _ = st.set_property("transform", &format!("translate({}px,{}px)", vx - lx, vy - ly));
    }

    /// Paints every star (and the rings of the open, pinned or moving node).
    pub fn draw_stars(&self, stars: &[Star], w: f64, h: f64, dpr: f64, melt: f64, flare: bool) {
        let th = self.theme();
        if let Some(g) = &self.gl {
            let gl = &g.gl;
            gl.viewport(0, 0, self.canvas.width() as i32, self.canvas.height() as i32);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(GL::COLOR_BUFFER_BIT);
            if stars.is_empty() {
                return;
            }
            let mut data: Vec<f32> = Vec::with_capacity(stars.len() * 7);
            for s in stars {
                let glow = s.r * if flare { 2.4 } else { 3.0 } + 2.0 * (1.0 - melt);
                let size = 2.0 * glow.max(s.rays).max(if s.ring > 0 { s.r + 6.0 } else { 0.0 }) + 2.0;
                let r = if s.hidden { -s.r } else { s.r };
                data.extend_from_slice(&[s.x as f32, s.y as f32, r as f32, s.alpha as f32, s.rays as f32, s.ring as f32, size as f32]);
            }
            gl.use_program(Some(&g.prog));
            gl.bind_buffer(GL::ARRAY_BUFFER, Some(&g.buf));
            // Safe: the view lives only for this call and nothing allocates in between.
            unsafe {
                let view = js_sys::Float32Array::view(&data);
                gl.buffer_data_with_array_buffer_view(GL::ARRAY_BUFFER, &view, GL::DYNAMIC_DRAW);
            }
            let c = |v: [f64; 3]| [(v[0] / 255.0) as f32, (v[1] / 255.0) as f32, (v[2] / 255.0) as f32];
            gl.uniform2f(g.u_screen.as_ref(), w as f32, h as f32);
            gl.uniform1f(g.u_dpr.as_ref(), dpr as f32);
            gl.uniform3fv_with_f32_array(g.u_ink.as_ref(), &c(th.ink));
            gl.uniform3fv_with_f32_array(g.u_acc.as_ref(), &c(th.acc));
            gl.uniform3fv_with_f32_array(g.u_bg.as_ref(), &c(th.bg));
            gl.uniform1f(g.u_melt.as_ref(), melt as f32);
            gl.uniform1f(g.u_flare.as_ref(), if flare { 1.0 } else { 0.0 });
            gl.draw_arrays(GL::POINTS, 0, stars.len() as i32);
            return;
        }
        let Some(ctx) = &self.ctx else { return };
        let _ = ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        ctx.clear_rect(0.0, 0.0, w * dpr, h * dpr);
        let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
        let glow = self.glow(th.ink);
        let ink = rgba(th.ink, 1.0);
        for dim in [false, true] {
            let list: Vec<&Star> = stars.iter().filter(|s| !s.hidden && (s.alpha < 1.0) == dim).collect();
            if list.is_empty() {
                continue;
            }
            let a = list[0].alpha;
            ctx.set_global_alpha(a * if flare { 0.55 } else { 0.9 });
            for s in &list {
                let g = s.r * if flare { 2.4 } else { 3.0 } + 2.0 * (1.0 - melt);
                let _ = ctx.draw_image_with_html_canvas_element_and_dw_and_dh(&glow, s.x - g, s.y - g, 2.0 * g, 2.0 * g);
            }
            ctx.set_global_alpha(a);
            ctx.set_fill_style_str(&ink);
            ctx.begin_path();
            for s in &list {
                ctx.move_to(s.x + s.r, s.y);
                let _ = ctx.arc(s.x, s.y, s.r, 0.0, std::f64::consts::TAU);
            }
            ctx.fill();
            if list.iter().any(|s| s.rays > 0.0) {
                ctx.set_global_alpha(a * 0.55);
                ctx.set_stroke_style_str(&ink);
                ctx.set_line_width(1.0);
                ctx.begin_path();
                for s in list.iter().filter(|s| s.rays > 0.0) {
                    ctx.move_to(s.x - s.rays, s.y);
                    ctx.line_to(s.x + s.rays, s.y);
                    ctx.move_to(s.x, s.y - s.rays);
                    ctx.line_to(s.x, s.y + s.rays);
                }
                ctx.stroke();
            }
        }
        ctx.set_global_alpha(1.0);
        for s in stars.iter().filter(|s| s.ring > 0) {
            let ring = |colour: String, rad: f64, width: f64| {
                ctx.set_stroke_style_str(&colour);
                ctx.set_line_width(width);
                ctx.begin_path();
                let _ = ctx.arc(s.x, s.y, rad, 0.0, std::f64::consts::TAU);
                ctx.stroke();
            };
            match s.ring {
                1 => ring(rgba(th.acc, 0.35), s.r + 2.0, 4.0),
                2 => {
                    ctx.set_global_alpha(1.0 - melt);
                    ring(rgba(th.bg, 1.0), s.r + 1.25, 2.5);
                    ring(rgba(th.ink, 1.0), s.r + 3.25, 1.5);
                    ctx.set_global_alpha(1.0);
                }
                _ => ring(rgba(th.acc, 0.4), s.r + 2.5, 5.0),
            }
        }
    }

    pub fn theme(&self) -> Theme {
        if let Some(t) = self.theme.get() {
            return t;
        }
        let t = Theme::now();
        self.theme.set(Some(t));
        t
    }

    /// The theme changed (light/dark): colours are read again.
    pub fn retheme(&self) {
        self.theme.set(None);
    }

    /// Matches the canvas to the screen. Returns (width, height, pixel ratio), in CSS px.
    pub fn fit(&self) -> (f64, f64, f64) {
        let w = web_sys::window().unwrap();
        let (cw, ch) = (w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0), w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0));
        // Sharp on phones, but no more than 2x: 3x triples the pixels for no visible gain on dots.
        let dpr = w.device_pixel_ratio().clamp(1.0, 2.0);
        if self.size.get() != (cw, ch, dpr) {
            self.size.set((cw, ch, dpr));
            self.canvas.set_width((cw * dpr).round() as u32);
            self.canvas.set_height((ch * dpr).round() as u32);
            let s = self.canvas.style();
            let _ = s.set_property("width", &format!("{cw}px"));
            let _ = s.set_property("height", &format!("{ch}px"));
        }
        (cw, ch, dpr)
    }

    /// A soft round glow (a star's halo), drawn once and then stamped under each star.
    pub fn glow(&self, ink: [f64; 3]) -> HtmlCanvasElement {
        if let Some((c, i)) = self.glow.borrow().as_ref() {
            if *i == ink {
                return c.clone();
            }
        }
        let doc = web_sys::window().unwrap().document().unwrap();
        let c: HtmlCanvasElement = doc.create_element("canvas").unwrap().unchecked_into();
        let n = 64u32;
        c.set_width(n);
        c.set_height(n);
        let g: CanvasRenderingContext2d = c.get_context("2d").ok().flatten().unwrap().unchecked_into();
        let h = n as f64 / 2.0;
        if let Ok(grad) = g.create_radial_gradient(h, h, 0.0, h, h, h) {
            let _ = grad.add_color_stop(0.0, &rgba(ink, 0.3));
            let _ = grad.add_color_stop(0.35, &rgba(ink, 0.1));
            let _ = grad.add_color_stop(1.0, &rgba(ink, 0.0));
            g.set_fill_style_canvas_gradient(&grad);
            g.fill_rect(0.0, 0.0, n as f64, n as f64);
        }
        *self.glow.borrow_mut() = Some((c.clone(), ink));
        c
    }
}
