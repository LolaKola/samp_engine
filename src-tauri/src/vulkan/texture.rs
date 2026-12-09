//! Текстуры: RGBA8 → VkImage (device-local) + view + sampler.
use super::init::Gpu;
use super::mesh::{create_buffer, find_memory_type};
use anyhow::Result;
use ash::vk;

pub struct Texture {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    pub sampler: vk::Sampler,
    #[allow(dead_code)] // Метаданные текстуры для будущего редактора.
    pub width: u32,

    #[allow(dead_code)] // Метаданные текстуры для будущего редактора.
    pub height: u32,
}

// Барьер через device (выносится отдельно, т.к. нужен device)
fn image_barrier(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_a: vk::AccessFlags,
    dst_a: vk::AccessFlags,
    src_s: vk::PipelineStageFlags,
    dst_s: vk::PipelineStageFlags,
) {
    let b = vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .base_mip_level(0)
                .level_count(1)
                .base_array_layer(0)
                .layer_count(1),
        )
        .src_access_mask(src_a)
        .dst_access_mask(dst_a);
    let bs = [b];
    unsafe {
        gpu.device.cmd_pipeline_barrier(
            cmd,
            src_s,
            dst_s,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &bs,
        );
    }
}

/// Загрузка RGBA8-данных в текстуру GPU
pub fn create_texture_rgba(gpu: &Gpu, w: u32, h: u32, rgba: &[u8]) -> Result<Texture> {
    // Image в device-local памяти
    let image = unsafe {
        gpu.device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )?
    };
    let req = unsafe { gpu.device.get_image_memory_requirements(image) };
    let mt = find_memory_type(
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

    // Staging-буфер с пикселями
    let staging = create_buffer(
        gpu,
        rgba.len() as u64,
        vk::BufferUsageFlags::TRANSFER_SRC,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    unsafe {
        let ptr = gpu.device.map_memory(
            staging.memory,
            0,
            rgba.len() as u64,
            vk::MemoryMapFlags::empty(),
        )?;
        std::ptr::copy_nonoverlapping(rgba.as_ptr(), ptr as *mut u8, rgba.len());
        gpu.device.unmap_memory(staging.memory);
    }

    // One-time commands: UNDEFINED → TRANSFER_DST → copy → SHADER_READ_ONLY
    let pool = unsafe {
        gpu.device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(gpu.queue_family)
                .flags(vk::CommandPoolCreateFlags::TRANSIENT),
            None,
        )?
    };
    let cmd = unsafe {
        gpu.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        )?
    }[0];
    unsafe {
        gpu.device.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )?;
        image_barrier(
            gpu,
            cmd,
            image,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::AccessFlags::empty(),
            vk::AccessFlags::TRANSFER_WRITE,
            vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::TRANSFER,
        );
        let region = vk::BufferImageCopy::default()
            .buffer_offset(0)
            .buffer_row_length(0)
            .buffer_image_height(0)
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .mip_level(0)
                    .base_array_layer(0)
                    .layer_count(1),
            )
            .image_offset(vk::Offset3D::default())
            .image_extent(vk::Extent3D {
                width: w,
                height: h,
                depth: 1,
            });
        gpu.device.cmd_copy_buffer_to_image(
            cmd,
            staging.buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &[region],
        );
        image_barrier(
            gpu,
            cmd,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::TRANSFER_WRITE,
            vk::AccessFlags::SHADER_READ,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::FRAGMENT_SHADER,
        );

        gpu.device.end_command_buffer(cmd)?;
        let cmd_bufs = [cmd];
        let submits = [vk::SubmitInfo::default().command_buffers(&cmd_bufs)];
        gpu.device
            .queue_submit(gpu.queue, &submits, vk::Fence::null())?;

        gpu.device.queue_wait_idle(gpu.queue)?;
        gpu.device.free_command_buffers(pool, &[cmd]);
        gpu.device.destroy_command_pool(pool, None);
        gpu.device.destroy_buffer(staging.buffer, None);
        gpu.device.free_memory(staging.memory, None);
    }

    let view = unsafe {
        gpu.device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                ),
            None,
        )?
    };
    let sampler = unsafe {
        gpu.device.create_sampler(
            &vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(vk::SamplerAddressMode::REPEAT)
                .address_mode_v(vk::SamplerAddressMode::REPEAT)
                .address_mode_w(vk::SamplerAddressMode::REPEAT)
                .anisotropy_enable(false)
                .max_anisotropy(1.0)
                .compare_enable(false)
                .compare_op(vk::CompareOp::ALWAYS)
                .min_lod(0.0)
                .max_lod(0.0)
                .border_color(vk::BorderColor::INT_OPAQUE_BLACK)
                .unnormalized_coordinates(false),
            None,
        )?
    };
    Ok(Texture {
        image,
        memory,
        view,
        sampler,
        width: w,
        height: h,
    })
}

/// Процедурная «шахматка» — заглушка, пока текстура не загружена (сразу видно UV)
pub fn create_checkerboard(gpu: &Gpu, cells: u32) -> Result<Texture> {
    let size = 256u32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    let cell = (size / cells.max(1)).max(1);
    for y in 0..size {
        for x in 0..size {
            let on = ((x / cell) + (y / cell)) % 2 == 0;
            let o = ((y * size + x) * 4) as usize;
            px[o] = if on { 210 } else { 55 };
            px[o + 1] = if on { 120 } else { 60 };
            px[o + 2] = if on { 40 } else { 70 };
            px[o + 3] = 255;
        }
    }
    create_texture_rgba(gpu, size, size, &px)
}

impl Texture {
    pub fn destroy(&self, gpu: &Gpu) {
        unsafe {
            gpu.device.destroy_sampler(self.sampler, None);
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}
