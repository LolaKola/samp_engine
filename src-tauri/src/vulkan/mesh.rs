//! Меши: вершины/индексы + staging-загрузка в device-local память.
use crate::vulkan::init::Gpu;
use anyhow::Result;
use ash::vk;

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
}

impl Drop for GpuBuffer<'_> {
    fn drop(&mut self) {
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

/// Копия буфер→буфер через одноразовый командный буфер
fn copy_buffer(gpu: &Gpu, src: vk::Buffer, dst: vk::Buffer, size: u64) -> Result<()> {
    let pool = unsafe {
        gpu.device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(gpu.queue_family)
                .flags(vk::CommandPoolCreateFlags::TRANSIENT),
            None,
        )?
    };

    let _pool_guard = CommandPoolGuard {
        device: &gpu.device,
        pool,
    };

    // Уничтожение CommandPool автоматически освобождает его CommandBuffer.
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

        gpu.device
            .cmd_copy_buffer(cmd, src, dst, &[vk::BufferCopy::default().size(size)]);

        gpu.device.end_command_buffer(cmd)?;

        let commands = [cmd];

        gpu.device.queue_submit(
            gpu.queue,
            &[vk::SubmitInfo::default().command_buffers(&commands)],
            vk::Fence::null(),
        )?;

        gpu.device.queue_wait_idle(gpu.queue)?;
    }

    Ok(())
}

/// Буфер в device-local памяти с загруженными данными (staging → copy)
pub fn create_buffer_with_data<'gpu>(
    gpu: &'gpu Gpu,
    data: &[u8],
    usage: vk::BufferUsageFlags,
) -> Result<GpuBuffer<'gpu>> {
    if data.is_empty() {
        anyhow::bail!("Нельзя загрузить пустой GPU Buffer");
    }

    let staging = create_buffer(
        gpu,
        data.len() as u64,
        vk::BufferUsageFlags::TRANSFER_SRC,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;

    unsafe {
        let ptr = gpu.device.map_memory(
            staging.memory,
            0,
            data.len() as u64,
            vk::MemoryMapFlags::empty(),
        )?;

        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());

        gpu.device.unmap_memory(staging.memory);
    }

    let device_buffer = create_buffer(
        gpu,
        data.len() as u64,
        usage | vk::BufferUsageFlags::TRANSFER_DST,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;

    copy_buffer(gpu, staging.buffer, device_buffer.buffer, data.len() as u64)?;

    // После queue_wait_idle staging можно безопасно освободить.
    drop(staging);

    Ok(device_buffer)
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
    pub fn new(gpu: &'gpu Gpu, vertices: &[Vertex], indices: &[u32]) -> Result<Self> {
        if vertices.is_empty() || indices.is_empty() {
            anyhow::bail!("Mesh не может содержать пустую геометрию");
        }

        let index_count = u32::try_from(indices.len())
            .map_err(|_| anyhow::anyhow!("Слишком много индексов в Mesh"))?;

        let vbo = create_vertex_buffer(gpu, vertices)?;
        let ebo = create_index_buffer(gpu, indices)?;

        Ok(Self {
            vbo,
            ebo,
            index_count,
        })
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
