//! Меши: вершины/индексы + staging-загрузка в device-local память.
use crate::vulkan::init::{Gpu, StagingBufferLease};
use anyhow::Result;
use ash::vk;
use std::cell::RefCell;
use std::rc::Rc;

/// Вершина: позиция + UV (20 байт)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
}

impl Vertex {
    pub fn binding_description() -> vk::VertexInputBindingDescription {
        vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(std::mem::size_of::<Self>() as u32)
            .input_rate(vk::VertexInputRate::VERTEX)
    }
    pub fn attribute_descriptions() -> [vk::VertexInputAttributeDescription; 2] {
        [
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(0)
                .format(vk::Format::R32G32B32_SFLOAT)
                .offset(0),
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(1)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(12),
        ]
    }
}

pub struct GpuBuffer<'gpu> {
    device: &'gpu ash::Device,
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
    upload: RefCell<Option<Rc<PendingBufferUpload<'gpu>>>>,
}

impl Drop for GpuBuffer<'_> {
    fn drop(&mut self) {
        if let Some(upload) = self.upload.get_mut().take() {
            unsafe { if let Err(error) = upload.gpu.device.wait_for_fences(&[upload.fence], true, u64::MAX) { eprintln!("[vulkan] Не удалось дождаться mesh upload при Drop: {error:?}"); } }
            drop(upload);
        }
        unsafe {
            if self.buffer != vk::Buffer::null() {
                self.device.destroy_buffer(self.buffer, None);
            }

            if self.memory != vk::DeviceMemory::null() {
                self.device.free_memory(self.memory, None);
            }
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

struct PendingBufferUpload<'gpu> {
    gpu: &'gpu Gpu,
    fence: vk::Fence,
    command_buffer: vk::CommandBuffer,
    _staging: Vec<StagingBufferLease<'gpu>>,
}

impl Drop for PendingBufferUpload<'_> {
    fn drop(&mut self) {
        self.gpu.free_upload_command_buffer(self.command_buffer);
        unsafe {
            self.gpu.device.destroy_fence(self.fence, None);
        }
    }
}
impl GpuBuffer<'_> {
    pub fn is_ready(&self) -> bool {
        let mut upload = self.upload.borrow_mut();
        let Some(pending) = upload.as_ref() else { return true; };
        match unsafe { pending.gpu.device.get_fence_status(pending.fence) } {
            Ok(true) => { drop(upload.take()); true },
            Ok(false) => false,
            Err(error) => { eprintln!("[vulkan] Не удалось проверить mesh upload fence: {error:?}"); false }
        }
    }
}

pub fn find_memory_type(
    gpu: &Gpu,
    type_filter: u32,
    props: vk::MemoryPropertyFlags,
) -> Result<u32> {
    let mem_props = unsafe {
        gpu.instance
            .get_physical_device_memory_properties(gpu.physical_device)
    };
    for i in 0..mem_props.memory_type_count {
        if (type_filter & (1 << i)) != 0
            && mem_props.memory_types[i as usize]
                .property_flags
                .contains(props)
        {
            return Ok(i);
        }
    }
    anyhow::bail!("Не найден тип памяти")
}

pub fn create_buffer<'gpu>(
    gpu: &'gpu Gpu,
    size: u64,
    usage: vk::BufferUsageFlags,
    props: vk::MemoryPropertyFlags,
) -> Result<GpuBuffer<'gpu>> {
    if size == 0 {
        anyhow::bail!("Размер GPU Buffer не может быть нулевым");
    }

    let buffer = unsafe {
        gpu.device.create_buffer(
            &vk::BufferCreateInfo::default()
                .size(size)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE),
            None,
        )?
    };

    // Сразу передаём созданный Buffer владельцу.
    // Любая последующая ошибка автоматически его освободит.
    let mut resource = GpuBuffer {
        device: &gpu.device,
        buffer,
        memory: vk::DeviceMemory::null(),
        upload: RefCell::new(None),
    };

    let requirements = unsafe { gpu.device.get_buffer_memory_requirements(buffer) };

    let memory_type = find_memory_type(gpu, requirements.memory_type_bits, props)?;

    let memory = unsafe {
        gpu.device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        )?
    };

    resource.memory = memory;

    unsafe {
        gpu.device.bind_buffer_memory(buffer, memory, 0)?;
    }

    Ok(resource)
}

/// Готовит одну или несколько staging allocations и записывает их копирование
/// в единый command buffer. Один fence управляет временем жизни всей batch.
///
/// Это уменьшает число queue_submit для каждого Mesh: VBO и EBO загружаются
/// одним submit, а staging allocations освобождаются только после общего fence.
fn create_buffers_with_data<'gpu>(
    gpu: &'gpu Gpu,
    entries: &[(&[u8], vk::BufferUsageFlags)],
) -> Result<Vec<GpuBuffer<'gpu>>> {
    if entries.is_empty() {
        anyhow::bail!("Upload batch не может быть пустым");
    }

    let mut staging_buffers = Vec::with_capacity(entries.len());
    let mut destinations = Vec::with_capacity(entries.len());

    // Сначала полностью подготавливаем staging и destination resources.
    // Если любая операция завершится ошибкой, RAII освободит уже созданные ресурсы.
    for (data, usage) in entries {
        if data.is_empty() {
            anyhow::bail!("Upload batch не принимает пустые буферы");
        }

        let staging = gpu.acquire_staging_buffer(data.len() as u64)?;
        unsafe {
            let ptr = gpu.device.map_memory(
                staging.memory(),
                0,
                data.len() as u64,
                vk::MemoryMapFlags::empty(),
            )?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
            gpu.device.unmap_memory(staging.memory());
        }

        let destination = create_buffer(
            gpu,
            data.len() as u64,
            *usage | vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;

        staging_buffers.push(staging);
        destinations.push(destination);
    }

    // Все копирования VBO/EBO попадают в один command buffer.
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

        for ((data, _), (staging, destination)) in
            entries.iter().zip(staging_buffers.iter().zip(destinations.iter()))
        {
            let region = [vk::BufferCopy::default().size(data.len() as u64)];
            gpu.device.cmd_copy_buffer(
                command_buffer,
                staging.buffer(),
                destination.buffer,
                &region,
            );
        }

        gpu.device.end_command_buffer(command_buffer)?;
    }

    let fence = unsafe {
        gpu.device.create_fence(&vk::FenceCreateInfo::default(), None)?
    };
    let commands = [command_buffer];
    let submits = [vk::SubmitInfo::default().command_buffers(&commands)];

    if let Err(error) = gpu.queue_submit(&submits, fence) {
        unsafe { gpu.device.destroy_fence(fence, None); }
        return Err(error.into());
    }

    // Shared Rc удерживает batch до готовности всех VBO/EBO-получателей.
    // При проверке первого буфера ресурсы не освобождаются, пока второй
    // буфер всё ещё ссылается на тот же upload.
    command_guard.armed = false;
    let pending = Rc::new(PendingBufferUpload {
        gpu,
        fence,
        command_buffer,
        _staging: staging_buffers,
    });

    for destination in &destinations {
        destination.upload.replace(Some(Rc::clone(&pending)));
    }

    Ok(destinations)
}

/// Буфер в device-local памяти с асинхронной загрузкой через staging.
pub fn create_buffer_with_data<'gpu>(
    gpu: &'gpu Gpu,
    data: &[u8],
    usage: vk::BufferUsageFlags,
) -> Result<GpuBuffer<'gpu>> {
    let mut buffers = create_buffers_with_data(gpu, &[(data, usage)])?;
    buffers.pop().ok_or_else(|| anyhow::anyhow!("Upload batch не вернул GPU buffer"))
}

/// Загружает VBO и все EBO одной операцией для одной геометрии DFF.
/// Один fence и один queue_submit обслуживают весь набор Submesh.
pub fn create_geometry_buffers<'gpu>(
    gpu: &'gpu Gpu,
    vertices: &[Vertex],
    index_groups: &[&[u32]],
) -> Result<(GpuBuffer<'gpu>, Vec<GpuBuffer<'gpu>>)> {
    if vertices.is_empty() || index_groups.is_empty() {
        anyhow::bail!("Геометрия должна содержать вершины и хотя бы один Submesh");
    }

    let vertex_bytes = unsafe {
        std::slice::from_raw_parts(
            vertices.as_ptr() as *const u8,
            std::mem::size_of_val(vertices),
        )
    };
    let mut entries = Vec::with_capacity(index_groups.len() + 1);
    entries.push((vertex_bytes, vk::BufferUsageFlags::VERTEX_BUFFER));

    for indices in index_groups {
        if indices.is_empty() {
            anyhow::bail!("Индексная группа геометрии не может быть пустой");
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(
                indices.as_ptr() as *const u8,
                std::mem::size_of_val(*indices),
            )
        };
        entries.push((bytes, vk::BufferUsageFlags::INDEX_BUFFER));
    }

    let buffers = create_buffers_with_data(gpu, &entries)?;
    if buffers.len() != entries.len() {
        anyhow::bail!("Geometry upload batch вернул некорректное число буферов");
    }

    let mut iter = buffers.into_iter();
    let vertex = iter.next()
        .ok_or_else(|| anyhow::anyhow!("Не создан Vertex Buffer геометрии"))?;
    Ok((vertex, iter.collect()))
}

pub fn create_vertex_buffer<'gpu>(gpu: &'gpu Gpu, vertices: &[Vertex]) -> Result<GpuBuffer<'gpu>> {
    if vertices.is_empty() {
        anyhow::bail!("VertexBuffer не может быть пустым");
    }

    let bytes = unsafe {
        std::slice::from_raw_parts(
            vertices.as_ptr() as *const u8,
            std::mem::size_of_val(vertices),
        )
    };

    create_buffer_with_data(gpu, bytes, vk::BufferUsageFlags::VERTEX_BUFFER)
}

pub fn create_index_buffer<'gpu>(gpu: &'gpu Gpu, indices: &[u32]) -> Result<GpuBuffer<'gpu>> {
    if indices.is_empty() {
        anyhow::bail!("IndexBuffer не может быть пустым");
    }

    let bytes = unsafe {
        std::slice::from_raw_parts(
            indices.as_ptr() as *const u8,
            std::mem::size_of_val(indices),
        )
    };

    create_buffer_with_data(gpu, bytes, vk::BufferUsageFlags::INDEX_BUFFER)
}

pub struct Mesh<'gpu> {
    pub vbo: GpuBuffer<'gpu>,
    pub ebo: GpuBuffer<'gpu>,
    pub index_count: u32,
}

impl<'gpu> Mesh<'gpu> {
    /// Gizmo может использовать куб только после завершения обоих GPU uploads.
    pub fn is_ready(&self) -> bool {
        self.vbo.is_ready() && self.ebo.is_ready()
    }

    pub fn new(gpu: &'gpu Gpu, vertices: &[Vertex], indices: &[u32]) -> Result<Self> {
        if vertices.is_empty() || indices.is_empty() {
            anyhow::bail!("Mesh не может содержать пустую геометрию");
        }

        let index_count = u32::try_from(indices.len())
            .map_err(|_| anyhow::anyhow!("Слишком много индексов в Mesh"))?;

        // Вершины и индексы загружаются одной GPU batch-операцией.
        // Один submit и один fence вместо двух независимых queue_submit.
        let vertex_bytes = unsafe {
            std::slice::from_raw_parts(
                vertices.as_ptr() as *const u8,
                std::mem::size_of_val(vertices),
            )
        };
        let index_bytes = unsafe {
            std::slice::from_raw_parts(
                indices.as_ptr() as *const u8,
                std::mem::size_of_val(indices),
            )
        };
        let mut buffers = create_buffers_with_data(
            gpu,
            &[
                (vertex_bytes, vk::BufferUsageFlags::VERTEX_BUFFER),
                (index_bytes, vk::BufferUsageFlags::INDEX_BUFFER),
            ],
        )?;
        if buffers.len() != 2 {
            anyhow::bail!("Mesh upload batch вернул некорректное число буферов");
        }
        let ebo = buffers.pop().ok_or_else(|| anyhow::anyhow!("Не создан Index Buffer"))?;
        let vbo = buffers.pop().ok_or_else(|| anyhow::anyhow!("Не создан Vertex Buffer"))?;

        Ok(Self { vbo, ebo, index_count })
    }
}

/// Тестовый куб: 24 вершины (по 4 на грань) + UV, 36 индексов
pub fn create_cube() -> (Vec<Vertex>, Vec<u32>) {
    let v = |p: [f32; 3], uv: [f32; 2]| Vertex { position: p, uv };
    let vertices = vec![
        v([-1., -1., 1.], [0., 0.]),
        v([1., -1., 1.], [1., 0.]),
        v([1., 1., 1.], [1., 1.]),
        v([-1., 1., 1.], [0., 1.]),
        v([-1., -1., -1.], [0., 0.]),
        v([-1., 1., -1.], [1., 0.]),
        v([1., 1., -1.], [1., 1.]),
        v([1., -1., -1.], [0., 1.]),
        v([-1., 1., -1.], [0., 0.]),
        v([-1., 1., 1.], [1., 0.]),
        v([1., 1., 1.], [1., 1.]),
        v([1., 1., -1.], [0., 1.]),
        v([-1., -1., -1.], [0., 0.]),
        v([1., -1., -1.], [1., 0.]),
        v([1., -1., 1.], [1., 1.]),
        v([-1., -1., 1.], [0., 1.]),
        v([1., -1., -1.], [0., 0.]),
        v([1., 1., -1.], [1., 0.]),
        v([1., 1., 1.], [1., 1.]),
        v([1., -1., 1.], [0., 1.]),
        v([-1., -1., -1.], [0., 0.]),
        v([-1., -1., 1.], [1., 0.]),
        v([-1., 1., 1.], [1., 1.]),
        v([-1., 1., -1.], [0., 1.]),
    ];
    let indices = vec![
        0, 1, 2, 2, 3, 0, 4, 5, 6, 6, 7, 4, 8, 9, 10, 10, 11, 8, 12, 13, 14, 14, 15, 12, 16, 17,
        18, 18, 19, 16, 20, 21, 22, 22, 23, 20,
    ];
    (vertices, indices)
}
