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
use super::scene::{self, SceneObject};
use super::swapchain;
use super::texture::{self, Texture};

use crate::{dff_parser, txd_parser};

const FRAMES: usize = 2;

pub struct VkHandle {
    pub hwnd: isize,
    stop: Arc<AtomicBool>,
    resized: Arc<AtomicBool>,
    hidden: Arc<AtomicBool>,
    pub pending_tex: Arc<Mutex<Option<(String, String)>>>,
    pub pending_models: Arc<Mutex<Vec<(String, String, [f32; 3])>>>,
    thread: Option<JoinHandle<()>>,
}

pub fn start_on_hwnd(hwnd_val: isize, cam: SharedCam) -> Result<VkHandle> {
    let stop = Arc::new(AtomicBool::new(false));
    let resized = Arc::new(AtomicBool::new(true));
    let pending = Arc::new(Mutex::new(None::<(String, String)>));
    let models = Arc::new(Mutex::new(Vec::<(String, String, [f32; 3])>::new()));
    let hidden = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let resized_c = resized.clone();
    let pending_c = pending.clone();
    let models_c = models.clone();
    let thread = std::thread::Builder::new()
        .name("vk-render".into())
        .spawn(move || {
            let hwnd = HWND(hwnd_val as *mut _);
            if let Err(e) = run_render(hwnd, &stop_c, &resized_c, &cam, &pending_c, &models_c) {
                eprintln!("[vulkan] render loop ended: {e:#}");
            }
        })
        .context("spawn vk-render thread")?;
    Ok(VkHandle {
        hwnd: hwnd_val,
        stop,
        resized,
        pending_tex: pending,
        pending_models: models,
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

pub fn stop(mut h: VkHandle) {
    h.stop.store(true, Ordering::Relaxed);
    unsafe {
        let _ = PostMessageW(HWND(h.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    if let Some(t) = h.thread.take() {
        std::thread::spawn(move || {
            let _ = t.join();
        });
    }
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

fn write_tex_set(gpu: &Gpu, set: vk::DescriptorSet, tex: &Texture) {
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

fn run_render(
    hwnd: HWND,
    stop: &AtomicBool,
    resized: &AtomicBool,
    cam: &Mutex<camera::Camera>,
    pending: &Mutex<Option<(String, String)>>,
    pending_models: &Mutex<Vec<(String, String, [f32; 3])>>,
) -> Result<()> {
    let gpu = init_gpu().context("init_gpu")?;
    let surface = create_surface(&gpu, hwnd.0 as isize).context("create_surface")?;
    let (w, h) = camera::client_size(hwnd);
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
    let (grid_pipeline, grid_layout) = create_grid_pipeline(&gpu.device, rp)?;
    let (mesh_pipeline, mesh_layout, tex_set_layout) = create_mesh_pipeline(&gpu.device, rp)?;

    // Descriptor pool: до 64 сетов
    let desc_pool = unsafe {
        gpu.device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(64)
                .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                .pool_sizes(&[vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .descriptor_count(64)]),
            None,
        )?
    };
    let layouts = [tex_set_layout; 64];
    let alloc_info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(desc_pool)
        .set_layouts(&layouts);
    let all_sets = unsafe { gpu.device.allocate_descriptor_sets(&alloc_info)? };

    let mut cur_tex = texture::create_checkerboard(&gpu, 8)?;
    write_tex_set(&gpu, all_sets[0], &cur_tex);

    let mut objects: Vec<SceneObject> = Vec::new();
    let mut next_set = 1usize;

    let mut sc = swapchain::create_swapchain(&gpu, surface, w, h, vk::SwapchainKHR::null())?;
    let mut depth = swapchain::create_depth(&gpu, sc.extent.width, sc.extent.height)?;
    let mut fbs = create_framebuffers(&gpu.device, rp, &sc.views, depth.view, sc.extent)?;

    let (cv, ci) = mesh::create_cube();
    let cube = Mesh::new(&gpu, &cv, &ci)?;
    eprintln!("[vulkan] cube uploaded, {} indices", cube.index_count);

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
    let t0 = std::time::Instant::now();
    let mut msg = MSG::default();
    eprintln!("[vulkan] loop start");

    while !stop.load(Ordering::Relaxed) {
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
                &gpu, surface, &mut sc, &mut depth, &mut fbs, rp, cw, ch,
            )?;
            continue;
        }
        if unsafe {
            gpu.device
                .wait_for_fences(&[fences[frame]], true, 50_000_000)
        }
        .is_err()
        {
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
                    resized.store(true, Ordering::Relaxed);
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
        unsafe { gpu.device.reset_fences(&[fences[frame]])? };

        // === Загрузка DFF-моделей ===
        let reqs: Vec<(String, String, [f32; 3])> = pending_models
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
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
                    &cur_tex,
                    all_sets[next_set % all_sets.len()],
                    &|g, s, t| write_tex_set(g, s, t),
                )
            }));
            match result {
                Ok(Ok(obj)) => {
                    eprintln!("[vulkan] DFF {} spawned", model);
                    objects.push(obj);
                    next_set += 1;
                }
                Ok(Err(e)) => eprintln!("[vulkan] load DFF: {e}"),
                Err(_) => eprintln!("[vulkan] DFF {}: парсер упал", model),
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
                                let _ = gpu.device.device_wait_idle();
                            }
                            let old = std::mem::replace(&mut cur_tex, nt);
                            write_tex_set(&gpu, all_sets[0], &cur_tex);
                            old.destroy(&gpu);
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
                    .render_pass(rp)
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
            gpu.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, grid_pipeline);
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
                grid_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                std::slice::from_raw_parts(&gpc as *const GridPc as *const u8, 96),
            );
            gpu.device.cmd_draw(cmd, 3, 1, 0, 0);

            // --- Проход 2: меши ---
            gpu.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, mesh_pipeline);
            let cube_sets = [all_sets[0]];
            gpu.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                mesh_layout,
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
            #[repr(C)]
            struct MeshPc {
                mvp: [[f32; 4]; 4],
                color: [f32; 4],
            }
            let mpc = MeshPc {
                mvp: (view_proj * model).into(),
                color: [1.0, 1.0, 1.0, 1.0],
            };
            gpu.device.cmd_push_constants(
                cmd,
                mesh_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80),
            );
            gpu.device
                .cmd_draw_indexed(cmd, cube.index_count, 1, 0, 0, 0);

            for o in &objects {
                let sets = [o.set];
                gpu.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    mesh_layout,
                    0,
                    &sets,
                    &[],
                );
                gpu.device
                    .cmd_bind_vertex_buffers(cmd, 0, &[o.mesh.vbo.buffer], &[0u64]);
                gpu.device
                    .cmd_bind_index_buffer(cmd, o.mesh.ebo.buffer, 0, vk::IndexType::UINT32);
                let m = o.world_matrix();
                let mpc = MeshPc {
                    mvp: (view_proj * m).into(),
                    color: [1.0, 1.0, 1.0, 1.0],
                };
                gpu.device.cmd_push_constants(
                    cmd,
                    mesh_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80),
                );
                gpu.device
                    .cmd_draw_indexed(cmd, o.mesh.index_count, 1, 0, 0, 0);
            }

            gpu.device.cmd_end_render_pass(cmd);
            gpu.device.end_command_buffer(cmd)?;
        }

        let wait_sems = [acquire_sems[frame]];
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
                .queue_submit(gpu.queue, &[submit], fences[frame])?
        };
        let present_sems = [sc.render_sems[idx as usize]];
        let present_swapchains = [sc.swapchain];
        let present_indices = [idx];
        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(&present_sems)
            .swapchains(&present_swapchains)
            .image_indices(&present_indices);
        match unsafe { sc.loader.queue_present(gpu.queue, &present) } {
            Ok(_) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::SUBOPTIMAL_KHR) => {}
            Err(e) => return Err(e.into()),
        }
        frame = (frame + 1) % FRAMES;
    }

    // Очистка
    cube.destroy(&gpu);
    for o in &objects {
        o.mesh.destroy(&gpu);
        if let Some(t) = &o.tex {
            t.destroy(&gpu);
        }
    }
    cur_tex.destroy(&gpu);
    unsafe {
        gpu.device.destroy_descriptor_pool(desc_pool, None);
        gpu.device
            .destroy_descriptor_set_layout(tex_set_layout, None);
        let _ = gpu.device.device_wait_idle();
        for fb in fbs {
            gpu.device.destroy_framebuffer(fb, None);
        }
        swapchain::destroy_depth(&gpu, depth);
        for f in fences {
            gpu.device.destroy_fence(f, None);
        }
        for s in acquire_sems {
            gpu.device.destroy_semaphore(s, None);
        }
        swapchain::destroy_swapchain(&gpu, &mut sc);
        sc.loader.destroy_swapchain(sc.swapchain, None);
        gpu.device.destroy_pipeline(grid_pipeline, None);
        gpu.device.destroy_pipeline_layout(grid_layout, None);
        gpu.device.destroy_pipeline(mesh_pipeline, None);
        gpu.device.destroy_pipeline_layout(mesh_layout, None);
        gpu.device.destroy_render_pass(rp, None);
        gpu.device.destroy_command_pool(pool, None);
        ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance).destroy_surface(surface, None);
        gpu.device.destroy_device(None);
        gpu.instance.destroy_instance(None);
    }
    Ok(())
}
