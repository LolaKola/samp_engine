use crate::vulkan::renderer::{self, VkHandle};
use crate::AppState;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{Manager, Window};

#[tauri::command]
pub fn greet(name: &str) -> String {
    format!("Hello, {}!", name)
}

/// Create HWND on the UI thread, start Vulkan render thread.
#[tauri::command]
pub fn init_vulkan(window: Window, x: i32, y: i32, w: i32, h: i32) -> Result<String, String> {
    let state = window.state::<AppState>();
    {
        let guard = state.renderer.lock().map_err(|e| e.to_string())?;
        if guard.is_some() {
            drop(guard);
            resize_vulkan(window, x, y, w, h)?;
            return Ok("Vulkan уже запущен (resize)".into());
        }
    }

    let parent = match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
        RawWindowHandle::Win32(h) => h.hwnd.get() as isize,
        _ => return Err("Только Windows".into()),
    };

    let (tx, rx) = mpsc::channel::<Result<(isize, renderer::SharedCam), String>>();
    let ww = w.max(1);
    let hh = h.max(1);
    window
        .run_on_main_thread(move || {
            let res = unsafe { renderer::create_child(parent, x, y, ww, hh) }
                .map(|(h, cam)| (h.0 as isize, cam))
                .map_err(|e| e.to_string());
            let _ = tx.send(res);
        })
        .map_err(|e| format!("run_on_main_thread: {e}"))?;

    let (hwnd, cam) = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "timeout: CreateWindow на main thread (5s)".to_string())?
        .map_err(|e| format!("CreateWindow: {e}"))?;

    let handle = renderer::start_on_hwnd(hwnd, cam).map_err(|e| e.to_string())?;
    *state.renderer.lock().map_err(|e| e.to_string())? = Some(handle);

    Ok(format!("Vulkan ON · HWND={hwnd:#x} · {ww}x{hh}"))
}

#[tauri::command]
pub fn resize_vulkan(window: Window, x: i32, y: i32, w: i32, h: i32) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;
    if let Some(vk) = guard.as_ref() {
        renderer::resize(vk, x, y, w.max(1), h.max(1));
    }
    Ok(())
}

#[tauri::command]
pub fn stop_vulkan(window: Window) -> Result<(), String> {
    let state = window.state::<AppState>();
    let mut guard = state.renderer.lock().map_err(|e| e.to_string())?;
    if let Some(vk) = guard.take() {
        renderer::stop(vk);
    }
    Ok(())
}
