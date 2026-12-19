use anyhow::{Context, Result};
use ash::{vk, Device, Entry, Instance};
use std::ffi::{CStr, CString};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Максимальный размер одной staging allocation.
/// Крупные загрузки должны быть разбиты на части до обращения к Vulkan allocator.
const MAX_STAGING_ALLOCATION_BYTES: u64 = 512 * 1024 * 1024;

/// Счётчики временной GPU staging-памяти.
#[derive(Clone, Copy, Debug, Default)]
pub struct StagingStatistics {
    pub pooled_bytes: u64,
    pub active_bytes: u64,
    pub allocations_created: u64,
    pub allocations_reused: u64,
    pub pooled_allocations: usize,
    /// Запросы, отклонённые до выделения Vulkan памяти из-за чрезмерного размера.
    pub oversized_rejections: u64,
}

pub struct Gpu {
    pub entry: Entry,
    pub instance: Instance,
    pub physical_device: vk::PhysicalDevice,
    pub device: Device,
    pub queue: vk::Queue,
    pub queue_family: u32,
    // Общий command pool для всех Mesh/Texture uploads.
    upload_command_pool: vk::CommandPool,
    upload_pool_lock: Mutex<()>,
    // Vulkan требует внешнюю синхронизацию всех host-вызовов одной VkQueue.
    queue_lock: Mutex<()>,
    // Переиспользуем host-visible staging allocations между VBO/EBO и TXD.
    staging_pool: Mutex<Vec<StagingAllocation>>,
    staging_pool_bytes: AtomicU64,
    staging_active_bytes: AtomicU64,
    staging_allocations_created: AtomicU64,
    staging_reuses: AtomicU64,
    staging_oversized_rejections: AtomicU64,
}


/// Одна host-visible allocation, возвращаемая в пул после завершения fence.
struct StagingAllocation {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    capacity: u64,
}

/// Временная аренда staging buffer. Drop возвращает allocation в пул.
pub struct StagingBufferLease<'gpu> {
    gpu: &'gpu Gpu,
    allocation: Option<StagingAllocation>,
}

impl StagingBufferLease<'_> {
    /// Размер allocation, доступный для записи.
    pub fn capacity(&self) -> u64 {
        self.allocation.as_ref().map(|value| value.capacity).unwrap_or(0)
    }

    pub fn buffer(&self) -> vk::Buffer {
        self.allocation.as_ref().map(|value| value.buffer).unwrap_or(vk::Buffer::null())
    }

    pub fn memory(&self) -> vk::DeviceMemory {
        self.allocation.as_ref().map(|value| value.memory).unwrap_or(vk::DeviceMemory::null())
    }
}

impl Drop for StagingBufferLease<'_> {
    fn drop(&mut self) {
        let Some(allocation) = self.allocation.take() else { return; };
        self.gpu.release_staging_allocation(allocation);
    }
}

impl Gpu {
    /// Выдаёт staging allocation подходящего размера или создаёт новую.
    pub fn acquire_staging_buffer(&self, size: u64) -> Result<StagingBufferLease<'_>> {
        if size == 0 {
            anyhow::bail!("Размер staging buffer не может быть нулевым");
        }
        if size > MAX_STAGING_ALLOCATION_BYTES {
            self.staging_oversized_rejections.fetch_add(1, Ordering::Relaxed);
            anyhow::bail!(
                "Staging upload слишком велик: {} байт, лимит одной allocation — {} байт;                  ресурс необходимо загружать порциями",
                size,
                MAX_STAGING_ALLOCATION_BYTES
            );
        }

        // Lock удерживается только на время поиска/изъятия allocation.
        // GPU copy и map_memory выполняются без блокировки общего пула.
        let reused = {
            let mut pool = self.staging_pool.lock()
                .map_err(|_| anyhow::anyhow!("Vulkan staging pool mutex poisoned"))?;
            let candidate = pool.iter().enumerate()
                .filter(|(_, allocation)| allocation.capacity >= size)
                .min_by_key(|(_, allocation)| allocation.capacity)
                .map(|(index, _)| index);
            candidate.map(|index| pool.swap_remove(index))
        };

        let allocation = if let Some(allocation) = reused {
            self.staging_pool_bytes.fetch_sub(allocation.capacity, Ordering::Relaxed);
            self.staging_reuses.fetch_add(1, Ordering::Relaxed);
            allocation
        } else {
            let buffer = unsafe {
                self.device.create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(size)
                        .usage(vk::BufferUsageFlags::TRANSFER_SRC)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )?
            };
            let requirements = unsafe { self.device.get_buffer_memory_requirements(buffer) };
            if requirements.size > MAX_STAGING_ALLOCATION_BYTES {
                unsafe { self.device.destroy_buffer(buffer, None); }
                self.staging_oversized_rejections.fetch_add(1, Ordering::Relaxed);
                anyhow::bail!(
                    "Требуемый Vulkan staging memory размер {} байт превышает лимит {} байт",
                    requirements.size,
                    MAX_STAGING_ALLOCATION_BYTES
                );
            }
            let properties = unsafe {
                self.instance.get_physical_device_memory_properties(self.physical_device)
            };
            let memory_type = match (0..properties.memory_type_count).find(|index| {
                (requirements.memory_type_bits & (1 << *index)) != 0
                    && properties.memory_types[*index as usize].property_flags.contains(
                        vk::MemoryPropertyFlags::HOST_VISIBLE
                            | vk::MemoryPropertyFlags::HOST_COHERENT,
                    )
            }) {
                Some(memory_type) => memory_type,
                None => {
                    // Освобождаем VkBuffer, если устройство не предоставляет
                    // подходящий host-visible coherent тип памяти.
                    unsafe { self.device.destroy_buffer(buffer, None); }
                    anyhow::bail!(
                        "Не найден HOST_VISIBLE|HOST_COHERENT тип staging memory"
                    );
                }
            };
            let memory = match unsafe {
                self.device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(requirements.size)
                        .memory_type_index(memory_type),
                    None,
                )
            } {
                Ok(memory) => memory,
                Err(error) => {
                    unsafe { self.device.destroy_buffer(buffer, None); }
                    return Err(error.into());
                }
            };
            if let Err(error) = unsafe { self.device.bind_buffer_memory(buffer, memory, 0) } {
                unsafe {
                    self.device.free_memory(memory, None);
                    self.device.destroy_buffer(buffer, None);
                }
                return Err(error.into());
            }
            self.staging_allocations_created.fetch_add(1, Ordering::Relaxed);
            StagingAllocation { buffer, memory, capacity: requirements.size }
        };

        self.staging_active_bytes.fetch_add(allocation.capacity, Ordering::Relaxed);
        Ok(StagingBufferLease { gpu: self, allocation: Some(allocation) })
    }

    fn release_staging_allocation(&self, allocation: StagingAllocation) {
        const MAX_STAGING_POOL_BYTES: u64 = 64 * 1024 * 1024;
        const MAX_CACHED_ALLOCATION: u64 = 16 * 1024 * 1024;

        self.staging_active_bytes.fetch_sub(allocation.capacity, Ordering::Relaxed);

        // Лимит проверяется под тем же mutex, что и вставка: параллельные Drop
        // не смогут одновременно превысить бюджет пула.
        let mut allocation = Some(allocation);
        if let Ok(mut pool) = self.staging_pool.lock() {
            let capacity = allocation.as_ref().map(|value| value.capacity).unwrap_or(0);
            let cached = self.staging_pool_bytes.load(Ordering::Relaxed);
            if capacity <= MAX_CACHED_ALLOCATION
                && cached.saturating_add(capacity) <= MAX_STAGING_POOL_BYTES
            {
                if let Some(value) = allocation.take() {
                    self.staging_pool_bytes.fetch_add(value.capacity, Ordering::Relaxed);
                    pool.push(value);
                    return;
                }
            }
        }

        if let Some(value) = allocation {
            unsafe {
                self.device.destroy_buffer(value.buffer, None);
                self.device.free_memory(value.memory, None);
            }
        }
    }

    /// Снимок метрик staging subsystem для диагностики производительности.
    pub fn staging_statistics(&self) -> StagingStatistics {
        StagingStatistics {
            pooled_bytes: self.staging_pool_bytes.load(Ordering::Relaxed),
            active_bytes: self.staging_active_bytes.load(Ordering::Relaxed),
            allocations_created: self.staging_allocations_created.load(Ordering::Relaxed),
            allocations_reused: self.staging_reuses.load(Ordering::Relaxed),
            pooled_allocations: self.staging_pool.lock().map(|pool| pool.len()).unwrap_or(0),
            oversized_rejections: self.staging_oversized_rejections.load(Ordering::Relaxed),
        }
    }

    /// Возвращает число байт, удерживаемых staging pool.
    pub fn staging_pool_bytes(&self) -> u64 {
        self.staging_pool_bytes.load(Ordering::Relaxed)
    }

    /// Выполняет queue_submit под общей блокировкой VkQueue.
    /// Защищает upload submissions и основной render submission от гонок.
    pub fn queue_submit(
        &self,
        submits: &[vk::SubmitInfo<'_>],
        fence: vk::Fence,
    ) -> Result<()> {
        let _guard = self.queue_lock.lock()
            .map_err(|_| anyhow::anyhow!("Vulkan queue mutex poisoned"))?;
        unsafe { self.device.queue_submit(self.queue, submits, fence)?; }
        Ok(())
    }

    /// Выполняет presentation под той же блокировкой, что и queue_submit.
    pub fn queue_present(
        &self,
        loader: &ash::khr::swapchain::Device,
        present: &vk::PresentInfoKHR<'_>,
    ) -> std::result::Result<bool, vk::Result> {
        // Сохраняем исходный VkResult: renderer отдельно обрабатывает
        // ERROR_OUT_OF_DATE_KHR для пересоздания swapchain.
        let _guard = self.queue_lock.lock().map_err(|_| vk::Result::ERROR_UNKNOWN)?;
        unsafe { loader.queue_present(self.queue, present) }
    }

    /// Выделяет command buffer из общего upload pool.
    pub fn allocate_upload_command_buffer(&self) -> Result<vk::CommandBuffer> {
        let _guard = self.upload_pool_lock.lock()
            .map_err(|_| anyhow::anyhow!("Vulkan upload command pool mutex poisoned"))?;
        let buffers = unsafe {
            self.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.upload_command_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )?
        };
        buffers.first().copied()
            .ok_or_else(|| anyhow::anyhow!("Не удалось выделить upload command buffer"))
    }

    /// Освобождает command buffer после сигнала соответствующего fence.
    pub fn free_upload_command_buffer(&self, command_buffer: vk::CommandBuffer) {
        if command_buffer == vk::CommandBuffer::null() { return; }
        let Ok(_guard) = self.upload_pool_lock.lock() else {
            eprintln!("[vulkan] upload command pool mutex poisoned; command buffer не освобождён");
            return;
        };
        unsafe {
            self.device.free_command_buffers(self.upload_command_pool, &[command_buffer]);
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = self.device.device_wait_idle() {
                eprintln!("[vulkan] device_wait_idle during Gpu drop: {error:?}");
            }

            if let Ok(pool) = self.staging_pool.get_mut() {
                for allocation in pool.drain(..) {
                    self.device.destroy_buffer(allocation.buffer, None);
                    self.device.free_memory(allocation.memory, None);
                }
            }
            self.staging_pool_bytes.store(0, Ordering::Relaxed);
            self.device.destroy_command_pool(self.upload_command_pool, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }

        eprintln!("[vulkan] GPU resources released");
    }
}

pub struct Surface<'gpu> {
    pub handle: vk::SurfaceKHR,
    loader: ash::khr::surface::Instance,
    _gpu: PhantomData<&'gpu Gpu>,
}

impl Drop for Surface<'_> {
    fn drop(&mut self) {
        unsafe {
            self.loader.destroy_surface(self.handle, None);
        }
    }
}

pub fn init_gpu() -> Result<Gpu> {
    let entry = unsafe { Entry::load()? };

    let app_name = CString::new("Samp Engine")?;
    let app_info = vk::ApplicationInfo::default()
        .application_name(&app_name)
        .api_version(vk::make_api_version(0, 1, 2, 0));

    let exts = [
        ash::khr::surface::NAME.as_ptr(),
        ash::khr::win32_surface::NAME.as_ptr(),
    ];

    let ci = vk::InstanceCreateInfo::default()
        .application_info(&app_info)
        .enabled_extension_names(&exts);

    let instance = unsafe { entry.create_instance(&ci, None)? };

    // Всё дальнейшее создание GPU выполняется внутри транзакции.
    // При любой ошибке до создания Gpu Instance будет уничтожен.
    let setup = (|| -> Result<(vk::PhysicalDevice, u32, Device, vk::Queue)> {
        let pds = unsafe { instance.enumerate_physical_devices()? };

        let mut chosen = None;

        for pd in pds {
            let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };

            if let Some(idx) = families
                .iter()
                .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            {
                let extensions = unsafe { instance.enumerate_device_extension_properties(pd)? };

                let has_swapchain = extensions.iter().any(|extension| unsafe {
                    CStr::from_ptr(extension.extension_name.as_ptr()) == ash::khr::swapchain::NAME
                });

                if has_swapchain {
                    chosen = Some((pd, idx as u32));
                    break;
                }
            }
        }

        let (physical_device, queue_family) =
            chosen.context("Не найдено GPU с поддержкой Vulkan swapchain")?;

        let priorities = [1.0f32];

        let queue_info = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&priorities)];

        let device_extensions = [ash::khr::swapchain::NAME.as_ptr()];

        let device_info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_info)
            .enabled_extension_names(&device_extensions);

        let device = unsafe { instance.create_device(physical_device, &device_info, None)? };

        let queue = unsafe { device.get_device_queue(queue_family, 0) };

        Ok((physical_device, queue_family, device, queue))
    })();

    let (physical_device, queue_family, device, queue) = match setup {
        Ok(resources) => resources,

        Err(error) => {
            unsafe {
                instance.destroy_instance(None);
            }

            return Err(error).context("Не удалось инициализировать Vulkan GPU");
        }
    };

    // Pool создаётся один раз на жизненный цикл GPU.
    let upload_command_pool = match unsafe {
        device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(queue_family)
                .flags(
                    vk::CommandPoolCreateFlags::TRANSIENT
                        | vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER,
                ),
            None,
        )
    } {
        Ok(pool) => pool,
        Err(error) => {
            unsafe {
                device.destroy_device(None);
                instance.destroy_instance(None);
            }
            return Err(error).context("Не удалось создать общий Vulkan upload command pool");
        }
    };

    eprintln!("[vulkan] GPU initialized; shared upload command pool ready");

    Ok(Gpu {
        entry,
        instance,
        physical_device,
        device,
        queue,
        queue_family,
        upload_command_pool,
        upload_pool_lock: Mutex::new(()),
        queue_lock: Mutex::new(()),
        staging_pool: Mutex::new(Vec::new()),
        staging_pool_bytes: AtomicU64::new(0),
        staging_active_bytes: AtomicU64::new(0),
        staging_allocations_created: AtomicU64::new(0),
        staging_reuses: AtomicU64::new(0),
        staging_oversized_rejections: AtomicU64::new(0),
    })
}

pub fn create_surface(gpu: &Gpu, hwnd: isize) -> Result<Surface<'_>> {
    let hinst = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? };

    let ci = vk::Win32SurfaceCreateInfoKHR::default()
        .hinstance(hinst.0 as isize)
        .hwnd(hwnd);

    let loader = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);

    let surface = unsafe {
        ash::khr::win32_surface::Instance::new(&gpu.entry, &gpu.instance)
            .create_win32_surface(&ci, None)?
    };

    Ok(Surface {
        handle: surface,
        loader,
        _gpu: PhantomData,
    })
}
