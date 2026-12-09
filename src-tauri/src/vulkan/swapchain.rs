//! Swapchain, depth buffer, framebuffers.
use super::init::Gpu;
use super::mesh;
use super::render_pass::{create_framebuffers, create_render_pass};
use anyhow::{Context, Result};
use ash::vk;

pub struct SwapState {
    pub loader: ash::khr::swapchain::Device,
    pub swapchain: vk::SwapchainKHR,
    pub views: Vec<vk::ImageView>,
    pub extent: vk::Extent2D,
    pub render_sems: Vec<vk::Semaphore>,
    pub images_in_flight: Vec<vk::Fence>,
}

pub fn create_swapchain(
    gpu: &Gpu,
    surface: vk::SurfaceKHR,
    w: u32,
    h: u32,
    old: vk::SwapchainKHR,
) -> Result<SwapState> {
    let sl = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);
    let caps =
        unsafe { sl.get_physical_device_surface_capabilities(gpu.physical_device, surface)? };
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
            .clamp(
                caps.min_image_extent.width,
                caps.max_image_extent.width.max(1),
            )
            .max(1),
        height: h
            .clamp(
                caps.min_image_extent.height,
                caps.max_image_extent.height.max(1),
            )
            .max(1),
    };
    let count = (caps.min_image_count + 1).min(if caps.max_image_count == 0 {
        8
    } else {
        caps.max_image_count
    });
    let loader = ash::khr::swapchain::Device::new(&gpu.instance, &gpu.device);
    let ci = vk::SwapchainCreateInfoKHR::default()
        .min_image_count(count)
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
        .old_swapchain(old)
        .surface(surface);
    let swapchain = unsafe { loader.create_swapchain(&ci, None)? };
    if old != vk::SwapchainKHR::null() {
        unsafe { loader.destroy_swapchain(old, None) };
    }
    let images = unsafe { loader.get_swapchain_images(swapchain)? };
    let mut views = Vec::with_capacity(images.len());
    for img in &images {
        views.push(unsafe {
            gpu.device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(*img)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format.format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    ),
                None,
            )?
        });
    }
    let mut render_sems = Vec::new();
    for _ in &images {
        render_sems.push(unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        });
    }
    Ok(SwapState {
        loader,
        swapchain,
        views,
        extent,
        render_sems,
        images_in_flight: vec![vk::Fence::null(); images.len()],
    })
}

pub fn destroy_swapchain(gpu: &Gpu, sc: &mut SwapState) {
    unsafe {
        let _ = gpu.device.device_wait_idle();
        for s in sc.render_sems.drain(..) {
            gpu.device.destroy_semaphore(s, None);
        }
        for v in sc.views.drain(..) {
            gpu.device.destroy_image_view(v, None);
        }
    }
}

pub struct Depth {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

pub fn create_depth(gpu: &Gpu, w: u32, h: u32) -> Result<Depth> {
    let image = unsafe {
        gpu.device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(vk::Format::D32_SFLOAT)
                .extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )?
    };
    let req = unsafe { gpu.device.get_image_memory_requirements(image) };
    let mt = mesh::find_memory_type(
        gpu,
        req.memory_type_bits,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let memory = unsafe {
        gpu.device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(mt),
            None,
        )?
    };
    unsafe { gpu.device.bind_image_memory(image, memory, 0)? };
    let view = unsafe {
        gpu.device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(vk::Format::D32_SFLOAT)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::DEPTH)
                        .level_count(1)
                        .layer_count(1),
                ),
            None,
        )?
    };
    Ok(Depth {
        image,
        memory,
        view,
    })
}

pub fn destroy_depth(gpu: &Gpu, d: Depth) {
    unsafe {
        gpu.device.destroy_image_view(d.view, None);
        gpu.device.destroy_image(d.image, None);
        gpu.device.free_memory(d.memory, None);
    }
}

pub fn recreate_swapchain(
    gpu: &Gpu,
    surface: vk::SurfaceKHR,
    sc: &mut SwapState,
    depth: &mut Depth,
    fbs: &mut Vec<vk::Framebuffer>,
    rp: vk::RenderPass,
    w: u32,
    h: u32,
) -> Result<()> {
    unsafe {
        let _ = gpu.device.device_wait_idle();
    }
    let old = sc.swapchain;
    destroy_swapchain(gpu, sc);
    *sc = create_swapchain(gpu, surface, w, h, old)?;
    for fb in fbs.drain(..) {
        unsafe {
            gpu.device.destroy_framebuffer(fb, None);
        }
    }
    destroy_depth(
        gpu,
        std::mem::replace(depth, create_depth(gpu, sc.extent.width, sc.extent.height)?),
    );
    *fbs = create_framebuffers(&gpu.device, rp, &sc.views, depth.view, sc.extent)?;
    Ok(())
}
