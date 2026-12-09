use skia_safe::{
    AlphaType, Canvas, ClipOp, Color, ColorType, Font, FontMgr, FontStyle, ImageInfo, MaskFilter, Paint, PaintStyle, Point, RRect, Rect, Surface, Typeface,
};
use skia_safe::font_style::{Slant, Weight, Width};
use skia_safe::BlurStyle;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, CStr};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::window::{CursorIcon, Window, WindowId};

const EVENT_SIZE: usize = 32;

const EV_RESIZE: u32 = 1;
const EV_CLOSE: u32 = 2;
const EV_MOVE: u32 = 3;
const EV_DOWN: u32 = 4;
const EV_UP: u32 = 5;
const EV_WHEEL: u32 = 6;
const EV_KEY_DOWN: u32 = 7;
const EV_KEY_UP: u32 = 8;
const EV_TEXT: u32 = 9;
const EV_REDRAW: u32 = 10;
const EV_FOCUS: u32 = 11;
const EV_LEAVE: u32 = 12;

struct Event {
    rec: [u8; EVENT_SIZE],
    text: String,
}

fn event(kind: u32, win: u32, a: f32, b: f32, c: f32, d: f32, ext: u32, text: String) -> Event {
    let mut rec = [0u8; EVENT_SIZE];
    rec[0..4].copy_from_slice(&kind.to_le_bytes());
    rec[4..8].copy_from_slice(&win.to_le_bytes());
    rec[8..12].copy_from_slice(&a.to_le_bytes());
    rec[12..16].copy_from_slice(&b.to_le_bytes());
    rec[16..20].copy_from_slice(&c.to_le_bytes());
    rec[20..24].copy_from_slice(&d.to_le_bytes());
    rec[24..28].copy_from_slice(&ext.to_le_bytes());
    Event { rec, text }
}

struct Win {
    id: u32,
    window: Arc<Window>,
    present: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    _ctx: softbuffer::Context<Arc<Window>>,
    surf: Option<(Surface, u32, u32)>,
    pixels: Vec<u8>,
    cursor: (f32, f32),
}

struct Request {
    id: u32,
    width: f64,
    height: f64,
    title: String,
}

struct App {
    wins: HashMap<WindowId, Win>,
    ids: HashMap<u32, WindowId>,
    pending: Vec<Request>,
    events: VecDeque<Event>,
    mods: ModifiersState,
    current_text: String,
    fonts: Fonts,
}

struct Fonts {
    family: String,
    faces: HashMap<u32, Typeface>,
}

impl Fonts {
    fn font(&mut self, size: f32, weight: u32) -> Font {
        let family = self.family.clone();
        let tf = self
            .faces
            .entry(weight)
            .or_insert_with(|| {
                let mgr = FontMgr::default();
                let style = FontStyle::new(Weight::from(weight as i32), Width::NORMAL, Slant::Upright);
                mgr.match_family_style(&family, style)
                    .or_else(|| mgr.match_family_style("sans-serif", style))
                    .or_else(|| mgr.legacy_make_typeface(None, style))
                    .expect("no system typeface available")
            })
            .clone();
        let mut f = Font::from_typeface(tf, size);
        f.set_subpixel(true);
        f.set_edging(skia_safe::font::Edging::SubpixelAntiAlias);
        f
    }
}

fn default_family() -> String {
    if cfg!(windows) {
        "Segoe UI".into()
    } else if cfg!(target_os = "macos") {
        "Helvetica Neue".into()
    } else {
        "sans-serif".into()
    }
}

fn create_window(el: &ActiveEventLoop, req: &Request) -> Option<Win> {
    let window = Arc::new(
        el.create_window(Window::default_attributes().with_title(req.title.clone()).with_inner_size(LogicalSize::new(req.width, req.height)))
            .ok()?,
    );
    let ctx = softbuffer::Context::new(window.clone()).ok()?;
    let present = softbuffer::Surface::new(&ctx, window.clone()).ok()?;
    Some(Win { id: req.id, window, present, _ctx: ctx, surf: None, pixels: Vec::new(), cursor: (0.0, 0.0) })
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.flush(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.flush(el);
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, wid: WindowId, ev: WindowEvent) {
        let mods = self.mods;
        let bits = (mods.shift_key() as u32) | ((mods.control_key() as u32) << 1) | ((mods.alt_key() as u32) << 2) | ((mods.super_key() as u32) << 3);
        if let WindowEvent::ModifiersChanged(m) = &ev {
            self.mods = m.state();
            return;
        }
        let Some(w) = self.wins.get_mut(&wid) else { return };
        let id = w.id;
        let scale = w.window.scale_factor() as f32;
        match ev {
            WindowEvent::CloseRequested => self.events.push_back(event(EV_CLOSE, id, 0.0, 0.0, 0.0, 0.0, 0, String::new())),
            WindowEvent::Resized(s) => {
                self.events.push_back(event(EV_RESIZE, id, s.width as f32 / scale, s.height as f32 / scale, scale, 0.0, 0, String::new()));
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let s = w.window.inner_size();
                self.events.push_back(event(EV_RESIZE, id, s.width as f32 / scale_factor as f32, s.height as f32 / scale_factor as f32, scale_factor as f32, 0.0, 0, String::new()));
            }
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
                w.cursor = (x as f32 / scale, y as f32 / scale);
                self.events.push_back(event(EV_MOVE, id, w.cursor.0, w.cursor.1, 0.0, bits as f32, 0, String::new()));
            }
            WindowEvent::CursorLeft { .. } => self.events.push_back(event(EV_LEAVE, id, 0.0, 0.0, 0.0, 0.0, 0, String::new())),
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    MouseButton::Right => 2,
                    MouseButton::Back => 3,
                    MouseButton::Forward => 4,
                    MouseButton::Other(n) => 5 + n as u32,
                };
                let kind = if state == ElementState::Pressed { EV_DOWN } else { EV_UP };
                self.events.push_back(event(kind, id, w.cursor.0, w.cursor.1, b as f32, bits as f32, 0, String::new()));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 48.0, y * 48.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
                };
                self.events.push_back(event(EV_WHEEL, id, w.cursor.0, w.cursor.1, dx, dy, 0, String::new()));
            }
            WindowEvent::KeyboardInput { event: k, .. } => {
                let name = match &k.logical_key {
                    Key::Named(n) => named_key(n),
                    Key::Character(s) => s.to_string(),
                    _ => "Unidentified".to_string(),
                };
                let down = k.state == ElementState::Pressed;
                self.events.push_back(event(if down { EV_KEY_DOWN } else { EV_KEY_UP }, id, 0.0, 0.0, k.repeat as u32 as f32, bits as f32, 0, name));
                if down {
                    if let Some(t) = &k.text {
                        if !t.chars().any(|c| c.is_control()) && !mods.control_key() && !mods.super_key() {
                            self.events.push_back(event(EV_TEXT, id, 0.0, 0.0, 0.0, bits as f32, 0, t.to_string()));
                        }
                    }
                }
            }
            WindowEvent::Focused(f) => self.events.push_back(event(EV_FOCUS, id, f as u32 as f32, 0.0, 0.0, 0.0, 0, String::new())),
            WindowEvent::RedrawRequested => self.events.push_back(event(EV_REDRAW, id, 0.0, 0.0, 0.0, 0.0, 0, String::new())),
            _ => {}
        }
    }
}

fn named_key(n: &NamedKey) -> String {
    match n {
        NamedKey::Enter => "Enter".into(),
        NamedKey::Tab => "Tab".into(),
        NamedKey::Space => " ".into(),
        NamedKey::Backspace => "Backspace".into(),
        NamedKey::Delete => "Delete".into(),
        NamedKey::Escape => "Escape".into(),
        NamedKey::ArrowLeft => "ArrowLeft".into(),
        NamedKey::ArrowRight => "ArrowRight".into(),
        NamedKey::ArrowUp => "ArrowUp".into(),
        NamedKey::ArrowDown => "ArrowDown".into(),
        NamedKey::Home => "Home".into(),
        NamedKey::End => "End".into(),
        NamedKey::PageUp => "PageUp".into(),
        NamedKey::PageDown => "PageDown".into(),
        NamedKey::Shift => "Shift".into(),
        NamedKey::Control => "Control".into(),
        NamedKey::Alt => "Alt".into(),
        NamedKey::Super => "Meta".into(),
        other => format!("{other:?}"),
    }
}

impl App {
    fn flush(&mut self, el: &ActiveEventLoop) {
        for req in std::mem::take(&mut self.pending) {
            if let Some(w) = create_window(el, &req) {
                let wid = w.window.id();
                let s = w.window.inner_size();
                let scale = w.window.scale_factor() as f32;
                self.events.push_back(event(EV_RESIZE, w.id, s.width as f32 / scale, s.height as f32 / scale, scale, 0.0, 0, String::new()));
                self.ids.insert(w.id, wid);
                self.wins.insert(wid, w);
            }
        }
    }
}

struct Backend {
    event_loop: EventLoop<()>,
    app: App,
    next: u32,
    gpu: Option<gpu::Gpu>,
}

thread_local! {
    static BACKEND: RefCell<Option<std::mem::ManuallyDrop<Backend>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Backend) -> R) -> Option<R> {
    BACKEND.try_with(|b| b.borrow_mut().as_mut().map(|m| f(&mut **m))).ok().flatten()
}

fn ensure() -> bool {
    BACKEND.try_with(|b| {
        let mut b = b.borrow_mut();
        if b.is_some() {
            return true;
        }
        let mut builder = EventLoop::builder();
        #[cfg(windows)]
        {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_any_thread(true);
        }
        let Ok(el) = builder.build() else { return false };
        el.set_control_flow(ControlFlow::Poll);
        *b = Some(std::mem::ManuallyDrop::new(Backend {
            event_loop: el,
            app: App { wins: HashMap::new(), ids: HashMap::new(), pending: Vec::new(), events: VecDeque::new(), mods: ModifiersState::empty(), current_text: String::new(), fonts: Fonts { family: default_family(), faces: HashMap::new() } },
            next: 1,
            gpu: gpu::Gpu::new(),
        }));
        true
    })
    .unwrap_or(false)
}

fn pump(timeout_ms: i32) -> i32 {
    with(|b| {
        let t = if timeout_ms < 0 { None } else { Some(Duration::from_millis(timeout_ms as u64)) };
        match b.event_loop.pump_app_events(t, &mut b.app) {
            PumpStatus::Continue => 1,
            PumpStatus::Exit(_) => 0,
        }
    })
    .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn ov_ui_open(width: f64, height: f64, title: *const c_char) -> u32 {
    if !ensure() {
        return 0;
    }
    let title = if title.is_null() { "Overture".to_string() } else { unsafe { CStr::from_ptr(title) }.to_string_lossy().into_owned() };
    let id = with(|b| {
        let id = b.next;
        b.next += 1;
        b.app.pending.push(Request { id, width, height, title });
        id
    })
    .unwrap_or(0);
    for _ in 0..200 {
        pump(0);
        if with(|b| b.app.ids.contains_key(&id)).unwrap_or(false) {
            return id;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    0
}

#[no_mangle]
pub extern "C" fn ov_ui_pump(timeout_ms: i32) -> i32 {
    if with(|_| ()).is_none() {
        return 0;
    }
    pump(timeout_ms)
}

#[no_mangle]
pub extern "C" fn ov_ui_poll(buf: *mut u8, cap: usize) -> usize {
    with(|b| match b.app.events.pop_front() {
        Some(e) if cap >= EVENT_SIZE => {
            unsafe { std::ptr::copy_nonoverlapping(e.rec.as_ptr(), buf, EVENT_SIZE) };
            b.app.current_text = e.text;
            EVENT_SIZE
        }
        Some(e) => {
            b.app.events.push_front(e);
            0
        }
        None => 0,
    })
    .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn ov_ui_event_text(buf: *mut u8, cap: usize) -> usize {
    with(|b| {
        let t = b.app.current_text.as_bytes();
        let n = t.len().min(cap);
        unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), buf, n) };
        n
    })
    .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn ov_ui_close(win: u32) {
    with(|b| {
        if let Some(wid) = b.app.ids.remove(&win) {
            b.app.wins.remove(&wid);
        }
    });
    pump(0);
}

#[no_mangle]
pub extern "C" fn ov_ui_request_redraw(win: u32) {
    with(|b| {
        if let Some(w) = b.app.ids.get(&win).and_then(|w| b.app.wins.get(w)) {
            w.window.request_redraw();
        }
    });
}

#[no_mangle]
pub extern "C" fn ov_ui_set_title(win: u32, title: *const c_char) {
    let t = unsafe { CStr::from_ptr(title) }.to_string_lossy().into_owned();
    with(|b| {
        if let Some(w) = b.app.ids.get(&win).and_then(|w| b.app.wins.get(w)) {
            w.window.set_title(&t);
        }
    });
}

#[no_mangle]
pub extern "C" fn ov_ui_set_cursor(win: u32, kind: u32) {
    let icon = match kind {
        1 => CursorIcon::Pointer,
        2 => CursorIcon::Text,
        3 => CursorIcon::Grab,
        4 => CursorIcon::EwResize,
        5 => CursorIcon::NsResize,
        6 => CursorIcon::NotAllowed,
        7 => CursorIcon::Wait,
        _ => CursorIcon::Default,
    };
    with(|b| {
        if let Some(w) = b.app.ids.get(&win).and_then(|w| b.app.wins.get(w)) {
            w.window.set_cursor(icon);
        }
    });
}

#[no_mangle]
pub extern "C" fn ov_ui_scale(win: u32) -> f64 {
    with(|b| b.app.ids.get(&win).and_then(|w| b.app.wins.get(w)).map(|w| w.window.scale_factor()).unwrap_or(1.0)).unwrap_or(1.0)
}

#[no_mangle]
pub extern "C" fn ov_ui_set_font_family(name: *const c_char) {
    let n = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    if ensure() {
        with(|b| {
            b.app.fonts.family = n;
            b.app.fonts.faces.clear();
        });
    }
}

#[no_mangle]
pub extern "C" fn ov_ui_measure(size: f32, weight: u32, text: *const u8, len: usize, out: *mut f32) {
    let s = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, len)) };
    if !ensure() {
        return;
    }
    with(|b| {
        let font = b.app.fonts.font(size, weight);
        let (w, _) = font.measure_str(s, None);
        let (_, m) = font.metrics();
        unsafe {
            *out = w;
            *out.add(1) = m.descent - m.ascent + m.leading;
            *out.add(2) = -m.ascent;
        }
    });
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes(self.d[self.p..self.p + 4].try_into().unwrap());
        self.p += 4;
        v
    }
    fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }
    fn color(&mut self) -> Color {
        let c = self.u32();
        Color::from_argb((c & 0xff) as u8, (c >> 24) as u8, ((c >> 16) & 0xff) as u8, ((c >> 8) & 0xff) as u8)
    }
    fn str(&mut self) -> &str {
        let n = self.u32() as usize;
        let s = std::str::from_utf8(&self.d[self.p..self.p + n]).unwrap_or("");
        self.p += (n + 3) & !3;
        s
    }
}

fn paint(color: Color, style: PaintStyle, width: f32) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(color);
    p.set_style(style);
    p.set_stroke_width(width);
    p
}

fn run_commands(canvas: &Canvas, fonts: &mut Fonts, data: &[u8]) {
    let mut r = Reader { d: data, p: 0 };
    while r.p < data.len() {
        match r.u32() {
            1 => {
                canvas.save();
            }
            2 => {
                canvas.restore();
            }
            3 => {
                let (x, y) = (r.f32(), r.f32());
                canvas.translate((x, y));
            }
            4 => {
                let (x, y, w, h, rx) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                canvas.clip_rrect(RRect::new_rect_xy(Rect::from_xywh(x, y, w, h), rx, rx), ClipOp::Intersect, true);
            }
            5 => {
                let (x, y, w, h, rx) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                let c = r.color();
                canvas.draw_rrect(RRect::new_rect_xy(Rect::from_xywh(x, y, w, h), rx, rx), &paint(c, PaintStyle::Fill, 0.0));
            }
            6 => {
                let (x, y, w, h, rx, sw) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                let c = r.color();
                let half = sw / 2.0;
                canvas.draw_rrect(RRect::new_rect_xy(Rect::from_xywh(x + half, y + half, w - sw, h - sw), (rx - half).max(0.0), (rx - half).max(0.0)), &paint(c, PaintStyle::Stroke, sw));
            }
            7 => {
                let (x, y, size) = (r.f32(), r.f32(), r.f32());
                let weight = r.u32();
                let c = r.color();
                let s = r.str().to_string();
                let font = fonts.font(size, weight);
                canvas.draw_str(&s, Point::new(x, y), &font, &paint(c, PaintStyle::Fill, 0.0));
            }
            8 => {
                let (x1, y1, x2, y2, w) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                let c = r.color();
                let mut p = paint(c, PaintStyle::Stroke, w);
                p.set_stroke_cap(skia_safe::paint::Cap::Round);
                canvas.draw_line((x1, y1), (x2, y2), &p);
            }
            9 => {
                let (cx, cy, rad) = (r.f32(), r.f32(), r.f32());
                let c = r.color();
                canvas.draw_circle((cx, cy), rad, &paint(c, PaintStyle::Fill, 0.0));
            }
            10 => {
                let c = r.color();
                canvas.clear(c);
            }
            11 => {
                let (x, y, w, h, rx, blur, dx, dy) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                let c = r.color();
                let mut p = paint(c, PaintStyle::Fill, 0.0);
                p.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, blur / 2.0, false));
                canvas.draw_rrect(RRect::new_rect_xy(Rect::from_xywh(x + dx, y + dy, w, h), rx, rx), &p);
            }
            12 => {
                let a = r.f32();
                canvas.save_layer_alpha_f(None, a);
            }
            13 => {
                let (cx, cy, rad, sw) = (r.f32(), r.f32(), r.f32(), r.f32());
                let c = r.color();
                canvas.draw_circle((cx, cy), rad, &paint(c, PaintStyle::Stroke, sw));
            }
            14 => {
                let (x, y, w, h, rx, ang) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                let c0 = r.color();
                let c1 = r.color();
                let (sn, cs) = ang.to_radians().sin_cos();
                let (mx, my) = (x + w / 2.0, y + h / 2.0);
                let (hx, hy) = (cs * w / 2.0, sn * h / 2.0);
                let mut p = paint(c0, PaintStyle::Fill, 0.0);
                if let Some(sh) = skia_safe::shaders::linear_gradient(((mx - hx, my - hy), (mx + hx, my + hy)), &skia_safe::gradient::Gradient::new(skia_safe::gradient::Colors::new(&[c0.into(), c1.into()], None, skia_safe::TileMode::Clamp, None), skia_safe::gradient::Interpolation::default()), None) {
                    p.set_shader(sh);
                }
                canvas.draw_rrect(RRect::new_rect_xy(Rect::from_xywh(x, y, w, h), rx, rx), &p);
            }
            _ => break,
        }
    }
}

#[no_mangle]
pub extern "C" fn ov_ui_submit(win: u32, cmds: *const u8, len: usize) -> i32 {
    let data = unsafe { std::slice::from_raw_parts(cmds, len) };
    with(|b| {
        let Some(wid) = b.app.ids.get(&win).copied() else { return -1 };
        let Backend { app, gpu, .. } = b;
        let App { wins, fonts, .. } = app;
        let Some(w) = wins.get_mut(&wid) else { return -1 };
        let size = w.window.inner_size();
        let (pw, ph) = (size.width.max(1), size.height.max(1));
        let scale = w.window.scale_factor() as f32;
        if !matches!(&w.surf, Some((_, sw, sh)) if *sw == pw && *sh == ph) {
            let info = ImageInfo::new((pw as i32, ph as i32), ColorType::BGRA8888, AlphaType::Premul, None);
            let made = match gpu.as_mut() {
                Some(g) => g.surface(&info),
                None => None,
            }
            .or_else(|| skia_safe::surfaces::raster(&info, None, None));
            match made {
                Some(s) => w.surf = Some((s, pw, ph)),
                None => return -3,
            }
        }
        let (surface, _, _) = w.surf.as_mut().unwrap();
        {
            let canvas = surface.canvas();
            canvas.save();
            canvas.scale((scale, scale));
            run_commands(canvas, fonts, data);
            canvas.restore();
        }
        let row = pw as usize * 4;
        w.pixels.resize(row * ph as usize, 0);
        let info = ImageInfo::new((pw as i32, ph as i32), ColorType::BGRA8888, AlphaType::Premul, None);
        let read = match gpu.as_mut() {
            Some(g) => g.read(surface, &info, &mut w.pixels, row),
            None => surface.read_pixels(&info, &mut w.pixels, row, (0, 0)),
        };
        if !read {
            return -4;
        }
        let (Some(nw), Some(nh)) = (NonZeroU32::new(pw), NonZeroU32::new(ph)) else { return 1 };
        if w.present.resize(nw, nh).is_err() {
            return -5;
        }
        let Ok(mut buf) = w.present.buffer_mut() else { return -5 };
        for (dst, px) in buf.iter_mut().zip(w.pixels.chunks_exact(4)) {
            *dst = u32::from_le_bytes([px[0], px[1], px[2], 0]);
        }
        let _ = buf.present();
        0
    })
    .unwrap_or(-1)
}

#[cfg(ov_graphite)]
mod gpu {
    use ash::vk::{self, Handle};
    use skia_safe::gpu::graphite::{self, vk as gvk};
    use skia_safe::gpu::{self, Mipmapped};
    use skia_safe::{ImageInfo, Surface};

    pub struct Gpu {
        context: graphite::Context,
        recorder: graphite::Recorder,
        _entry: ash::Entry,
        _instance: ash::Instance,
        _device: ash::Device,
    }

    impl Gpu {
        pub fn new() -> Option<Gpu> {
            if std::env::var_os("OVERTURE_UI_SOFTWARE").is_some() {
                return None;
            }
            unsafe {
                let entry = ash::Entry::load().ok()?;
                let version = entry.try_enumerate_instance_version().ok().flatten().unwrap_or(vk::API_VERSION_1_1);
                let app = vk::ApplicationInfo::default().api_version(version);
                let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).ok()?;
                let pdevices = instance.enumerate_physical_devices().ok()?;
                let mut chosen = None;
                for pd in pdevices {
                    let fams = instance.get_physical_device_queue_family_properties(pd);
                    if let Some(i) = fams.iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS)) {
                        let discrete = instance.get_physical_device_properties(pd).device_type == vk::PhysicalDeviceType::DISCRETE_GPU;
                        if chosen.is_none() || discrete {
                            chosen = Some((pd, i as u32));
                        }
                    }
                }
                let (pdevice, family) = chosen?;
                let prio = [1.0f32];
                let qci = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&prio)];
                let device = instance.create_device(pdevice, &vk::DeviceCreateInfo::default().queue_create_infos(&qci), None).ok()?;
                let queue = device.get_device_queue(family, 0);
                let resolver = |of: gpu::vk::GetProcOf| -> *const std::os::raw::c_void {
                    match of {
                        gpu::vk::GetProcOf::Instance(i, name) => entry.get_instance_proc_addr(vk::Instance::from_raw(i as u64), name).map_or(std::ptr::null(), |f| f as *const _),
                        gpu::vk::GetProcOf::Device(d, name) => instance.get_device_proc_addr(vk::Device::from_raw(d as u64), name).map_or(std::ptr::null(), |f| f as *const _),
                    }
                };
                let backend = gpu::vk::BackendContext::new_builder(
                    instance.handle().as_raw() as gpu::vk::Instance,
                    pdevice.as_raw() as gpu::vk::PhysicalDevice,
                    device.handle().as_raw() as gpu::vk::Device,
                    (queue.as_raw() as gpu::vk::Queue, family as usize),
                    &resolver,
                    None,
                )
                .build();
                let mut context = gvk::context_factory::make_vulkan(&backend, None)?;
                let recorder = context.make_recorder(None)?;
                drop(backend);
                Some(Gpu { context, recorder, _entry: entry, _instance: instance, _device: device })
            }
        }

        pub fn surface(&mut self, info: &ImageInfo) -> Option<Surface> {
            graphite::surfaces::render_target(&mut self.recorder, info, Mipmapped::No, None, Some("overture-ui"))
        }

        pub fn read(&mut self, surface: &mut Surface, info: &ImageInfo, out: &mut [u8], row: usize) -> bool {
            let Some(mut rec) = self.recorder.snap() else { return false };
            self.context.insert_recording(&graphite::InsertRecordingInfo::new(&mut rec));
            if !self.context.submit_and_wait() {
                return false;
            }
            self.context.read_pixels(surface, info, out, row, (0, 0))
        }
    }
}

#[cfg(not(ov_graphite))]
mod gpu {
    use skia_safe::{ImageInfo, Surface};

    pub struct Gpu;

    impl Gpu {
        pub fn new() -> Option<Gpu> {
            None
        }
        pub fn surface(&mut self, _: &ImageInfo) -> Option<Surface> {
            None
        }
        pub fn read(&mut self, _: &mut Surface, _: &ImageInfo, _: &mut [u8], _: usize) -> bool {
            false
        }
    }
}

#[no_mangle]
pub extern "C" fn ov_ui_gpu() -> i32 {
    with(|b| b.gpu.is_some() as i32).unwrap_or(-1)
}

pub fn symbols() -> &'static [(&'static str, usize)] {
    static T: std::sync::OnceLock<Vec<(&'static str, usize)>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        vec![
            ("ov_ui_open", ov_ui_open as usize),
            ("ov_ui_pump", ov_ui_pump as usize),
            ("ov_ui_poll", ov_ui_poll as usize),
            ("ov_ui_event_text", ov_ui_event_text as usize),
            ("ov_ui_close", ov_ui_close as usize),
            ("ov_ui_request_redraw", ov_ui_request_redraw as usize),
            ("ov_ui_set_title", ov_ui_set_title as usize),
            ("ov_ui_set_cursor", ov_ui_set_cursor as usize),
            ("ov_ui_scale", ov_ui_scale as usize),
            ("ov_ui_set_font_family", ov_ui_set_font_family as usize),
            ("ov_ui_measure", ov_ui_measure as usize),
            ("ov_ui_submit", ov_ui_submit as usize),
            ("ov_ui_gpu", ov_ui_gpu as usize),
        ]
    })
}

#[cfg(feature = "link")]
#[no_mangle]
pub extern "C" fn ov_feature_ui() {
    overture_engine::host::register_builtin_library("overture:ui", symbols());
}
