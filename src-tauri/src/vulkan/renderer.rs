//! Vulkan viewport: главный цикл рендера.
use anyhow::{Context, Result};
use ash::vk;
use cgmath::{EuclideanSpace, Matrix4, Point3, SquareMatrix, Vector3};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::camera::{self, SharedCam};
use super::init::{create_surface, init_gpu, Gpu};
use super::mesh::{self, Mesh};
use super::pipeline::{create_grid_pipeline, create_mesh_pipeline};
use super::render_pass::{create_framebuffers, create_render_pass};
use super::scene::{self, SceneId, SceneObject, SceneObjectSpec, SceneStore};
use super::swapchain;
use super::texture::{self, Texture};

use crate::{dff_parser, txd_parser};

const FRAMES: usize = 2;
const MAX_DESCRIPTOR_SETS: u32 = 4096;

/// Команды управления изолированной сценой AssetPreview.
pub enum AssetPreviewRequest {
    Load {
        gta_root: String,
        model: String,
        txd_name: Option<String>,
    },
    Clear,
}

struct DescriptorPoolGuard<'device> {
    device: &'device ash::Device,
    handle: vk::DescriptorPool,
}

impl Drop for DescriptorPoolGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_descriptor_pool(self.handle, None);
        }
    }
}

struct CommandPoolGuard<'device> {
    device: &'device ash::Device,
    handle: vk::CommandPool,
}

impl Drop for CommandPoolGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_command_pool(self.handle, None);
        }
    }
}

struct FrameSyncGuard<'device> {
    device: &'device ash::Device,
    fences: Vec<vk::Fence>,
    acquire_sems: Vec<vk::Semaphore>,
}

impl Drop for FrameSyncGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            for fence in self.fences.drain(..) {
                self.device.destroy_fence(fence, None);
            }

            for semaphore in self.acquire_sems.drain(..) {
                self.device.destroy_semaphore(semaphore, None);
            }
        }
    }
}

struct DeviceIdleGuard<'device> {
    device: &'device ash::Device,
}

impl Drop for DeviceIdleGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = self.device.device_wait_idle() {
                eprintln!("[vulkan] final device_wait_idle failed: {error:?}");
            }
        }
    }
}

pub struct VkHandle {
    camera: SharedCam,
    pub pending_scene_replace: Arc<Mutex<Option<Vec<SceneObjectSpec>>>>,
    pub hwnd: isize,
    pub scene: SceneId,
    stop: Arc<AtomicBool>,
    resized: Arc<AtomicBool>,
    hidden: Arc<AtomicBool>,
    pub pending_tex: Arc<Mutex<Option<(String, String)>>>,
    pub pending_asset_preview: Arc<Mutex<Option<AssetPreviewRequest>>>,
    pub pending_models: Arc<Mutex<Vec<(String, String, [f32; 3])>>>,
    thread: Option<JoinHandle<()>>,
}

impl VkHandle {
    fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);

        unsafe {
            let _ = PostMessageW(HWND(self.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    fn join(&mut self) -> Result<()> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| anyhow::anyhow!("Vulkan render thread panicked"))?;
        }

        Ok(())
    }
}

impl Drop for VkHandle {
    fn drop(&mut self) {
        self.request_stop();

        if let Err(error) = self.join() {
            eprintln!("[vulkan] render thread shutdown failed: {error:#}");
        }
    }
}

pub fn start_on_hwnd(hwnd_val: isize, cam: SharedCam, scene_id: SceneId) -> Result<VkHandle> {
    let stop = Arc::new(AtomicBool::new(false));
    let resized = Arc::new(AtomicBool::new(true));
    let pending = Arc::new(Mutex::new(None::<(String, String)>));
    let models = Arc::new(Mutex::new(Vec::<(String, String, [f32; 3])>::new()));
    let preview_requests = Arc::new(Mutex::new(None::<AssetPreviewRequest>));
    let scene_replace = Arc::new(Mutex::new(None::<Vec<SceneObjectSpec>>));
    let hidden = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let resized_c = resized.clone();
    let pending_c = pending.clone();
    let models_c = models.clone();

    let preview_requests_c = preview_requests.clone();
    let scene_replace_c = scene_replace.clone();
    let cam_c = cam.clone();
    let scene_c = scene_id;

    let thread = std::thread::Builder::new()
        .name("vk-render".into())
        .spawn(move || {
            let hwnd = HWND(hwnd_val as *mut _);

            if let Err(e) = run_render(
                hwnd,
                &stop_c,
                &resized_c,
                &cam_c,
                &pending_c,
                &models_c,
                &preview_requests_c,
                &scene_replace_c,
                scene_c,
            ) {
                eprintln!("[vulkan] render loop ended: {e:#}");
            }
        })
        .context("spawn vk-render thread")?;
    Ok(VkHandle {
        hwnd: hwnd_val,
        scene: scene_id,
        stop,
        resized,
        pending_tex: pending,
        pending_models: models,
        pending_asset_preview: preview_requests,
        camera: cam,
        pending_scene_replace: scene_replace,
        hidden,
        thread: Some(thread),
    })
}

pub fn resize(h: &VkHandle, x: i32, y: i32, w: i32, h_: i32) {
    unsafe {
        let flags = if h.hidden.load(Ordering::Relaxed) {
            SWP_NOACTIVATE
        } else {
            SWP_NOACTIVATE | SWP_SHOWWINDOW
        };
        let _ = SetWindowPos(
            HWND(h.hwnd as *mut _),
            HWND_TOP,
            x,
            y,
            w.max(1),
            h_.max(1),
            flags,
        );
    }
    h.resized.store(true, Ordering::Relaxed);
}

pub fn stop(mut h: VkHandle) -> Result<()> {
    h.request_stop();
    h.join()
}

pub fn set_visible(h: &VkHandle, visible: bool) {
    h.hidden.store(!visible, Ordering::Relaxed);
    unsafe {
        let _ = ShowWindow(
            HWND(h.hwnd as *mut _),
            if visible { SW_SHOW } else { SW_HIDE },
        );
    }
}

pub fn replace_scene(handle: &VkHandle, objects: Vec<SceneObjectSpec>) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Замена объектов доступна только в Editor Scene".into());
    }

    let mut pending = handle
        .pending_scene_replace
        .lock()
        .map_err(|error| error.to_string())?;

    *pending = Some(objects);

    Ok(())
}

pub fn reset_camera(handle: &VkHandle) -> Result<(), String> {
    let mut camera = handle.camera.lock().map_err(|error| error.to_string())?;

    if handle.scene == SceneId::AssetPreview {
        camera.fit_preview();
    } else {
        camera.reset();
    }

    Ok(())
}

fn write_tex_set(gpu: &Gpu, set: vk::DescriptorSet, tex: &Texture<'_>) {
    let info = [vk::DescriptorImageInfo::default()
        .sampler(tex.sampler)
        .image_view(tex.view)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
    let write = vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(0)
        .dst_array_element(0)
        .descriptor_count(1)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .image_info(&info);
    let writes = [write];
    unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
}

fn load_asset_preview_object<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    txd_name: Option<&str>,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
) -> Result<SceneObject<'gpu>> {
    dff_parser::validate_dff_name(model).map_err(anyhow::Error::msg)?;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        scene::load_dff_to_scene_with_txd(
            gpu,
            root,
            model,
            txd_name,
            [0.0, 0.0, 0.0],
            fallback_set,
            descriptor_pool,
            descriptor_set_layout,
            &|g, s, t| write_tex_set(g, s, t),
        )
    }));

    match result {
        Ok(result) => result,

        Err(_) => Err(anyhow::anyhow!(
            "DFF parser panicked while loading Preview model: {model}"
        )),
    }
}

fn clear_asset_preview_scene<'gpu>(
    gpu: &Gpu,
    _descriptor_pool: vk::DescriptorPool,
    scenes: &mut SceneStore<SceneObject<'gpu>>,
) -> Result<()> {
    if scenes.objects(SceneId::AssetPreview).is_empty() {
        return Ok(());
    }

    unsafe {
        gpu.device
            .device_wait_idle()
            .context("wait for GPU before clearing AssetPreview")?;
    }

    // SceneObject самостоятельно освобождает DescriptorSet,
    // Vertex/Index Buffer и GPU-текстуры.
    scenes.objects_mut(SceneId::AssetPreview).clear();

    Ok(())
}

fn run_render(
    hwnd: HWND,
    stop: &AtomicBool,
    resized: &AtomicBool,
    cam: &Mutex<camera::Camera>,
    pending: &Mutex<Option<(String, String)>>,
    pending_models: &Mutex<Vec<(String, String, [f32; 3])>>,
    pending_asset_preview: &Mutex<Option<AssetPreviewRequest>>,
    pending_scene_replace: &Mutex<Option<Vec<SceneObjectSpec>>>,
    scene_id: SceneId,
) -> Result<()> {
    let gpu = init_gpu().context("init_gpu")?;
    let surface = create_surface(&gpu, hwnd.0 as isize).context("create_surface")?;
    let (w, h) = camera::client_size(hwnd);
    let sl = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);

    let formats =
        unsafe { sl.get_physical_device_surface_formats(gpu.physical_device, surface.handle)? };
    if formats.is_empty() {
        anyhow::bail!("Vulkan surface returned no supported formats");
    }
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

    let grid_pipeline = create_grid_pipeline(&gpu.device, rp.handle)?;

    let mesh_pipeline = create_mesh_pipeline(&gpu.device, rp.handle)?;

    let tex_set_layout = mesh_pipeline
        .descriptor_set_layout
        .ok_or_else(|| anyhow::anyhow!("Mesh pipeline has no descriptor set layout"))?;

    // Descriptor pool: отдельный набор для каждого объекта сцены.
    let desc_pool = DescriptorPoolGuard {
        device: &gpu.device,
        handle: unsafe {
            gpu.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(MAX_DESCRIPTOR_SETS)
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .pool_sizes(&[vk::DescriptorPoolSize::default()
                        .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .descriptor_count(MAX_DESCRIPTOR_SETS)]),
                None,
            )?
        },
    };

    let cube_layouts = [tex_set_layout];
    let alloc_info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(desc_pool.handle)
        .set_layouts(&cube_layouts);

    let all_sets = unsafe { gpu.device.allocate_descriptor_sets(&alloc_info)? };

    let mut cur_tex = texture::create_checkerboard(&gpu, 8)?;
    write_tex_set(&gpu, all_sets[0], &cur_tex);

    let mut scenes: SceneStore<SceneObject<'_>> = SceneStore::default();

    let mut sc = swapchain::create_swapchain(&gpu, surface.handle, w, h, vk::SwapchainKHR::null())?;

    let mut depth = swapchain::create_depth(&gpu, sc.extent.width, sc.extent.height)?;

    let mut fbs = create_framebuffers(&gpu.device, rp.handle, &sc.views, depth.view, sc.extent)?;

    let cube = if scene_id == SceneId::Editor {
        let (cv, ci) = mesh::create_cube();
        let cube = Mesh::new(&gpu, &cv, &ci)?;

        eprintln!("[vulkan] cube uploaded, {} indices", cube.index_count);

        Some(cube)
    } else {
        None
    };

    let pool = CommandPoolGuard {
        device: &gpu.device,
        handle: unsafe {
            gpu.device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(gpu.queue_family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )?
        },
    };

    let cmds = unsafe {
        gpu.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool.handle)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(FRAMES as u32),
        )?
    };

    let mut frame_sync = FrameSyncGuard {
        device: &gpu.device,
        fences: Vec::with_capacity(FRAMES),
        acquire_sems: Vec::with_capacity(FRAMES),
    };

    for _ in 0..FRAMES {
        frame_sync.fences.push(unsafe {
            gpu.device.create_fence(
                &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                None,
            )?
        });

        frame_sync.acquire_sems.push(unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        });
    }

    let mut frame = 0usize;
    let t0 = std::time::Instant::now();
    let mut msg = MSG::default();
    eprintln!("[vulkan] loop start");

    let _device_idle = DeviceIdleGuard {
        device: &gpu.device,
    };

    while !stop.load(Ordering::Acquire) {
        while unsafe { PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let (cw, ch) = camera::client_size(hwnd);
        if cw < 2 || ch < 2 {
            std::thread::sleep(std::time::Duration::from_millis(16));
            continue;
        }

        if resized.swap(false, Ordering::Relaxed) || cw != sc.extent.width || ch != sc.extent.height
        {
            swapchain::recreate_swapchain(
                &gpu,
                surface.handle,
                &mut sc,
                &mut depth,
                &mut fbs,
                rp.handle,
                cw,
                ch,
            )?;
            continue;
        }

        let frame_wait = unsafe {
            gpu.device
                .wait_for_fences(&[frame_sync.fences[frame]], true, 50_000_000)
        };

        match frame_wait {
            Ok(()) => {}
            Err(vk::Result::TIMEOUT) => continue,
            Err(error) => return Err(error.into()),
        }

        let (idx, acquire_suboptimal) = unsafe {
            match sc.loader.acquire_next_image(
                sc.swapchain,
                50_000_000,
                frame_sync.acquire_sems[frame],
                vk::Fence::null(),
            ) {
                Ok((index, suboptimal)) => (index, suboptimal),

                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    resized.store(true, Ordering::Relaxed);
                    continue;
                }

                Err(vk::Result::TIMEOUT) => continue,

                Err(error) => return Err(error.into()),
            }
        };

        let image_fence = sc.images_in_flight[idx as usize];

        if image_fence != vk::Fence::null() {
            // Изображение уже получено, поэтому нельзя пропускать
            // кадр при TIMEOUT: acquire semaphore уже сигнализирован.
            // Дожидаемся завершения предыдущей GPU-работы.
            unsafe {
                gpu.device.wait_for_fences(&[image_fence], true, u64::MAX)?;
            }
        }

        sc.images_in_flight[idx as usize] = frame_sync.fences[frame];
        unsafe { gpu.device.reset_fences(&[frame_sync.fences[frame]])? };

        // === Атомарное восстановление Editor Scene ===
        if scene_id == SceneId::Editor {
            let replacement_request = pending_scene_replace
                .lock()
                .map_err(|error| anyhow::anyhow!("Scene replacement queue poisoned: {error}"))?
                .take();

            if let Some(specs) = replacement_request {
                let mut replacement = Vec::with_capacity(specs.len());
                let mut load_error: Option<String> = None;

                for spec in specs {
                    let model = spec.model.clone();

                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        scene::load_dff_to_scene(
                            &gpu,
                            &spec.gta_root,
                            &spec.model,
                            spec.position,
                            all_sets[0],
                            desc_pool.handle,
                            tex_set_layout,
                            &|g, s, t| write_tex_set(g, s, t),
                        )
                    }));

                    match result {
                        Ok(Ok(mut object)) => {
                            object.id = spec.id;
                            object.pos = spec.position;
                            object.rot = spec.rotation_deg.map(f32::to_radians);
                            object.scale = spec.scale;

                            replacement.push(object);
                        }

                        Ok(Err(error)) => {
                            load_error =
                                Some(format!("Не удалось восстановить объект {model}: {error:#}"));
                            break;
                        }

                        Err(_) => {
                            load_error = Some(format!("Загрузчик модели {model} завершился panic"));
                            break;
                        }
                    }
                }

                if let Some(error) = load_error {
                    // Старую сцену сохраняем. Частично загруженная новая
                    // сцена освободится через RAII.
                    eprintln!("[vulkan] Scene replacement отклонён: {error}");
                } else {
                    unsafe {
                        gpu.device
                            .device_wait_idle()
                            .context("wait for GPU before replacing Editor Scene")?;
                    }

                    let old = std::mem::replace(scenes.objects_mut(SceneId::Editor), replacement);

                    drop(old);

                    eprintln!(
                        "[vulkan] Editor Scene восстановлена: {} объектов",
                        scenes.objects(SceneId::Editor).len()
                    );
                }
            }
        }

        // === Загрузка DFF-моделей ===
        let reqs: Vec<(String, String, [f32; 3])> = if scene_id == SceneId::Editor {
            pending_models
                .lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        for (root, model, pos) in reqs {
            if let Err(error) = dff_parser::validate_dff_name(&model) {
                eprintln!("[vulkan] отклонён DFF-запрос: {error}");
                continue;
            }

            if !pos.iter().all(|value| value.is_finite()) {
                eprintln!("[vulkan] отклонены некорректные координаты DFF: {model}");
                continue;
            }

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                scene::load_dff_to_scene(
                    &gpu,
                    &root,
                    &model,
                    pos,
                    all_sets[0],
                    desc_pool.handle,
                    tex_set_layout,
                    &|g, s, t| write_tex_set(g, s, t),
                )
            }));

            match result {
                Ok(Ok(object)) => {
                    eprintln!("[vulkan] DFF {} spawned", model);

                    scenes.objects_mut(SceneId::Editor).push(object);
                }

                Ok(Err(error)) => {
                    eprintln!("[vulkan] load DFF {} failed: {error:#}", model);
                }

                Err(_) => {
                    eprintln!("[vulkan] DFF {}: загрузчик завершился panic", model);
                }
            }
        }

        // === Изолированная загрузка AssetPreview ===
        if scene_id == SceneId::AssetPreview {
            let preview_request = pending_asset_preview
                .lock()
                .map_err(|error| anyhow::anyhow!("AssetPreview request queue poisoned: {error}"))?
                .take();

            if let Some(request) = preview_request {
                match request {
                    AssetPreviewRequest::Clear => {
                        clear_asset_preview_scene(&gpu, desc_pool.handle, &mut scenes)?;

                        eprintln!("[vulkan] AssetPreview cleared");
                    }

                    AssetPreviewRequest::Load {
                        gta_root,
                        model,
                        txd_name,
                    } => {
                        match load_asset_preview_object(
                            &gpu,
                            &gta_root,
                            &model,
                            txd_name.as_deref(),
                            all_sets[0],
                            desc_pool.handle,
                            tex_set_layout,
                        ) {
                            Ok(object) => {
                                // Новая модель уже загружена.
                                // Теперь безопасно заменяем предыдущую.
                                clear_asset_preview_scene(&gpu, desc_pool.handle, &mut scenes)?;

                                scenes.objects_mut(SceneId::AssetPreview).push(object);

                                if let Ok(mut camera) = cam.lock() {
                                    camera.fit_preview();
                                }

                                eprintln!("[vulkan] AssetPreview loaded: {}", model);
                            }

                            Err(error) => {
                                eprintln!(
                                    "[vulkan] AssetPreview DFF load failed ({}): {error:#}",
                                    model
                                );
                            }
                        }
                    }
                }
            }
        }

        // === Загрузка текстуры ===
        if let Some(req) = pending.lock().ok().and_then(|mut g| g.take()) {
            let (txd_name, raster_filter) = if let Some(idx) = req.1.find(':') {
                (&req.1[..idx], Some(&req.1[idx + 1..]))
            } else {
                (req.1.as_str(), None)
            };

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                txd_parser::validate_txd_name(txd_name).map_err(|error| anyhow::anyhow!(error))?;

                txd_parser::load_txd_rasters(&req.0, txd_name)
            }));

            match result {
                Ok(Ok(rasters)) => {
                    eprintln!("[vulkan] TXD {}: растров {}", txd_name, rasters.len());
                    let pick = if let Some(filter) = raster_filter {
                        rasters
                            .iter()
                            .find(|r| r.name.to_lowercase() == filter.to_lowercase())
                            .or_else(|| rasters.first())
                    } else {
                        rasters
                            .iter()
                            .find(|r| r.width >= 64 && r.height >= 64)
                            .or_else(|| rasters.first())
                    };
                    if let Some(p) = pick {
                        if let Ok(nt) =
                            texture::create_texture_rgba(&gpu, p.width, p.height, &p.rgba)
                        {
                            unsafe {
                                gpu.device
                                    .device_wait_idle()
                                    .context("wait for GPU before replacing texture")?;
                            }

                            let old = std::mem::replace(&mut cur_tex, nt);

                            write_tex_set(&gpu, all_sets[0], &cur_tex);

                            // Все DescriptorSet больше не ссылаются на старую fallback-текстуру.
                            drop(old);

                            eprintln!(
                                "[vulkan] текстура применена: {} {}x{}",
                                p.name, p.width, p.height
                            );
                        }
                    }
                }
                Ok(Err(e)) => eprintln!("[vulkan] load TXD: {e}"),
                Err(_) => eprintln!("[vulkan] TXD {}: парсер упал", txd_name),
            }
        }

        let cmd = cmds[frame];
        let (view_proj, eye) = {
            let c = cam.lock().unwrap();
            let eye = c.eye();
            let view = Matrix4::look_at_rh(
                Point3::from_vec(eye),
                Point3::new(c.tx, c.ty, c.tz),
                Vector3::new(0.0, 0.0, 1.0),
            );
            let aspect = sc.extent.width as f32 / sc.extent.height.max(1) as f32;
            (
                camera::perspective_vk(60.0f32.to_radians(), aspect, 0.1, 5000.0) * view,
                eye,
            )
        };

        unsafe {
            gpu.device
                .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
            gpu.device
                .begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default())?;
            let clears = [
                vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: [0.13, 0.13, 0.14, 1.0],
                    },
                },
                vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                },
            ];
            gpu.device.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(rp.handle)
                    .framebuffer(fbs[idx as usize])
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent: sc.extent,
                    })
                    .clear_values(&clears),
                vk::SubpassContents::INLINE,
            );
            gpu.device.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: sc.extent.width as f32,
                    height: sc.extent.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            gpu.device.cmd_set_scissor(
                cmd,
                0,
                &[vk::Rect2D {
                    offset: vk::Offset2D::default(),
                    extent: sc.extent,
                }],
            );

            // --- Проход 1: сетка ---
            gpu.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                grid_pipeline.pipeline,
            );
            #[repr(C)]
            struct GridPc {
                inv_vp: [[f32; 4]; 4],
                cam: [f32; 4],
                vp: [f32; 4],
            }
            let gpc = GridPc {
                inv_vp: view_proj.invert().unwrap_or_else(Matrix4::identity).into(),
                cam: [eye.x, eye.y, eye.z, 1.0],
                vp: [sc.extent.width as f32, sc.extent.height as f32, 0.0, 0.0],
            };
            gpu.device.cmd_push_constants(
                cmd,
                grid_pipeline.layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                std::slice::from_raw_parts(&gpc as *const GridPc as *const u8, 96),
            );
            gpu.device.cmd_draw(cmd, 3, 1, 0, 0);

            // --- Проход 2: меши ---
            gpu.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                mesh_pipeline.pipeline,
            );

            #[repr(C)]
            struct MeshPc {
                mvp: [[f32; 4]; 4],
                color: [f32; 4],
            }

            // Тестовый куб существует только в Editor.
            if let Some(cube) = cube.as_ref() {
                let cube_sets = [all_sets[0]];

                gpu.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    mesh_pipeline.layout,
                    0,
                    &cube_sets,
                    &[],
                );

                gpu.device
                    .cmd_bind_vertex_buffers(cmd, 0, &[cube.vbo.buffer], &[0u64]);

                gpu.device
                    .cmd_bind_index_buffer(cmd, cube.ebo.buffer, 0, vk::IndexType::UINT32);

                let angle = t0.elapsed().as_secs_f32() * 0.4;

                let model = Matrix4::from_translation(Vector3::new(0.0, 0.0, 0.5))
                    * Matrix4::from_angle_z(cgmath::Rad(angle))
                    * Matrix4::from_scale(0.5);

                let mpc = MeshPc {
                    mvp: (view_proj * model).into(),
                    color: [1.0, 1.0, 1.0, 1.0],
                };

                gpu.device.cmd_push_constants(
                    cmd,
                    mesh_pipeline.layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80),
                );

                gpu.device
                    .cmd_draw_indexed(cmd, cube.index_count, 1, 0, 0, 0);
            }

            for object in scenes.objects(scene_id) {
                let model = object.world_matrix();

                let mpc = MeshPc {
                    mvp: (view_proj * model).into(),
                    color: [1.0, 1.0, 1.0, 1.0],
                };

                gpu.device.cmd_push_constants(
                    cmd,
                    mesh_pipeline.layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80),
                );

                for geometry in &object.geometries {
                    // Все Submesh используют один Vertex Buffer Geometry.
                    gpu.device.cmd_bind_vertex_buffers(
                        cmd,
                        0,
                        &[geometry.vertex_buffer.buffer],
                        &[0u64],
                    );

                    for submesh in &geometry.submeshes {
                        let sets = [submesh.descriptor_set];

                        gpu.device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            mesh_pipeline.layout,
                            0,
                            &sets,
                            &[],
                        );

                        gpu.device.cmd_bind_index_buffer(
                            cmd,
                            submesh.index_buffer.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );

                        gpu.device
                            .cmd_draw_indexed(cmd, submesh.index_count, 1, 0, 0, 0);
                    }
                }
            }

            gpu.device.cmd_end_render_pass(cmd);
            gpu.device.end_command_buffer(cmd)?;
        }

        let wait_sems = [frame_sync.acquire_sems[frame]];
        let wait_stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let cmd_bufs = [cmd];
        let signal_sems = [sc.render_sems[idx as usize]];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&wait_sems)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(&cmd_bufs)
            .signal_semaphores(&signal_sems);
        unsafe {
            gpu.device
                .queue_submit(gpu.queue, &[submit], frame_sync.fences[frame])?
        };
        let present_sems = [sc.render_sems[idx as usize]];
        let present_swapchains = [sc.swapchain];
        let present_indices = [idx];
        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(&present_sems)
            .swapchains(&present_swapchains)
            .image_indices(&present_indices);
        match unsafe { sc.loader.queue_present(gpu.queue, &present) } {
            Ok(present_suboptimal) => {
                if acquire_suboptimal || present_suboptimal {
                    resized.store(true, Ordering::Relaxed);
                }
            }

            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                resized.store(true, Ordering::Relaxed);
            }

            Err(error) => return Err(error.into()),
        }
        frame = (frame + 1) % FRAMES;
    }

    // Последний кадр мог ещё выполняться на GPU.
    unsafe {
        gpu.device.device_wait_idle()?;
    }

    // DescriptorSet больше не нужны. Освобождаем Pool до завершения функции.
    drop(desc_pool);

    // Остальные ресурсы освобождаются через Drop:
    // frame_sync → command pool → Mesh → Framebuffers → Depth → Swapchain
    // → SceneObject / Texture → Pipeline → RenderPass → Surface → Gpu.

    Ok(())
}
