//! Swapchain, depth buffer, framebuffers.
use super::init::Gpu;
use super::mesh;
use super::render_pass::{create_framebuffers, FramebufferSet};
use anyhow::Result;
use ash::vk;

pub struct SwapState<'device> {
    device: &'device ash::Device,
    pub loader: ash::khr::swapchain::Device,
    pub swapchain: vk::SwapchainKHR,
    pub views: Vec<vk::ImageView>,
    pub extent: vk::Extent2D,
    pub render_sems: Vec<vk::Semaphore>,
    pub images_in_flight: Vec<vk::Fence>,
}

impl Drop for SwapState<'_> {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = self.device.device_wait_idle() {
                eprintln!("[vulkan] swapchain wait idle failed: {error:?}");
            }

            for semaphore in self.render_sems.drain(..) {
                self.device.destroy_semaphore(semaphore, None);
            }

            // ImageView уничтожаются до Swapchain.
            for view in self.views.drain(..) {
                self.device.destroy_image_view(view, None);
            }

            if self.swapchain != vk::SwapchainKHR::null() {
                self.loader.destroy_swapchain(self.swapchain, None);
            }
        }
    }
}

pub fn create_swapchain<'device>(
    gpu: &'device Gpu,
    surface: vk::SurfaceKHR,
    w: u32,
    h: u32,
    old: vk::SwapchainKHR,
) -> Result<SwapState<'device>> {
    let surface_loader = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);

    let caps = unsafe {
        surface_loader.get_physical_device_surface_capabilities(gpu.physical_device, surface)?
    };

    let formats = unsafe {
        surface_loader.get_physical_device_surface_formats(gpu.physical_device, surface)?
    };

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

    let create_info = vk::SwapchainCreateInfoKHR::default()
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

    let swapchain = unsafe { loader.create_swapchain(&create_info, None)? };

    // Сразу передаём Swapchain RAII-владельцу.
    // Если любое следующее действие завершится ошибкой, он будет уничтожен.
    let mut state = SwapState {
        device: &gpu.device,
        loader,
        swapchain,
        views: Vec::new(),
        extent,
        render_sems: Vec::new(),
        images_in_flight: Vec::new(),
    };

    let images = unsafe { state.loader.get_swapchain_images(state.swapchain)? };

    state.images_in_flight = vec![vk::Fence::null(); images.len()];

    for image in &images {
        let view_info = vk::ImageViewCreateInfo::default()
            .image(*image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format.format)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1),
            );

        let view = unsafe { gpu.device.create_image_view(&view_info, None)? };

        state.views.push(view);
    }

    for _ in &images {
        let semaphore = unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        };

        state.render_sems.push(semaphore);
    }

    Ok(state)
}

pub struct Depth<'device> {
    device: &'device ash::Device,
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

impl Drop for Depth<'_> {
    fn drop(&mut self) {
        unsafe {
            if self.view != vk::ImageView::null() {
                self.device.destroy_image_view(self.view, None);
            }

            if self.image != vk::Image::null() {
                self.device.destroy_image(self.image, None);
            }

            if self.memory != vk::DeviceMemory::null() {
                self.device.free_memory(self.memory, None);
            }
        }
    }
}

pub fn create_depth<'device>(gpu: &'device Gpu, w: u32, h: u32) -> Result<Depth<'device>> {
    if w == 0 || h == 0 {
        anyhow::bail!("Depth extent cannot be zero");
    }

    let mut depth = Depth {
        device: &gpu.device,
        image: vk::Image::null(),
        memory: vk::DeviceMemory::null(),
        view: vk::ImageView::null(),
    };

    depth.image = unsafe {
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

    let requirements = unsafe { gpu.device.get_image_memory_requirements(depth.image) };

    let memory_type = mesh::find_memory_type(
        gpu,
        requirements.memory_type_bits,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;

    depth.memory = unsafe {
        gpu.device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        )?
    };

    unsafe {
        gpu.device.bind_image_memory(depth.image, depth.memory, 0)?;
    }

    depth.view = unsafe {
        gpu.device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(depth.image)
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

    Ok(depth)
}

pub fn recreate_swapchain<'device>(
    gpu: &'device Gpu,
    surface: vk::SurfaceKHR,
    sc: &mut SwapState<'device>,
    depth: &mut Depth<'device>,
    fbs: &mut FramebufferSet<'device>,
    rp: vk::RenderPass,
    w: u32,
    h: u32,
) -> Result<()> {
    unsafe {
        gpu.device.device_wait_idle()?;
    }

    // Framebuffer используют старые ImageView и Depth View.
    // Поэтому уничтожаем их ПЕРВЫМИ.
    fbs.clear();

    // Создаём новый Swapchain, передавая текущий как oldSwapchain.
    let next_sc = create_swapchain(gpu, surface, w, h, sc.swapchain)?;

    let next_depth = create_depth(gpu, next_sc.extent.width, next_sc.extent.height)?;

    let next_fbs = create_framebuffers(
        &gpu.device,
        rp,
        &next_sc.views,
        next_depth.view,
        next_sc.extent,
    )?;

    // Старые ресурсы освобождаются при замене.
    // Старый FramebufferSet уже очищен выше.
    *sc = next_sc;
    *depth = next_depth;
    *fbs = next_fbs;

    Ok(())
}
