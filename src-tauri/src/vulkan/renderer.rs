//! Vulkan viewport as Win32 child HWND.
//! HWND must be created on the UI/main thread; only the render loop runs off-thread.
use ash::vk;
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, SetCapture, SetFocus, ReleaseCapture};
use std::sync::Mutex;
use cgmath::{EuclideanSpace, InnerSpace, Matrix4, Point3, SquareMatrix, Vector3};

use super::init::{create_surface, init_gpu, Gpu};
use super::pipeline::create_pipeline;
use super::render_pass::{create_framebuffers, create_render_pass};

const FRAMES: usize = 2;

pub struct VkHandle {
    pub hwnd: isize,
    stop: Arc<AtomicBool>,
    resized: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

// ===== Камера-орбита (Z-up, как Blender/GTA SA) =====
pub struct Camera {
    pub yaw: f32, pub pitch: f32, pub dist: f32,
    pub tx: f32, pub ty: f32, pub tz: f32,
    drag: bool, last_x: i32, last_y: i32,
}
pub type SharedCam = Arc<Mutex<Camera>>;

impl Default for Camera {
    fn default() -> Self {
        Self { yaw: -45.0, pitch: 30.0, dist: 25.0, tx: 0.0, ty: 0.0, tz: 0.0, drag: false, last_x: 0, last_y: 0 }
    }
}

impl Camera {
    pub fn eye(&self) -> Vector3<f32> {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        Vector3::new(self.tx + self.dist * cp * cy, self.ty + self.dist * cp * sy, self.tz + self.dist * sp)
    }
    fn pan(&mut self, dx: f32, dy: f32) {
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
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if ptr != 0 {
        let cam = &*(ptr as *const Mutex<Camera>);
        let mx = (lparam.0 & 0xFFFF) as i16 as i32;
        let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
        match msg {
            WM_MBUTTONDOWN => {
                SetCapture(hwnd);
                let _ = SetFocus(hwnd);
                if let Ok(mut c) = cam.lock() { c.drag = true; c.last_x = mx; c.last_y = my; }
                return LRESULT(0);
            }
            WM_MBUTTONUP => {
                let _ = ReleaseCapture();
                if let Ok(mut c) = cam.lock() { c.drag = false; }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => { let _ = SetFocus(hwnd); }
            WM_MOUSEMOVE => {
                if let Ok(mut c) = cam.lock() {
                    if c.drag {
                        let dx = (mx - c.last_x) as f32;
                        let dy = (my - c.last_y) as f32;
                        c.last_x = mx; c.last_y = my;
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
                // Забираем обратно Arc, который отдали окну
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Arc::from_raw(ptr as *const Mutex<Camera>));
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Call from the **main/UI thread only**.
pub unsafe fn create_child(parent: isize, x: i32, y: i32, w: i32, h: i32) -> Result<(HWND, SharedCam)> {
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

    let parent_hwnd = HWND(parent as *mut _);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!("vk"),
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
        x,
        y,
        w.max(1),
        h.max(1),
        parent_hwnd,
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
    // Камера: одно Arc живёт в окне (GWLP_USERDATA), второе уйдёт в рендер-поток
    let cam: SharedCam = Arc::new(Mutex::new(Camera::default()));
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Arc::into_raw(cam.clone()) as isize);
    Ok((hwnd, cam))
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    ((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32)
}

/// Start render loop for an **already created** HWND.
pub fn start_on_hwnd(hwnd_val: isize, cam: SharedCam) -> Result<VkHandle> {
    let stop = Arc::new(AtomicBool::new(false));
    let resized = Arc::new(AtomicBool::new(true));
    let stop_c = stop.clone();
    let resized_c = resized.clone();

    let thread = std::thread::Builder::new()
        .name("vk-render".into())
        .spawn(move || {
            let hwnd = HWND(hwnd_val as *mut _);
            if let Err(e) = run_render(hwnd, &stop_c, &resized_c, &cam) {
                eprintln!("[vulkan] render loop ended: {e:#}");
            }
        })
        .context("spawn vk-render thread")?;

    Ok(VkHandle { hwnd: hwnd_val, stop, resized, thread: Some(thread) })
}

pub fn resize(h: &VkHandle, x: i32, y: i32, w: i32, h_: i32) {
    unsafe {
        let _ = SetWindowPos(
            HWND(h.hwnd as *mut _),
            HWND_TOP,
            x,
            y,
            w.max(1),
            h_.max(1),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    h.resized.store(true, Ordering::Relaxed);
}

pub fn stop(mut h: VkHandle) {
    h.stop.store(true, Ordering::Relaxed);
    // Окно принадлежит main-потоку: DestroyWindow из чужого потока не сработает.
    // Шлём WM_CLOSE — main-thread сам уничтожит окно через DefWindowProcW.
    unsafe {
        let _ = PostMessageW(HWND(h.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    // Join в фоне, чтобы не блокировать UI
    if let Some(t) = h.thread.take() {
        std::thread::spawn(move || {
            let _ = t.join();
        });
    }
}

struct SwapState {
    loader: ash::khr::swapchain::Device,
    swapchain: vk::SwapchainKHR,
    views: Vec<vk::ImageView>,
    fbs: Vec<vk::Framebuffer>,
    format: vk::Format,
    extent: vk::Extent2D,
    render_sems: Vec<vk::Semaphore>,
    images_in_flight: Vec<vk::Fence>,
}

fn create_swapchain(
    gpu: &Gpu,
    surface: vk::SurfaceKHR,
    rp: vk::RenderPass,
    w: u32,
    h: u32,
    old: vk::SwapchainKHR,
) -> Result<SwapState> {
    let sl = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);
    let caps = unsafe { sl.get_physical_device_surface_capabilities(gpu.physical_device, surface)? };
    let formats = unsafe { sl.get_physical_device_surface_formats(gpu.physical_device, surface)? };
    if formats.is_empty() {
        anyhow::bail!("no surface formats");
    }
    let format = formats
        .iter()
        .find(|f| {
            f.format == vk::Format::B8G8R8A8_UNORM
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .copied()
        .unwrap_or(formats[0]);
    let extent = vk::Extent2D {
        width: w
            .clamp(caps.min_image_extent.width, caps.max_image_extent.width.max(1))
            .max(1),
        height: h
            .clamp(
                caps.min_image_extent.height,
                caps.max_image_extent.height.max(1),
            )
            .max(1),
    };
    let image_count = (caps.min_image_count + 1).min(if caps.max_image_count == 0 {
        8
    } else {
        caps.max_image_count
    });
    let loader = ash::khr::swapchain::Device::new(&gpu.instance, &gpu.device);
    let ci = vk::SwapchainCreateInfoKHR::default()
        .surface(surface)
        .min_image_count(image_count)
        .image_format(format.format)
        .image_color_space(format.color_space)
        .image_extent(extent)
        .image_array_layers(1)
        .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
        .pre_transform(caps.current_transform)
        .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
        .present_mode(vk::PresentModeKHR::FIFO)
        .clipped(true)
        .old_swapchain(old);
    let swapchain = unsafe { loader.create_swapchain(&ci, None)? };
    if old != vk::SwapchainKHR::null() {
        unsafe { loader.destroy_swapchain(old, None) };
    }
    let images = unsafe { loader.get_swapchain_images(swapchain)? };
    let mut views = Vec::with_capacity(images.len());
    for img in &images {
        let ci = vk::ImageViewCreateInfo::default()
            .image(*img)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format.format)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1),
            );
        views.push(unsafe { gpu.device.create_image_view(&ci, None)? });
    }
    let fbs = create_framebuffers(&gpu.device, rp, &views, extent)?;
    let mut render_sems = Vec::new();
    for _ in &images {
        render_sems.push(unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        });
    }
    let images_in_flight = vec![vk::Fence::null(); images.len()];
    Ok(SwapState {
        loader,
        swapchain,
        views,
        fbs,
        format: format.format,
        extent,
        render_sems,
        images_in_flight,
    })
}

fn destroy_swapchain(gpu: &Gpu, sc: &mut SwapState) {
    unsafe {
        let _ = gpu.device.device_wait_idle();
        for s in sc.render_sems.drain(..) {
            gpu.device.destroy_semaphore(s, None);
        }
        for fb in sc.fbs.drain(..) {
            gpu.device.destroy_framebuffer(fb, None);
        }
        for v in sc.views.drain(..) {
            gpu.device.destroy_image_view(v, None);
        }
        // ВАЖНО: сам swapchain здесь НЕ уничтожаем!
        // Он уйдёт как oldSwapchain в create_swapchain и будет уничтожен там
        // ПОСЛЕ создания нового — иначе use-after-free и краш драйвера.
    }
}

// Перспектива под Vulkan: depth 0..1, Y-flip
fn perspective_vk(fovy: f32, aspect: f32, near: f32, far: f32) -> Matrix4<f32> {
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

fn run_render(hwnd: HWND, stop: &AtomicBool, resized: &AtomicBool, cam: &Mutex<Camera>) -> Result<()> {
    eprintln!("[vulkan] init_gpu…");
    let gpu = init_gpu().context("init_gpu")?;
    eprintln!("[vulkan] create_surface…");
    let surface = create_surface(&gpu, hwnd.0 as isize).context("create_surface")?;
    let (w, h) = client_size(hwnd);
    eprintln!("[vulkan] size {w}x{h}");

    let sl = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);
    let formats = unsafe { sl.get_physical_device_surface_formats(gpu.physical_device, surface)? };
    let format = formats
        .iter()
        .find(|f| {
            f.format == vk::Format::B8G8R8A8_UNORM
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .copied()
        .unwrap_or(formats[0])
        .format;

    let rp = create_render_pass(&gpu.device, format)?;
    let (pipeline, layout) = create_pipeline(&gpu.device, rp)?;
    let mut sc = create_swapchain(&gpu, surface, rp, w, h, vk::SwapchainKHR::null())?;

    let pool = unsafe {
        gpu.device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(gpu.queue_family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
            None,
        )?
    };
    let cmds = unsafe {
        gpu.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(FRAMES as u32),
        )?
    };
    let mut fences = Vec::new();
    let mut acquire_sems = Vec::new();
    for _ in 0..FRAMES {
        fences.push(unsafe {
            gpu.device.create_fence(
                &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                None,
            )?
        });
        acquire_sems.push(unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        });
    }

    let mut frame = 0usize;
    let mut msg = MSG::default();
    eprintln!("[vulkan] loop start");

    while !stop.load(Ordering::Relaxed) {
        // ONLY child hwnd — never None
        while unsafe { PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let (cw, ch) = client_size(hwnd);
        if cw < 2 || ch < 2 {
            std::thread::sleep(std::time::Duration::from_millis(16));
            continue;
        }

        if resized.swap(false, Ordering::Relaxed) || cw != sc.extent.width || ch != sc.extent.height
        {
            unsafe {
                let _ = gpu.device.device_wait_idle();
            }
            let old = sc.swapchain;
            destroy_swapchain(&gpu, &mut sc);
            sc = create_swapchain(&gpu, surface, rp, cw, ch, old)?;
            continue;
        }

        // GPU не успел за 50мс — не трогаем fence/cmd, ждём следующий круг
        if unsafe { gpu.device.wait_for_fences(&[fences[frame]], true, 50_000_000) }.is_err() {
            continue;
        }

        let idx = unsafe {
            match sc.loader.acquire_next_image(
                sc.swapchain,
                50_000_000,
                acquire_sems[frame],
                vk::Fence::null(),
            ) {
                Ok((i, _)) => i,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::TIMEOUT) => {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    continue;
                }
                Err(e) => return Err(e.into()),
            }
        };
        if sc.images_in_flight[idx as usize] != vk::Fence::null() {
            unsafe {
                gpu.device
                    .wait_for_fences(&[sc.images_in_flight[idx as usize]], true, 50_000_000)
                    .ok();
            }
        }
        sc.images_in_flight[idx as usize] = fences[frame];
        unsafe {
            gpu.device.reset_fences(&[fences[frame]])?;
        }

        let cmd = cmds[frame];

        // Камера → invViewProj для шейдера сетки
        let (inv_vp, eye) = {
            let c = cam.lock().unwrap();
            let eye = c.eye();
            let view = Matrix4::look_at_rh(
                Point3::from_vec(eye),
                Point3::new(c.tx, c.ty, c.tz),
                Vector3::new(0.0, 0.0, 1.0),
            );
            let aspect = sc.extent.width as f32 / sc.extent.height.max(1) as f32;
            let proj = perspective_vk(60.0f32.to_radians(), aspect, 0.1, 5000.0);
            ((proj * view).invert().unwrap_or_else(Matrix4::identity), eye)
        };

        unsafe {
            gpu.device
                .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
            gpu.device
                .begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default())?;
            let clear = [vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.10, 0.35, 0.55, 1.0],
                },
            }];
            let begin = vk::RenderPassBeginInfo::default()
                .render_pass(rp)
                .framebuffer(sc.fbs[idx as usize])
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D::default(),
                    extent: sc.extent,
                })
                .clear_values(&clear);
            gpu.device
                .cmd_begin_render_pass(cmd, &begin, vk::SubpassContents::INLINE);
            gpu.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            let vp = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: sc.extent.width as f32,
                height: sc.extent.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let scissor = vk::Rect2D {
                offset: vk::Offset2D::default(),
                extent: sc.extent,
            };
            gpu.device.cmd_set_viewport(cmd, 0, &[vp]);
            gpu.device.cmd_set_scissor(cmd, 0, &[scissor]);
            #[repr(C)]
            struct Pc { m: [[f32; 4]; 4], cam: [f32; 4], vp: [f32; 4] }
            let pc = Pc {
                m: inv_vp.into(),
                cam: [eye.x, eye.y, eye.z, 1.0],
                vp: [sc.extent.width as f32, sc.extent.height as f32, 0.0, 0.0],
            };
            let pc_bytes = std::slice::from_raw_parts(&pc as *const Pc as *const u8, 96);
            gpu.device.cmd_push_constants(
                cmd, layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0, pc_bytes,
            );
            gpu.device.cmd_draw(cmd, 3, 1, 0, 0);
            gpu.device.cmd_end_render_pass(cmd);
            gpu.device.end_command_buffer(cmd)?;
        }

        let wait = [acquire_sems[frame]];
        let stage = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let signal = [sc.render_sems[idx as usize]];
        let cmds_arr = [cmd];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&wait)
            .wait_dst_stage_mask(&stage)
            .command_buffers(&cmds_arr)
            .signal_semaphores(&signal);
        unsafe {
            gpu.device
                .queue_submit(gpu.queue, &[submit], fences[frame])?;
        }
        let fbs_idx = [idx];
        let swapchains = [sc.swapchain];
        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(&signal)
            .swapchains(&swapchains)
            .image_indices(&fbs_idx);
        match unsafe { sc.loader.queue_present(gpu.queue, &present) } {
            Ok(_) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::SUBOPTIMAL_KHR) => {}
            Err(e) => return Err(e.into()),
        }
        frame = (frame + 1) % FRAMES;
    }

    unsafe {
        let _ = gpu.device.device_wait_idle();
        for f in fences {
            gpu.device.destroy_fence(f, None);
        }
        for s in acquire_sems {
            gpu.device.destroy_semaphore(s, None);
        }
        destroy_swapchain(&gpu, &mut sc);
        sc.loader.destroy_swapchain(sc.swapchain, None);
        gpu.device.destroy_pipeline(pipeline, None);
        gpu.device.destroy_pipeline_layout(layout, None);
        gpu.device.destroy_render_pass(rp, None);
        gpu.device.destroy_command_pool(pool, None);
    }
    Ok(())
}
