//! Текстуры: RGBA8 → VkImage (device-local) + view + sampler.
use super::init::{Gpu, StagingBufferLease};
use super::mesh::find_memory_type;
use anyhow::Result;
use std::cell::RefCell;
use std::rc::Rc;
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
    /// Число mip-уровней, созданных для данной текстуры.
    pub mip_levels: u32,
    // Fence удерживает staging и command buffer до завершения копирования.
    upload: RefCell<Option<Rc<PendingTextureUpload<'gpu>>>>,
}

impl Drop for Texture<'_> {
    fn drop(&mut self) {
        // Не освобождаем VkImage, пока upload-команда ещё использует staging.
        if let Some(upload) = self.upload.get_mut().take() {
            unsafe {
                if let Err(error) = upload.gpu.device.wait_for_fences(&[upload.fence], true, u64::MAX) {
                    // Если fence нельзя опросить/дождаться, не освобождаем staging и
                    // command buffer вслепую: сначала выполняем аварийную синхронизацию
                    // устройства. Это редкий fallback только для ошибочного пути Drop.
                    eprintln!("[vulkan] Не удалось дождаться texture upload fence: {error:?}; выполняем device_wait_idle");
                    if let Err(idle_error) = upload.gpu.device.device_wait_idle() {
                        // При потере устройства Vulkan уже не исполняет очередь.
                        // Логируем обе ошибки и продолжаем teardown ресурсов.
                        eprintln!("[vulkan] device_wait_idle при texture Drop завершился ошибкой: {idle_error:?}");
                    }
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

struct UploadCommandBufferGuard<'gpu> {
    gpu: &'gpu Gpu,
    command_buffer: vk::CommandBuffer,
    armed: bool,
}

impl Drop for UploadCommandBufferGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.gpu.free_upload_command_buffer(self.command_buffer);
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
    base_mip_level: u32,
    level_count: u32,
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
                .base_mip_level(base_mip_level)
                .level_count(level_count)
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

/// Незавершённая загрузка удерживает staging и command buffer до upload fence.
struct PendingTextureUpload<'gpu> {
    gpu: &'gpu Gpu,
    fence: vk::Fence,
    command_buffer: vk::CommandBuffer,
    // Один submit может владеть staging нескольких текстур.
    _staging: Vec<StagingBufferLease<'gpu>>,
}

impl Drop for PendingTextureUpload<'_> {
    fn drop(&mut self) {
        self.gpu.free_upload_command_buffer(self.command_buffer);
        unsafe {
            if self.fence != vk::Fence::null() {
                self.gpu.device.destroy_fence(self.fence, None);
            }
        }
    }
}

impl Texture<'_> {
    /// Неблокирующая проверка готовности и освобождение временных ресурсов после fence.
    pub fn is_ready(&self) -> bool {
        let mut upload = self.upload.borrow_mut();
        let Some(pending) = upload.as_ref() else { return true; };
        match unsafe { pending.gpu.device.get_fence_status(pending.fence) } {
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
        unsafe { pending.gpu.device.wait_for_fences(&[pending.fence], true, u64::MAX)?; }
        drop(upload.take());
        Ok(())
    }
}

/// Загружает несколько RGBA-текстур одной GPU-командой и одним fence.
///
/// Все staging allocations и command buffer удерживаются общим Rc до завершения
/// копирования. Это сокращает число queue_submit при загрузке TXD с множеством raster.
pub fn create_textures_rgba_batch_async<'gpu>(
    gpu: &'gpu Gpu,
    entries: &[(u32, u32, Vec<u8>)],
) -> Result<Vec<Texture<'gpu>>> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }

    let format_properties = unsafe {
        gpu.instance.get_physical_device_format_properties(
            gpu.physical_device,
            vk::Format::R8G8B8A8_UNORM,
        )
    };
    let supports_linear_blit = format_properties.optimal_tiling_features.contains(
        vk::FormatFeatureFlags::BLIT_SRC
            | vk::FormatFeatureFlags::BLIT_DST
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
    );

    let mut textures = Vec::with_capacity(entries.len());
    // Смещения всех raster внутри одной общей staging allocation.
    let mut staging_offsets = Vec::with_capacity(entries.len());
    let mut total_staging_size = 0u64;

    // Сначала создаём все изображения и staging. Любая ошибка до submit
    // безопасно освобождает уже созданные ресурсы через Texture::drop и RAII.
    for (width, height, rgba) in entries {
        let w = *width;
        let h = *height;
        if w == 0 || h == 0 {
            anyhow::bail!("Размер Texture не может быть нулевым");
        }
        let expected_size = (w as usize)
            .checked_mul(h as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| anyhow::anyhow!("Переполнение размера Texture"))?;
        if rgba.len() != expected_size {
            anyhow::bail!(
                "Некорректный размер RGBA Texture: ожидалось {} байт, получено {}",
                expected_size,
                rgba.len()
            );
        }

        // RGBA8 занимает кратное четырём число байт: offsets удовлетворяют
        // требованиям Vulkan для buffer-to-image копирования.
        let source_offset = total_staging_size;
        total_staging_size = total_staging_size
            .checked_add(rgba.len() as u64)
            .ok_or_else(|| anyhow::anyhow!("Переполнение общей staging allocation"))?;
        staging_offsets.push(source_offset);

        let mip_levels = if supports_linear_blit {
            (32 - w.max(h).leading_zeros()).max(1)
        } else {
            1
        };
        let mut image_usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED;
        if mip_levels > 1 {
            image_usage |= vk::ImageUsageFlags::TRANSFER_SRC;
        }

        let image = unsafe {
            gpu.device.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .extent(vk::Extent3D { width: w, height: h, depth: 1 })
                    .mip_levels(mip_levels)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(image_usage)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )?
        };

        textures.push(Texture {
            device: &gpu.device,
            image,
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            sampler: vk::Sampler::null(),
            width: w,
            height: h,
            mip_levels,
            upload: RefCell::new(None),
        });
        let texture = textures.last_mut()
            .ok_or_else(|| anyhow::anyhow!("Не удалось сохранить Texture"))?;

        let requirements = unsafe { gpu.device.get_image_memory_requirements(image) };
        let memory_type = find_memory_type(
            gpu,
            requirements.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        let memory = unsafe {
            gpu.device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(memory_type),
                None,
            )?
        };
        texture.memory = memory;
        unsafe { gpu.device.bind_image_memory(image, memory, 0)?; }

    }

    // Одна allocation, одно отображение памяти и одна серия CPU-копирований
    // вместо отдельного staging buffer/map/unmap для каждого raster в TXD.
    let staging = gpu.acquire_staging_buffer(total_staging_size)?;
    if staging.capacity() < total_staging_size {
        anyhow::bail!(
            "Staging allocation меньше запрошенного размера: {} < {}",
            staging.capacity(),
            total_staging_size
        );
    }
    unsafe {
        let ptr = gpu.device.map_memory(
            staging.memory(),
            0,
            total_staging_size,
            vk::MemoryMapFlags::empty(),
        )?;
        let destination = ptr as *mut u8;
        for ((_, _, rgba), source_offset) in entries.iter().zip(staging_offsets.iter()) {
            std::ptr::copy_nonoverlapping(
                rgba.as_ptr(),
                destination.add(*source_offset as usize),
                rgba.len(),
            );
        }
        gpu.device.unmap_memory(staging.memory());
    }

    let command_buffer = gpu.allocate_upload_command_buffer()?;
    let mut command_guard = UploadCommandBufferGuard {
        gpu,
        command_buffer,
        armed: true,
    };

    unsafe {
        gpu.device.begin_command_buffer(
            command_buffer,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )?;

        // Все texture copies и mipmap blits читают общую staging allocation
        // и записываются в один command buffer.
        for (texture, source_offset) in textures.iter().zip(staging_offsets.iter()) {
            let image = texture.image;
            let w = texture.width;
            let h = texture.height;
            let mip_levels = texture.mip_levels;

            image_barrier(
                gpu,
                command_buffer,
                image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                0,
                mip_levels,
            );

            let region = vk::BufferImageCopy::default()
                .buffer_offset(*source_offset)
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
                .image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
            gpu.device.cmd_copy_buffer_to_image(
                command_buffer,
                staging.buffer(),
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );

            if mip_levels > 1 {
                let mut mip_width = w as i32;
                let mut mip_height = h as i32;

                for level in 1..mip_levels {
                    image_barrier(
                        gpu,
                        command_buffer,
                        image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::TRANSFER_READ,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::PipelineStageFlags::TRANSFER,
                        level - 1,
                        1,
                    );

                    let next_width = (mip_width / 2).max(1);
                    let next_height = (mip_height / 2).max(1);
                    let blit = [vk::ImageBlit::default()
                        .src_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .mip_level(level - 1)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                        .src_offsets([
                            vk::Offset3D::default(),
                            vk::Offset3D { x: mip_width, y: mip_height, z: 1 },
                        ])
                        .dst_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .mip_level(level)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                        .dst_offsets([
                            vk::Offset3D::default(),
                            vk::Offset3D { x: next_width, y: next_height, z: 1 },
                        ])];

                    gpu.device.cmd_blit_image(
                        command_buffer,
                        image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &blit,
                        vk::Filter::LINEAR,
                    );

                    image_barrier(
                        gpu,
                        command_buffer,
                        image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        vk::AccessFlags::TRANSFER_READ,
                        vk::AccessFlags::SHADER_READ,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::PipelineStageFlags::FRAGMENT_SHADER,
                        level - 1,
                        1,
                    );

                    mip_width = next_width;
                    mip_height = next_height;
                }

                image_barrier(
                    gpu,
                    command_buffer,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::SHADER_READ,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    mip_levels - 1,
                    1,
                );
            } else {
                image_barrier(
                    gpu,
                    command_buffer,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::SHADER_READ,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    0,
                    1,
                );
            }
        }

        gpu.device.end_command_buffer(command_buffer)?;
    }

    // View и sampler создаются до submit: после успешной отправки остаётся
    // только установка общего владельца fence, то есть нет частичного commit.
    for texture in &mut textures {
        texture.view = unsafe {
            gpu.device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(texture.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(texture.mip_levels)
                            .base_array_layer(0)
                            .layer_count(1),
                    ),
                None,
            )?
        };
        texture.sampler = unsafe {
            gpu.device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .address_mode_u(vk::SamplerAddressMode::REPEAT)
                    .address_mode_v(vk::SamplerAddressMode::REPEAT)
                    .address_mode_w(vk::SamplerAddressMode::REPEAT)
                    .anisotropy_enable(false)
                    .max_anisotropy(1.0)
                    .compare_enable(false)
                    .compare_op(vk::CompareOp::ALWAYS)
                    .min_lod(0.0)
                    .max_lod((texture.mip_levels - 1) as f32)
                    .border_color(vk::BorderColor::INT_OPAQUE_BLACK)
                    .unnormalized_coordinates(false),
                None,
            )?
        };
    }

    let fence = unsafe { gpu.device.create_fence(&vk::FenceCreateInfo::default(), None)? };
    let commands = [command_buffer];
    let submits = [vk::SubmitInfo::default().command_buffers(&commands)];
    if let Err(error) = gpu.queue_submit(&submits, fence) {
        unsafe { gpu.device.destroy_fence(fence, None); }
        return Err(error.into());
    }

    command_guard.armed = false;
    let pending = Rc::new(PendingTextureUpload {
        gpu,
        fence,
        command_buffer,
        _staging: vec![staging],
    });
    for texture in &textures {
        texture.upload.replace(Some(Rc::clone(&pending)));
    }

    Ok(textures)
}

/// Совместимый single-texture API: использует тот же batch-путь с одним элементом.
pub fn create_texture_rgba_async<'gpu>(
    gpu: &'gpu Gpu,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<Texture<'gpu>> {
    let mut textures = create_textures_rgba_batch_async(gpu, &[(w, h, rgba.to_vec())])?;
    textures.pop().ok_or_else(|| anyhow::anyhow!("Batch загрузки не вернул Texture"))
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
