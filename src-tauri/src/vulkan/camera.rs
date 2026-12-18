//! Камера-орбита и создание дочернего Win32-окна.
use anyhow::Result;
use cgmath::{InnerSpace, Matrix4, SquareMatrix, Vector3};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::*;

// ===== Камера =====
#[derive(Debug, Clone, Copy)]
pub struct ViewportClick {
    pub x: i32,
    pub y: i32,
    pub additive: bool,
}

/// Тип события мыши из нативного HWND.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportPointerKind { Down, Move, Up }

/// Координаты указателя в клиентской системе координат HWND.
#[derive(Debug, Clone, Copy)]
pub struct ViewportPointerEvent {
    pub kind: ViewportPointerKind,
    pub x: i32,
    pub y: i32,
    /// Состояние Shift фиксируется на каждом событии, чтобы его можно было менять во время drag.
    pub shift: bool,
}

pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub tx: f32,
    pub ty: f32,
    pub tz: f32,
    drag: bool,
    last_x: i32,
    last_y: i32,
    click_start: Option<(i32, i32, bool, bool)>,
    pending_clicks: VecDeque<ViewportClick>,
    pending_pointer_events: VecDeque<ViewportPointerEvent>,
    /// Флаг отмены текущего Gizmo drag, выставляемый Win32 message pump.
    pending_escape: bool,
}
pub type SharedCam = Arc<Mutex<Camera>>;

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: -45.0,
            pitch: 25.0,
            dist: 8.0,
            tx: 0.0,
            ty: 0.0,
            tz: 0.5,
            drag: false,
            last_x: 0,
            last_y: 0,
            click_start: None,
            pending_clicks: VecDeque::new(),
            pending_pointer_events: VecDeque::new(),
            pending_escape: false,
        }
    }
}

impl Camera {
    pub fn eye(&self) -> Vector3<f32> {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        Vector3::new(
            self.tx + self.dist * cp * cy,
            self.ty + self.dist * cp * sy,
            self.tz + self.dist * sp,
        )
    }
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let fwd = Vector3::new(-cp * cy, -cp * sy, -sp);
        let right = fwd.cross(Vector3::new(0.0, 0.0, 1.0)).normalize();
        let up = right.cross(fwd);
        let s = self.dist * 0.0016;
        self.tx += (-right.x * dx + up.x * dy) * s;
        self.ty += (-right.y * dx + up.y * dy) * s;
        self.tz += (-right.z * dx + up.z * dy) * s;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Передаёт render thread один накопленный клик, не блокируя Win32 message pump.
    pub fn take_pending_click(&mut self) -> Option<ViewportClick> {
        self.pending_clicks.pop_front()
    }

    /// Забирает накопленные pointer-события пакетом.
    pub fn take_pending_pointer_events(&mut self) -> Vec<ViewportPointerEvent> {
        self.pending_pointer_events.drain(..).collect()
    }

    /// Сбрасывает одноразовый сигнал Escape после передачи в render thread.
    pub fn take_pending_escape(&mut self) -> bool {
        std::mem::take(&mut self.pending_escape)
    }

    /// Ограничивает очередь, чтобы удержание мыши не накапливало бесконечные события.
    fn push_pointer_event(&mut self, event: ViewportPointerEvent) {
        const MAX_POINTER_EVENTS: usize = 256;
        if self.pending_pointer_events.len() >= MAX_POINTER_EVENTS {
            self.pending_pointer_events.pop_front();
        }
        self.pending_pointer_events.push_back(event);
    }

    /// DFF в Preview нормализуется до размера около 2 единиц.
    pub fn fit_preview(&mut self) {
        self.yaw = -45.0;
        self.pitch = 25.0;
        self.dist = 3.8;

        self.tx = 0.0;
        self.ty = 0.0;
        self.tz = 0.5;

        self.drag = false;
        self.last_x = 0;
        self.last_y = 0;
        self.click_start = None;
        self.pending_clicks.clear();
        self.pending_pointer_events.clear();
        self.pending_escape = false;
    }
}

// ===== Win32 wndproc =====
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if ptr != 0 {
        let cam = &*(ptr as *const Mutex<Camera>);
        let mx = (lparam.0 & 0xFFFF) as i16 as i32;
        let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
        match msg {
            WM_KEYDOWN if wparam.0 == 0x1B => {
                if let Ok(mut c) = cam.lock() {
                    c.pending_escape = true;
                    // Escape завершает gesture: последующий WM_LBUTTONUP не должен стать picking-кликом.
                    c.click_start = None;
                    c.pending_clicks.clear();
                }
                return LRESULT(0);
            }
            WM_MBUTTONDOWN => {
                SetCapture(hwnd);
                let _ = SetFocus(hwnd);
                if let Ok(mut c) = cam.lock() {
                    c.drag = true;
                    c.last_x = mx;
                    c.last_y = my;
                }
                return LRESULT(0);
            }
            WM_MBUTTONUP => {
                let _ = ReleaseCapture();
                if let Ok(mut c) = cam.lock() {
                    c.drag = false;
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let _ = SetFocus(hwnd);
                let _ = SetCapture(hwnd);
                if let Ok(mut c) = cam.lock() {
                    let additive = (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0;
                    c.click_start = Some((mx, my, additive, false));
                    c.push_pointer_event(ViewportPointerEvent { kind: ViewportPointerKind::Down, x: mx, y: my, shift: additive });
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                if let Ok(mut c) = cam.lock() {
                    c.push_pointer_event(ViewportPointerEvent { kind: ViewportPointerKind::Up, x: mx, y: my, shift: (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0 });
                    if let Some((start_x, start_y, additive, moved)) = c.click_start.take() {
                        // Перетаскивание не должно случайно выбирать объект.
                        if !moved && (mx - start_x).abs() <= 4 && (my - start_y).abs() <= 4 {
                            if c.pending_clicks.len() >= 16 {
                                c.pending_clicks.pop_front();
                            }
                            c.pending_clicks.push_back(ViewportClick { x: mx, y: my, additive });
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_RBUTTONDOWN => {
                let _ = SetFocus(hwnd);
            }
            WM_MOUSEMOVE => {
                if let Ok(mut c) = cam.lock() {
                    if let Some((start_x, start_y, additive, moved)) = c.click_start {
                        if !moved && ((mx - start_x).abs() > 4 || (my - start_y).abs() > 4) {
                            c.click_start = Some((start_x, start_y, additive, true));
                        }
                        if moved || (mx - start_x).abs() > 4 || (my - start_y).abs() > 4 {
                            c.push_pointer_event(ViewportPointerEvent { kind: ViewportPointerKind::Move, x: mx, y: my, shift: (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0 });
                        }
                    }
                    if c.drag {
                        let dx = (mx - c.last_x) as f32;
                        let dy = (my - c.last_y) as f32;
                        c.last_x = mx;
                        c.last_y = my;
                        let shift = (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0;
                        if shift {
                            c.pan(dx, dy);
                        } else {
                            c.yaw -= dx * 0.25;
                            c.pitch = (c.pitch + dy * 0.25).clamp(-89.0, 89.0);
                        }
                    }
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wparam.0 >> 16) as i16;
                if let Ok(mut c) = cam.lock() {
                    c.dist = (c.dist * if delta > 0 { 0.9 } else { 1.1 }).clamp(1.0, 3000.0);
                }
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Arc::from_raw(ptr as *const Mutex<Camera>));
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Создать дочернее HWND (только из main/UI потока)
pub unsafe fn create_child(
    parent: isize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Result<(HWND, SharedCam)> {
    let hinst = GetModuleHandleW(None)?;
    let class = w!("SampEngineVkViewport");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: class,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(0 as _),
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!("vk"),
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
        x,
        y,
        w.max(1),
        h.max(1),
        HWND(parent as *mut _),
        None,
        hinst,
        None,
    )?;
    let _ = SetWindowPos(
        hwnd,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
    let cam: SharedCam = Arc::new(Mutex::new(Camera::default()));
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Arc::into_raw(cam.clone()) as isize);
    Ok((hwnd, cam))
}

pub fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    (
        (r.right - r.left).max(1) as u32,
        (r.bottom - r.top).max(1) as u32,
    )
}

/// Перспектива под Vulkan: depth 0..1, Y-flip
pub fn perspective_vk(fovy: f32, aspect: f32, near: f32, far: f32) -> Matrix4<f32> {
    let f = 1.0 / (fovy * 0.5).tan();
    let mut m = Matrix4::<f32>::identity();
    m.x.x = f / aspect;
    m.y.y = -f;
    m.z.z = far / (near - far);
    m.z.w = -1.0;
    m.w.z = near * far / (near - far);
    m.w.w = 0.0;
    m
}
