use anyhow::{Context, Result};
use ash::{vk, Device, Entry, Instance};
use std::ffi::{CStr, CString};
use std::marker::PhantomData;
use std::sync::Mutex;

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
}

impl Gpu {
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
                        | vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER
                        | vk::CommandPoolCreateFlags::FREE_COMMAND_BUFFER,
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
