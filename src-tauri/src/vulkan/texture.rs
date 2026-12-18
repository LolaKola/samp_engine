//! Текстуры: RGBA8 → VkImage (device-local) + view + sampler.
use super::init::Gpu;
use super::mesh::{create_buffer, find_memory_type};
use anyhow::Result;
use std::cell::RefCell;
use ash::vk;

pub struct Texture<'gpu> {
    device: &'gpu ash::Device,
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    pub sampler: vk::Sampler,

    #[allow(dead_code)]
    pub width: u32,

    #[allow(dead_code)]
    pub height: u32,
    // Fence удерживает staging и command pool до завершения копирования.
    upload: RefCell<Option<PendingTextureUpload<'gpu>>>,
}

impl Drop for Texture<'_> {
    fn drop(&mut self) {
        // Не освобождаем VkImage, пока upload-команда ещё использует staging.
        if let Some(upload) = self.upload.get_mut().take() {
            unsafe {
                if let Err(error) = upload.device.wait_for_fences(&[upload.fence], true, u64::MAX) {
                    eprintln!("[vulkan] Не удалось дождаться texture upload при Drop: {error:?}");
                }
            }
            drop(upload);
        }
        unsafe {
            if self.sampler != vk::Sampler::null() { self.device.destroy_sampler(self.sampler, None); }
            if self.view != vk::ImageView::null() { self.device.destroy_image_view(self.view, None); }
            if self.image != vk::Image::null() { self.device.destroy_image(self.image, None); }
            if self.memory != vk::DeviceMemory::null() { self.device.free_memory(self.memory, None); }
        }
    }
}

struct CommandPoolGuard<'gpu> {
    device: &'gpu ash::Device,
    pool: vk::CommandPool,
}

impl Drop for CommandPoolGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_command_pool(self.pool, None);
        }
    }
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

/// Незавершённая загрузка: staging и command pool живут до upload fence.
struct PendingTextureUpload<'gpu> {
    device: &'gpu ash::Device,
    fence: vk::Fence,
    command_pool: vk::CommandPool,
    _staging: super::mesh::GpuBuffer<'gpu>,
}

impl Drop for PendingTextureUpload<'_> {
    fn drop(&mut self) {
        unsafe {
            if self.fence != vk::Fence::null() { self.device.destroy_fence(self.fence, None); }
            if self.command_pool != vk::CommandPool::null() { self.device.destroy_command_pool(self.command_pool, None); }
        }
    }
}

impl Texture<'_> {
    /// Неблокирующая проверка готовности и освобождение временных ресурсов после fence.
    pub fn is_ready(&self) -> bool {
        let mut upload = self.upload.borrow_mut();
        let Some(pending) = upload.as_ref() else { return true; };
        match unsafe { pending.device.get_fence_status(pending.fence) } {
            Ok(true) => { drop(upload.take()); true }
            Ok(false) => false,
            Err(error) => {
                eprintln!("[vulkan] Не удалось проверить texture upload fence: {error:?}");
                false
            }
        }
    }

    fn wait_until_ready(&self) -> Result<()> {
        let mut upload = self.upload.borrow_mut();
        let Some(pending) = upload.as_ref() else { return Ok(()); };
        unsafe { pending.device.wait_for_fences(&[pending.fence], true, u64::MAX)?; }
        drop(upload.take());
        Ok(())
    }
}

/// Запускает GPU upload отдельным submit. Функция не ждёт завершения очереди.
pub fn create_texture_rgba_async<'gpu>(
    gpu: &'gpu Gpu,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<Texture<'gpu>> {
    if w == 0 || h == 0 { anyhow::bail!("Размер Texture не может быть нулевым"); }
    let expected_size = (w as usize).checked_mul(h as usize).and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| anyhow::anyhow!("Переполнение размера Texture"))?;
    if rgba.len() != expected_size {
        anyhow::bail!("Некорректный размер RGBA Texture: ожидалось {} байт, получено {}", expected_size, rgba.len());
    }

    let image = unsafe {
        gpu.device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .extent(vk::Extent3D { width: w, height: h, depth: 1 })
                .mip_levels(1).array_layers(1).samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )?
    };
    let mut texture = Texture {
        device: &gpu.device, image, memory: vk::DeviceMemory::null(),
        view: vk::ImageView::null(), sampler: vk::Sampler::null(),
        width: w, height: h, upload: RefCell::new(None),
    };

    let requirements = unsafe { gpu.device.get_image_memory_requirements(image) };
    let memory_type = find_memory_type(gpu, requirements.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
    let memory = unsafe {
        gpu.device.allocate_memory(
            &vk::MemoryAllocateInfo::default().allocation_size(requirements.size).memory_type_index(memory_type),
            None,
        )?
    };
    texture.memory = memory;
    unsafe { gpu.device.bind_image_memory(image, memory, 0)?; }

    // Staging удерживается PendingTextureUpload до сигнала fence.
    let staging = create_buffer(
        gpu, rgba.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    unsafe {
        let ptr = gpu.device.map_memory(staging.memory, 0, rgba.len() as u64, vk::MemoryMapFlags::empty())?;
        std::ptr::copy_nonoverlapping(rgba.as_ptr(), ptr as *mut u8, rgba.len());
        gpu.device.unmap_memory(staging.memory);
    }

    let command_pool = unsafe {
        gpu.device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(gpu.queue_family)
                .flags(vk::CommandPoolCreateFlags::TRANSIENT),
            None,
        )?
    };
    let pool_guard = CommandPoolGuard { device: &gpu.device, pool: command_pool };
    let allocated = unsafe {
        gpu.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default().command_pool(command_pool)
                .level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(1),
        )?
    };
    let cmd = *allocated.first().ok_or_else(|| anyhow::anyhow!("Не удалось выделить texture upload command buffer"))?;

    unsafe {
        gpu.device.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT))?;
        image_barrier(gpu, cmd, image, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE,
            vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER);
        let region = vk::BufferImageCopy::default().buffer_offset(0).buffer_row_length(0).buffer_image_height(0)
            .image_subresource(vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(0).base_array_layer(0).layer_count(1))
            .image_offset(vk::Offset3D::default()).image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
        gpu.device.cmd_copy_buffer_to_image(cmd, staging.buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region]);
        image_barrier(gpu, cmd, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ,
            vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER);
        gpu.device.end_command_buffer(cmd)?;
    }

    let fence = unsafe { gpu.device.create_fence(&vk::FenceCreateInfo::default(), None)? };
    let commands = [cmd];
    let submits = [vk::SubmitInfo::default().command_buffers(&commands)];
    if let Err(error) = unsafe { gpu.device.queue_submit(gpu.queue, &submits, fence) } {
        unsafe { gpu.device.destroy_fence(fence, None); }
        return Err(error.into());
    }

    // Передаём временные ресурсы владельцу Texture после успешного submit.
    std::mem::forget(pool_guard);
    texture.upload.replace(Some(PendingTextureUpload {
        device: &gpu.device, fence, command_pool, _staging: staging,
    }));

    texture.view = unsafe {
        gpu.device.create_image_view(
            &vk::ImageViewCreateInfo::default().image(image).view_type(vk::ImageViewType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .subresource_range(vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1)),
            None,
        )?
    };
    texture.sampler = unsafe {
        gpu.device.create_sampler(
            &vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR).min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(vk::SamplerAddressMode::REPEAT)
                .address_mode_v(vk::SamplerAddressMode::REPEAT)
                .address_mode_w(vk::SamplerAddressMode::REPEAT)
                .anisotropy_enable(false).max_anisotropy(1.0)
                .compare_enable(false).compare_op(vk::CompareOp::ALWAYS)
                .min_lod(0.0).max_lod(0.0)
                .border_color(vk::BorderColor::INT_OPAQUE_BLACK).unnormalized_coordinates(false),
            None,
        )?
    };
    Ok(texture)
}

/// Синхронный путь для fallback и служебных текстур, которым нужно быть готовы сразу.
pub fn create_texture_rgba<'gpu>(gpu: &'gpu Gpu, w: u32, h: u32, rgba: &[u8]) -> Result<Texture<'gpu>> {
    let texture = create_texture_rgba_async(gpu, w, h, rgba)?;
    texture.wait_until_ready()?;
    Ok(texture)
}

/// Процедурная «шахматка» — заглушка, пока текстура не загружена (сразу видно UV)
pub fn create_checkerboard<'gpu>(gpu: &'gpu Gpu, cells: u32) -> Result<Texture<'gpu>> {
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
