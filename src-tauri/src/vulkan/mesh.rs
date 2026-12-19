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

    // Считаем общий размер заранее: один staging allocation обслуживает
    // VBO и все EBO геометрии, уменьшая число map/unmap и Vulkan allocations.
    let mut total_size = 0u64;
    let mut source_offsets = Vec::with_capacity(entries.len());
    for (data, _) in entries {
        if data.is_empty() {
            anyhow::bail!("Upload batch не принимает пустые буферы");
        }
        // Все вызывающие пути передают Vertex (20 байт) либо u32 индексы.
        // Четырёхбайтовое выравнивание обязательно для vkCmdCopyBuffer.
        if data.len() % 4 != 0 {
            anyhow::bail!("Размер mesh upload должен быть кратен четырём байтам");
        }
        source_offsets.push(total_size);
        total_size = total_size
            .checked_add(u64::try_from(data.len())?)
            .ok_or_else(|| anyhow::anyhow!("Переполнение размера mesh upload batch"))?;
    }

    // Staging lease остаётся живым до fence завершения GPU-копирования.
    let staging = gpu.acquire_staging_buffer(total_size)?;
    if staging.capacity() < total_size {
        anyhow::bail!("Staging pool вернул allocation меньшего размера");
    }

    // Одна CPU mapping операция вместо отдельной для каждого VBO/EBO.
    unsafe {
        let mapped = gpu.device.map_memory(
            staging.memory(),
            0,
            total_size,
            vk::MemoryMapFlags::empty(),
        )?;
        let destination = mapped as *mut u8;
        for ((data, _), offset) in entries.iter().zip(source_offsets.iter()) {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                destination.add(*offset as usize),
                data.len(),
            );
        }
        gpu.device.unmap_memory(staging.memory());
    }

    // Destination buffers создаются один раз и остаются device-local.
    // При любой ошибке RAII освобождает уже созданные VkBuffer/VkDeviceMemory.
    let mut destinations = Vec::with_capacity(entries.len());
    for (data, usage) in entries {
        destinations.push(create_buffer(
            gpu,
            data.len() as u64,
            *usage | vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?);
    }

    // Все VBO/EBO копируются из общей staging allocation одним command buffer.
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

        for (((data, _), offset), destination) in entries
            .iter()
            .zip(source_offsets.iter())
            .zip(destinations.iter())
        {
            let region = [vk::BufferCopy::default()
                .src_offset(*offset)
                .dst_offset(0)
                .size(data.len() as u64)];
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

    // Fence совместно удерживает общую staging allocation и command buffer.
    // Каждый destination ссылается на один Rc: staging освобождается только
    // после готовности последнего VBO/EBO-получателя.
    command_guard.armed = false;
    let pending = Rc::new(PendingBufferUpload {
        gpu,
        fence,
        command_buffer,
        _staging: vec![staging],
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

/// Одна отправленная порция mesh upload с собственным fence и staging lease.
/// Drop дожидается завершения копирования до освобождения временных ресурсов.
struct PendingMeshChunk<'gpu> {
    gpu: &'gpu Gpu,
    fence: vk::Fence,
    command_buffer: vk::CommandBuffer,
    /// Точная порция, переданная в queue_submit и ожидающая fence.
    submitted_chunk: crate::vulkan::renderer::UploadChunk,
    _staging: StagingBufferLease<'gpu>,
}

impl Drop for PendingMeshChunk<'_> {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = self.gpu.device.wait_for_fences(&[self.fence], true, u64::MAX) {
                eprintln!("[vulkan] Не удалось дождаться mesh chunk перед освобождением staging: {error:?}");
            }
            self.gpu.device.destroy_fence(self.fence, None);
        }
        self.gpu.free_upload_command_buffer(self.command_buffer);
    }
}

/// Реальная покадровая загрузка одного VBO/EBO в device-local buffer.
/// Destination создаётся один раз; каждый advance отправляет не более одной
/// staging-порции и возвращает управление render loop без device_wait_idle.
pub struct IncrementalBufferUpload<'gpu> {
    gpu: &'gpu Gpu,
    destination: Option<GpuBuffer<'gpu>>,
    source: Vec<u8>,
    cursor: crate::vulkan::renderer::UploadChunkCursor,
    pending: Option<PendingMeshChunk<'gpu>>,
    completed: bool,
    /// Байты последнего реально отправленного queue_submit.
    last_submitted_bytes: u64,
}

impl<'gpu> IncrementalBufferUpload<'gpu> {
    /// Создаёт destination и CPU-side cursor. Сам GPU upload начнётся в advance.
    pub fn new(
        gpu: &'gpu Gpu,
        data: Vec<u8>,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self> {
        if data.is_empty() {
            anyhow::bail!("Incremental mesh upload не принимает пустые данные");
        }
        if data.len() % 4 != 0 {
            anyhow::bail!("Incremental mesh upload должен иметь размер, кратный четырём байтам");
        }
        let total_bytes = u64::try_from(data.len())?;
        let destination = create_buffer(
            gpu,
            total_bytes,
            usage | vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        let cursor = crate::vulkan::renderer::UploadChunkCursor::new(total_bytes, 4)
            .map_err(|error| anyhow::anyhow!(error))?;

        Ok(Self {
            gpu,
            destination: Some(destination),
            source: data,
            cursor,
            pending: None,
            completed: false,
            last_submitted_bytes: 0,
        })
    }

    /// Продвигает upload не более чем на один chunk и не более frame_budget байт.
    /// Возвращает true только после fence последней порции.
    pub fn advance(&mut self, frame_budget: u64) -> Result<bool> {
        // Сбрасываем счётчик перед попыткой: polling fence не расходует бюджет.
        self.last_submitted_bytes = 0;
        if self.completed {
            return Ok(true);
        }

        // Предыдущая порция обязана завершиться до переиспользования staging.
        if let Some(pending) = self.pending.as_ref() {
            match unsafe { self.gpu.device.get_fence_status(pending.fence) } {
                Ok(true) => {
                    // Забираем fence-завершённую порцию до освобождения staging.
                    // Cursor подтверждает именно submitted chunk, а не повторно
                    // вычисленный диапазон на основании нового frame budget.
                    let completed = self.pending.take()
                        .ok_or_else(|| anyhow::anyhow!("Mesh upload pending chunk исчез"))?;
                    let submitted_chunk = completed.submitted_chunk;
                    drop(completed);
                    self.cursor.commit_chunk(submitted_chunk).map_err(anyhow::Error::msg)?;
                }
                Ok(false) => return Ok(false),
                Err(error) => anyhow::bail!("Не удалось проверить mesh chunk fence: {error:?}"),
            }
        }

        if self.cursor.is_complete() {
            self.completed = true;
            self.source.clear();
            self.source.shrink_to_fit();
            return Ok(true);
        }

        // Резервация автоматически откатывается при любой ошибке подготовки
        // staging/command buffer/fence до успешной отправки команды в очередь.
        let reservation = crate::vulkan::renderer::UploadChunkReservation::new(
            &mut self.cursor, frame_budget,
        ).map_err(anyhow::Error::msg)?;
        let chunk = reservation.chunk();
        let start = usize::try_from(chunk.offset)?;
        let end = usize::try_from(chunk.offset.checked_add(chunk.size)
            .ok_or_else(|| anyhow::anyhow!("Переполнение mesh chunk range"))?)?;
        let source = self.source.get(start..end)
            .ok_or_else(|| anyhow::anyhow!("Mesh chunk выходит за границы CPU payload"))?;

        // Staging выделяется только под текущую порцию, а не под весь mesh.
        let staging = self.gpu.acquire_staging_buffer(chunk.size)?;
        if staging.capacity() < chunk.size {
            anyhow::bail!("Staging allocation меньше запрошенного mesh chunk");
        }
        unsafe {
            let mapped = self.gpu.device.map_memory(
                staging.memory(), 0, chunk.size, vk::MemoryMapFlags::empty(),
            )?;
            std::ptr::copy_nonoverlapping(source.as_ptr(), mapped as *mut u8, source.len());
            self.gpu.device.unmap_memory(staging.memory());
        }

        let command_buffer = self.gpu.allocate_upload_command_buffer()?;
        let mut command_guard = UploadCommandBufferGuard {
            gpu: self.gpu,
            command_buffer,
            armed: true,
        };
        let destination = self.destination.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Mesh destination buffer уже передан"))?;
        unsafe {
            self.gpu.device.begin_command_buffer(
                command_buffer,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            let region = [vk::BufferCopy::default()
                .src_offset(0)
                .dst_offset(chunk.offset)
                .size(chunk.size)];
            self.gpu.device.cmd_copy_buffer(
                command_buffer, staging.buffer(), destination.buffer, &region,
            );
            self.gpu.device.end_command_buffer(command_buffer)?;
        }

        let fence = match unsafe { self.gpu.device.create_fence(&vk::FenceCreateInfo::default(), None) } {
            Ok(fence) => fence,
            Err(error) => return Err(error.into()),
        };
        let commands = [command_buffer];
        let submits = [vk::SubmitInfo::default().command_buffers(&commands)];
        if let Err(error) = self.gpu.queue_submit(&submits, fence) {
            unsafe { self.gpu.device.destroy_fence(fence, None); }
            return Err(error);
        }

        command_guard.armed = false;
        // Только успешный submit передаёт chunk из CPU reservation во владение GPU.
        reservation.commit_submission();
        self.pending = Some(PendingMeshChunk {
            gpu: self.gpu,
            fence,
            command_buffer,
            submitted_chunk: chunk,
            _staging: staging,
        });
        self.last_submitted_bytes = chunk.size;
        Ok(false)
    }

    /// Возвращает число байтов, отправленных последним вызовом advance.
    pub fn take_last_submitted_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.last_submitted_bytes)
    }

    /// Передаёт destination вызывающему коду только после завершения всех chunks.
    pub fn take_buffer(&mut self) -> Result<GpuBuffer<'gpu>> {
        if !self.completed || self.pending.is_some() || !self.cursor.is_complete() {
            anyhow::bail!("Нельзя публиковать mesh buffer до завершения всех GPU chunks");
        }
        self.destination.take()
            .ok_or_else(|| anyhow::anyhow!("Mesh destination buffer уже был извлечён"))
    }

    pub fn committed_bytes(&self) -> u64 { self.cursor.committed_bytes() }
    pub fn total_bytes(&self) -> u64 { self.cursor.total_bytes() }
    pub fn is_complete(&self) -> bool { self.completed }
}

/// Поэтапная загрузка полной геометрии: один VBO и все EBO.
/// Каждый вызов advance продвигает только один буфер, поэтому одна геометрия
/// не может забрать весь бюджет кадра несколькими одновременными submit.
pub struct IncrementalGeometryUpload<'gpu> {
    buffers: Vec<IncrementalBufferUpload<'gpu>>,
    vertex_count: usize,
    index_counts: Vec<usize>,
    total_bytes: u64,
    /// Байты единственного VBO/EBO submit, выполненного последним advance.
    last_submitted_bytes: u64,
}

impl<'gpu> IncrementalGeometryUpload<'gpu> {
    /// Создаёт device-local назначения для VBO/EBO, не отправляя upload-команды.
    pub fn new(gpu: &'gpu Gpu, vertices: &[Vertex], index_groups: &[&[u32]]) -> Result<Self> {
        if vertices.is_empty() || index_groups.is_empty() {
            anyhow::bail!("Геометрия должна содержать вершины и хотя бы один Submesh");
        }

        let vertex_data = unsafe {
            std::slice::from_raw_parts(
                vertices.as_ptr() as *const u8,
                std::mem::size_of_val(vertices),
            )
        };
        let mut buffers = Vec::with_capacity(index_groups.len() + 1);
        let mut total_bytes = 0u64;
        total_bytes = total_bytes.saturating_add(u64::try_from(vertex_data.len())?);
        buffers.push(IncrementalBufferUpload::new(
            gpu,
            vertex_data.to_vec(),
            vk::BufferUsageFlags::VERTEX_BUFFER,
        )?);

        let mut index_counts = Vec::with_capacity(index_groups.len());
        for indices in index_groups {
            if indices.is_empty() {
                anyhow::bail!("Индексная группа геометрии не может быть пустой");
            }
            let index_data = unsafe {
                std::slice::from_raw_parts(
                    indices.as_ptr() as *const u8,
                    std::mem::size_of_val(*indices),
                )
            };
            total_bytes = total_bytes.saturating_add(u64::try_from(index_data.len())?);
            index_counts.push(indices.len());
            buffers.push(IncrementalBufferUpload::new(
                gpu,
                index_data.to_vec(),
                vk::BufferUsageFlags::INDEX_BUFFER,
            )?);
        }

        Ok(Self {
            buffers,
            vertex_count: vertices.len(),
            index_counts,
            total_bytes,
            last_submitted_bytes: 0,
        })
    }

    /// За кадр продвигается ровно один VBO/EBO chunk; fence проверяется неблокирующе.
    pub fn advance(&mut self, frame_budget: u64) -> Result<bool> {
        if frame_budget < 4 {
            anyhow::bail!("Бюджет incremental geometry upload меньше четырёх байт");
        }

        self.last_submitted_bytes = 0;
        for buffer in &mut self.buffers {
            if !buffer.is_complete() {
                // Не запускаем следующий EBO, пока текущий буфер не завершён.
                // Завершение текущего VBO/EBO ещё не означает готовность всей геометрии.
                let _buffer_complete = buffer.advance(frame_budget)?;
                self.last_submitted_bytes = buffer.take_last_submitted_bytes();

                // Геометрия готова только после fence каждого VBO и EBO.
                // Иначе очередь попытается извлечь частично загруженные буферы.
                return Ok(self.buffers.iter().all(IncrementalBufferUpload::is_complete));
            }
        }
        Ok(true)
    }

    /// Забирает объём реально отправленного submit, не считая polling fence.
    pub fn take_last_submitted_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.last_submitted_bytes)
    }

    /// Извлекает буферы только после fence последнего VBO/EBO.
    pub fn take_buffers(&mut self) -> Result<(GpuBuffer<'gpu>, Vec<GpuBuffer<'gpu>>)> {
        if self.buffers.iter().any(|buffer| !buffer.is_complete()) {
            anyhow::bail!("Нельзя публиковать геометрию до завершения всех VBO/EBO chunks");
        }

        if self.buffers.len() != self.index_counts.len().saturating_add(1) {
            anyhow::bail!("Incremental geometry содержит некорректное число буферов");
        }

        let mut completed = Vec::with_capacity(self.buffers.len());
        for buffer in &mut self.buffers {
            completed.push(buffer.take_buffer()?);
        }
        let mut completed = completed.into_iter();
        let vertex = completed
            .next()
            .ok_or_else(|| anyhow::anyhow!("Incremental geometry не содержит VBO"))?;

        Ok((vertex, completed.collect()))
    }

    pub fn vertex_count(&self) -> usize {
        self.vertex_count
    }

    pub fn index_counts(&self) -> &[usize] {
        &self.index_counts
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    pub fn committed_bytes(&self) -> u64 {
        self.buffers
            .iter()
            .map(IncrementalBufferUpload::committed_bytes)
            .fold(0u64, u64::saturating_add)
    }

    pub fn is_complete(&self) -> bool {
        self.buffers.iter().all(IncrementalBufferUpload::is_complete)
    }
}

/// Полностью загруженная геометрия, готовая к публикации в SceneObject.
pub struct CompletedGeometryUpload<'gpu> {
    pub id: String,
    pub vertex_buffer: GpuBuffer<'gpu>,
    pub index_buffers: Vec<GpuBuffer<'gpu>>,
    pub vertex_count: usize,
    pub index_counts: Vec<usize>,
    pub total_bytes: u64,
}

/// Ограниченная FIFO-очередь инкрементальных геометрий.
/// За один кадр продвигается только головная геометрия: это сохраняет порядок
/// публикации и не позволяет множеству моделей одновременно занимать staging.
pub struct IncrementalGeometryQueue<'gpu> {
    pending: std::collections::VecDeque<(String, IncrementalGeometryUpload<'gpu>)>,
    completed: std::collections::VecDeque<CompletedGeometryUpload<'gpu>>,
    queued_bytes: u64,
    max_jobs: usize,
    max_bytes: u64,
    /// Последний submit, включая геометрию, завершившуюся и покинувшую pending.
    last_submitted_bytes: u64,
}

impl<'gpu> IncrementalGeometryQueue<'gpu> {
    /// Создаёт очередь с жёсткими лимитами количества геометрий и CPU payload.
    pub fn new(max_jobs: usize, max_bytes: u64) -> Result<Self> {
        if max_jobs == 0 || max_bytes < 4 {
            anyhow::bail!("Лимиты IncrementalGeometryQueue должны быть ненулевыми");
        }
        Ok(Self {
            pending: std::collections::VecDeque::new(),
            completed: std::collections::VecDeque::new(),
            queued_bytes: 0,
            max_jobs,
            max_bytes,
            last_submitted_bytes: 0,
        })
    }

    /// Ставит геометрию в очередь после подготовки CPU vertices и index groups.
    pub fn enqueue(
        &mut self,
        id: String,
        upload: IncrementalGeometryUpload<'gpu>,
    ) -> Result<()> {
        if id.trim().is_empty() {
            anyhow::bail!("ID incremental geometry не может быть пустым");
        }
        if self.pending.iter().any(|(queued_id, _)| queued_id == &id)
            || self.completed.iter().any(|completed| completed.id == id)
        {
            anyhow::bail!("Повторяющийся ID incremental geometry: {id}");
        }
        let bytes = upload.total_bytes();
        let jobs = self.pending.len().saturating_add(self.completed.len());
        if jobs >= self.max_jobs {
            anyhow::bail!("IncrementalGeometryQueue достигла лимита {} задач", self.max_jobs);
        }
        if bytes > self.max_bytes
            || self.queued_bytes.saturating_add(bytes) > self.max_bytes
        {
            anyhow::bail!(
                "IncrementalGeometryQueue переполнена: требуется {} байт, доступно {}",
                bytes,
                self.max_bytes.saturating_sub(self.queued_bytes)
            );
        }

        self.queued_bytes = self.queued_bytes.saturating_add(bytes);
        self.pending.push_back((id, upload));
        Ok(())
    }

    /// Продвигает одну геометрию на один chunk в пределах бюджета кадра.
    /// Возвращает ID, если геометрия полностью завершена и перемещена в completed.
    pub fn advance(&mut self, frame_budget: u64) -> Result<Option<String>> {
        self.last_submitted_bytes = 0;
        let Some((id, upload)) = self.pending.front_mut() else {
            return Ok(None);
        };

        let complete = upload.advance(frame_budget)?;
        self.last_submitted_bytes = upload.take_last_submitted_bytes();
        if !complete {
            return Ok(None);
        }

        // Сохраняем метаданные до pop_front, чтобы не удерживать borrow очереди.
        let completed_id = id.clone();
        let vertex_count = upload.vertex_count();
        let index_counts = upload.index_counts().to_vec();
        let total_bytes = upload.total_bytes();
        let (vertex_buffer, index_buffers) = upload.take_buffers()?;

        self.pending.pop_front()
            .ok_or_else(|| anyhow::anyhow!("Головная геометрия исчезла из очереди"))?;
        self.completed.push_back(CompletedGeometryUpload {
            id: completed_id.clone(),
            vertex_buffer,
            index_buffers,
            vertex_count,
            index_counts,
            total_bytes,
        });
        Ok(Some(completed_id))
    }

    /// Продвигает очередь с общим бюджетом кадра, учитывая только реальные submit.
    /// Если fence ещё не готов, байты и слот submit остаются доступными другим очередям.
    pub fn advance_with_budget(
        &mut self,
        budget: &mut crate::vulkan::renderer::UploadFrameBudget,
    ) -> Result<Option<String>> {
        if budget.remaining_jobs() == 0 || budget.remaining_bytes() < 4 {
            return Ok(None);
        }

        let result = self.advance(budget.remaining_bytes())?;
        // Счётчик хранится на уровне очереди: completed-геометрия уже могла
        // покинуть pending, поэтому читать его из следующего задания нельзя.
        let submitted_bytes = std::mem::take(&mut self.last_submitted_bytes);
        if submitted_bytes > 0 {
            budget.record_submission(submitted_bytes)?;
        }

        Ok(result)
    }

    /// Забирает следующую полностью загруженную геометрию для сборки SceneObject.
    pub fn take_completed(&mut self) -> Option<CompletedGeometryUpload<'gpu>> {
        let completed = self.completed.pop_front()?;
        self.queued_bytes = self.queued_bytes.saturating_sub(completed.total_bytes);
        Some(completed)
    }

    pub fn queued_jobs(&self) -> usize {
        self.pending.len().saturating_add(self.completed.len())
    }

    pub fn queued_bytes(&self) -> u64 {
        self.queued_bytes
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.completed.is_empty()
    }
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
