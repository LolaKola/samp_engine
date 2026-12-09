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

pub struct GpuBuffer {
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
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

pub fn create_buffer(
    gpu: &Gpu,
    size: u64,
    usage: vk::BufferUsageFlags,
    props: vk::MemoryPropertyFlags,
) -> Result<GpuBuffer> {
    let buffer = unsafe {
        gpu.device.create_buffer(
            &vk::BufferCreateInfo::default()
                .size(size)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE),
            None,
        )?
    };
    let req = unsafe { gpu.device.get_buffer_memory_requirements(buffer) };
    let mt = find_memory_type(gpu, req.memory_type_bits, props)?;
    let memory = unsafe {
        gpu.device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(mt),
            None,
        )?
    };
    unsafe { gpu.device.bind_buffer_memory(buffer, memory, 0)? };
    Ok(GpuBuffer { buffer, memory })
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
        gpu.device.queue_submit(
            gpu.queue,
            &[vk::SubmitInfo::default().command_buffers(&[cmd])],
            vk::Fence::null(),
        )?;
        gpu.device.queue_wait_idle(gpu.queue)?;
        gpu.device.free_command_buffers(pool, &[cmd]);
        gpu.device.destroy_command_pool(pool, None);
    }
    Ok(())
}

/// Буфер в device-local памяти с загруженными данными (staging → copy)
pub fn create_buffer_with_data(
    gpu: &Gpu,
    data: &[u8],
    usage: vk::BufferUsageFlags,
) -> Result<GpuBuffer> {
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
    let dev = create_buffer(
        gpu,
        data.len() as u64,
        usage | vk::BufferUsageFlags::TRANSFER_DST,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    copy_buffer(gpu, staging.buffer, dev.buffer, data.len() as u64)?;
    unsafe {
        gpu.device.destroy_buffer(staging.buffer, None);
        gpu.device.free_memory(staging.memory, None);
    }
    Ok(dev)
}

pub struct Mesh {
    pub vbo: GpuBuffer,
    pub ebo: GpuBuffer,
    pub index_count: u32,
}

impl Mesh {
    pub fn new(gpu: &Gpu, vertices: &[Vertex], indices: &[u32]) -> Result<Self> {
        let vbytes = unsafe {
            std::slice::from_raw_parts(
                vertices.as_ptr() as *const u8,
                std::mem::size_of_val(vertices),
            )
        };
        let ibytes = unsafe {
            std::slice::from_raw_parts(
                indices.as_ptr() as *const u8,
                std::mem::size_of_val(indices),
            )
        };
        Ok(Mesh {
            vbo: create_buffer_with_data(gpu, vbytes, vk::BufferUsageFlags::VERTEX_BUFFER)?,
            ebo: create_buffer_with_data(gpu, ibytes, vk::BufferUsageFlags::INDEX_BUFFER)?,
            index_count: indices.len() as u32,
        })
    }
    pub fn destroy(&self, gpu: &Gpu) {
        unsafe {
            gpu.device.destroy_buffer(self.vbo.buffer, None);
            gpu.device.free_memory(self.vbo.memory, None);
            gpu.device.destroy_buffer(self.ebo.buffer, None);
            gpu.device.free_memory(self.ebo.memory, None);
        }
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
