use anyhow::{Context, Result};
use ash::{vk, Device, Entry, Instance};
use std::ffi::{CStr, CString};

pub struct Gpu {
    pub entry: Entry,
    pub instance: Instance,
    pub physical_device: vk::PhysicalDevice,
    pub device: Device,
    pub queue: vk::Queue,
    pub queue_family: u32,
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

    // Ищем любую GPU с графической очередью и поддержкой swapchain
    let pds = unsafe { instance.enumerate_physical_devices()? };
    let mut chosen = None;
    for pd in pds {
        let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
        if let Some(idx) = families
            .iter()
            .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        {
            let exts = unsafe { instance.enumerate_device_extension_properties(pd)? };
            let has_swapchain = exts.iter().any(|e| unsafe {
                CStr::from_ptr(e.extension_name.as_ptr()) == ash::khr::swapchain::NAME
            });
            if has_swapchain {
                chosen = Some((pd, idx as u32));
                break;
            }
        }
    }
    let (physical_device, queue_family) =
        chosen.context("Не найдено GPU с поддержкой Vulkan swapchain")?;

    let prio = [1.0f32];
    let qci = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(queue_family)
        .queue_priorities(&prio)];
    let dev_exts = [ash::khr::swapchain::NAME.as_ptr()];
    let dci = vk::DeviceCreateInfo::default()
        .queue_create_infos(&qci)
        .enabled_extension_names(&dev_exts);
    let device = unsafe { instance.create_device(physical_device, &dci, None)? };
    let queue = unsafe { device.get_device_queue(queue_family, 0) };

    Ok(Gpu {
        entry,
        instance,
        physical_device,
        device,
        queue,
        queue_family,
    })
}

pub fn create_surface(gpu: &Gpu, hwnd: isize) -> Result<vk::SurfaceKHR> {
    let hinst = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? };
    let ci = vk::Win32SurfaceCreateInfoKHR::default()
        .hinstance(hinst.0 as isize)
        .hwnd(hwnd);
    Ok(unsafe {
        ash::khr::win32_surface::Instance::new(&gpu.entry, &gpu.instance)
            .create_win32_surface(&ci, None)?
    })
}
