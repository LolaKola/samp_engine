//! Vulkan viewport: единственный владелец GPU handles и главный render loop.

mod deferred;
#[path = "gizmo.rs"]
mod gizmo;
mod lifecycle;
mod queue;
mod upload;

pub use upload::{
    UploadBudget, UploadChunk, UploadChunkCursor, UploadChunkReservation,
    UploadFrameBudget, UploadPriority, UploadQueueLimits, UploadScheduler,
};

pub use lifecycle::{RendererRuntimeSnapshot, RendererStatus};
pub use queue::{AssetPreviewRequest, GizmoMode};

use anyhow::{Context, Result};
use ash::vk;
use cgmath::{EuclideanSpace, InnerSpace, Matrix3, Matrix4, Point3, Rad, SquareMatrix, Transform, Vector3, Vector4};
use lifecycle::RendererLifecycle;
use queue::{
    bounded_command_queue, RendererCommand, RendererCommandReceiver, RendererCommandSender,
    DEFAULT_RENDER_COMMAND_CAPACITY,
};
use deferred::{DeferredDropQueue, DeferredRetirementMetrics, FrameFenceTracker};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::camera::{self, SharedCam, ViewportPointerKind};
use super::init::{create_surface, init_gpu, Gpu};
use super::mesh::{self, Mesh};
use super::pipeline::{create_gizmo_pipeline, create_grid_pipeline, create_mesh_pipeline};
use super::render_pass::{create_framebuffers, create_render_pass};
use super::scene::{self, SceneId, SceneObject, SceneObjectSpec, SceneStore};
use super::swapchain;
use super::texture::{self, Texture};

use crate::{dff_parser, txd_parser};

const FRAMES: usize = 2;
const MAX_DESCRIPTOR_SETS: u32 = 65_536;
const MAX_COMMANDS_PER_FRAME: usize = 8;

struct DescriptorPoolGuard<'device> {
    device: &'device ash::Device,
    handle: vk::DescriptorPool,
}

impl Drop for DescriptorPoolGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_descriptor_pool(self.handle, None);
        }
    }
}

struct CommandPoolGuard<'device> {
    device: &'device ash::Device,
    handle: vk::CommandPool,
}

impl Drop for CommandPoolGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_command_pool(self.handle, None);
        }
    }
}

struct FrameSyncGuard<'device> {
    device: &'device ash::Device,
    fences: Vec<vk::Fence>,
    acquire_sems: Vec<vk::Semaphore>,
}

impl Drop for FrameSyncGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            for fence in self.fences.drain(..) {
                self.device.destroy_fence(fence, None);
            }

            for semaphore in self.acquire_sems.drain(..) {
                self.device.destroy_semaphore(semaphore, None);
            }
        }
    }
}

struct DeviceIdleGuard<'device> {
    device: &'device ash::Device,
}

impl Drop for DeviceIdleGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = self.device.device_wait_idle() {
                eprintln!("[vulkan] final device_wait_idle failed: {error:?}");
            }
        }
    }
}

pub struct VkHandle {
    commands: RendererCommandSender,
    lifecycle: Arc<RendererLifecycle>,
    deferred_retirement: Arc<DeferredRetirementMetrics>,
    pub hwnd: isize,
    pub scene: SceneId,
    stop: Arc<AtomicBool>,
    resized: Arc<AtomicBool>,
    hidden: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl VkHandle {
    fn request_stop(&self) {
        // Сначала закрываем producer boundary, затем останавливаем render loop.
        self.commands.close();
        self.lifecycle.request_stop();
        self.stop.store(true, Ordering::Release);

        unsafe {
            let _ = PostMessageW(HWND(self.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    fn join(&mut self) -> Result<()> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| anyhow::anyhow!("Vulkan render thread panicked"))?;
        }

        Ok(())
    }
}

impl Drop for VkHandle {
    fn drop(&mut self) {
        self.request_stop();

        if let Err(error) = self.join() {
            eprintln!("[vulkan] render thread shutdown failed: {error:#}");
        }
    }
}

pub type PickCallback = Arc<dyn Fn(Option<String>, bool) + Send + Sync>;
pub type GizmoDragCallback = Arc<dyn Fn(String, [f32; 3]) + Send + Sync>;
pub type GizmoRotateCallback = Arc<dyn Fn(String, [f32; 3], f32) + Send + Sync>;
pub type GizmoScaleCallback = Arc<dyn Fn(String, f32) + Send + Sync>;

/// Текущее мировое преобразование активного объекта во время drag preview.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GizmoPreview {
    pub object_id: String,
    pub position: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: f32,
}

pub type GizmoPreviewCallback = Arc<dyn Fn(Option<GizmoPreview>) + Send + Sync>;

/// Извлекает world-space TRS из матрицы так же, как Inspector state на frontend.
fn gizmo_preview_for(objects: &[SceneObject<'_>], object_id: &str) -> Option<GizmoPreview> {
    let object = objects.iter().find(|object| object.id == object_id)?;
    let world = object.world_matrix();
    let scale_x = Vector3::new(world.x.x, world.x.y, world.x.z).magnitude();
    let scale_y = Vector3::new(world.y.x, world.y.y, world.y.z).magnitude();
    let scale_z = Vector3::new(world.z.x, world.z.y, world.z.z).magnitude();
    let scale = (scale_x + scale_y + scale_z) / 3.0;

    if !scale.is_finite() || scale <= 1.0e-8 {
        return None;
    }

    let r00 = world.x.x / scale;
    let r10 = world.x.y / scale;
    let r20 = world.x.z / scale;
    let r21 = world.y.z / scale;
    let r22 = world.z.z / scale;
    let r11 = world.y.y / scale;
    let r12 = world.z.y / scale;
    let r01 = world.y.x / scale;

    let y = (-r20).clamp(-1.0, 1.0).asin();
    let cosine_y = y.cos();
    let x = if cosine_y.abs() > 1.0e-6 {
        r21.atan2(r22)
    } else {
        (-r12).atan2(r11)
    };
    let z = if cosine_y.abs() > 1.0e-6 {
        r10.atan2(r00)
    } else {
        (-r01).atan2(r11)
    };

    let preview = GizmoPreview {
        object_id: object.id.clone(),
        position: [world.w.x, world.w.y, world.w.z - 1.0],
        rotation_deg: [x.to_degrees(), y.to_degrees(), z.to_degrees()],
        scale,
    };

    (preview.position.iter().all(|value| value.is_finite())
        && preview.rotation_deg.iter().all(|value| value.is_finite()))
        .then_some(preview)
}

/// Публикует только transform snapshot; scene sync и Undo не затрагиваются до отпускания мыши.
fn notify_gizmo_preview(
    callback: Option<&GizmoPreviewCallback>,
    objects: &[SceneObject<'_>],
    object_id: &str,
) {
    if let Some(callback) = callback {
        callback(gizmo_preview_for(objects, object_id));
    }
}

/// Настройки привязки Transform Gizmo, обновляемые из Map Editor.
#[derive(Debug, Clone, Copy)]
struct GizmoSnapSettings {
    enabled: bool,
    move_step: f32,
    rotate_step_degrees: f32,
    scale_step: f32,
}

impl Default for GizmoSnapSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            move_step: 1.0,
            rotate_step_degrees: 15.0,
            scale_step: 0.1,
        }
    }
}

/// Округляет значение до ближайшего шага, не меняя его при некорректном шаге.
fn snap_gizmo_value(value: f32, step: f32) -> f32 {
    if !value.is_finite() || !step.is_finite() || step <= 0.0 {
        return value;
    }
    (value / step).round() * step
}


/// Состояние одного перетаскивания мировой оси.
struct ActiveGizmoDrag {
    object_id: String,
    pivot: Point3<f32>,
    axis: gizmo::GizmoAxis,
    start_ray: (Point3<f32>, Vector3<f32>),
    delta: f32,
    /// Исходные world-матрицы всех перемещаемых объектов и потомков.
    preview_objects: Vec<(String, Matrix4<f32>)>,
}

/// Состояние равномерного масштабирования выбранной группы.
struct ActiveGizmoScale {
    object_id: String,
    pivot: Point3<f32>,
    start_y: i32,
    min_factor: f32,
    max_factor: f32,
    preview_objects: Vec<(String, Matrix4<f32>)>,
}

/// Состояние вращения вокруг выбранной мировой оси.
struct ActiveGizmoRotation {
    object_id: String,
    pivot: Point3<f32>,
    axis: gizmo::GizmoAxis,
    /// Последний успешно обработанный луч: нужен для непрерывного вращения за пределами 180°.
    last_ray: (Point3<f32>, Vector3<f32>),
    /// Накопленный угол от начала жеста, не ограниченный диапазоном [-PI, PI].
    angle: f32,
    preview_objects: Vec<(String, Matrix4<f32>)>,
}

/// Применяет абсолютный угол к исходным матрицам, не накапливая погрешность кадров.
fn apply_gizmo_rotation_preview(
    objects: &mut [SceneObject<'_>],
    baseline: &[(String, Matrix4<f32>)],
    pivot: Point3<f32>,
    axis: Vector3<f32>,
    angle: f32,
) {
    let rotation = Matrix4::from(Matrix3::from_axis_angle(axis, Rad(angle)));
    let around_pivot = Matrix4::from_translation(pivot.to_vec())
        * rotation
        * Matrix4::from_translation(-pivot.to_vec());

    for (id, original) in baseline {
        if let Some(object) = objects.iter_mut().find(|object| object.id == *id) {
            object.world_transform = around_pivot * *original;
        }
    }
}

/// Возвращает активный выделенный объект, если он доступен для трансформации.
fn find_gizmo_object<'a, 'gpu>(
    objects: &'a [SceneObject<'gpu>],
    selected_ids: &HashSet<String>,
    active_id: Option<&str>,
    locked_ids: &HashSet<String>,
) -> Option<&'a SceneObject<'gpu>> {
    let eligible = |object: &&SceneObject<'gpu>| {
        object.visible && selected_ids.contains(&object.id) && !locked_ids.contains(&object.id)
    };
    active_id
        .and_then(|id| objects.iter().find(|object| object.id == id && eligible(object)))
        .or_else(|| objects.iter().find(eligible))
}

/// Определяет ось под курсором по экранной геометрии Move Gizmo.
fn hit_test_move_gizmo(
    objects: &[SceneObject<'_>],
    selected_ids: &HashSet<String>,
    active_id: Option<&str>,
    locked_ids: &HashSet<String>,
    cursor_x: i32,
    cursor_y: i32,
    width: u32,
    height: u32,
    view_projection: Matrix4<f32>,
    eye: Vector3<f32>,
) -> Option<(String, Point3<f32>, gizmo::GizmoAxis, (Point3<f32>, Vector3<f32>))> {
    let selected = find_gizmo_object(objects, selected_ids, active_id, locked_ids)?;
    let world = selected.world_matrix();
    let pivot = Point3::new(world.w.x, world.w.y, world.w.z);
    let center = gizmo::project_point(view_projection, [pivot.x, pivot.y, pivot.z], width, height)?;
    let gizmo_length = (eye - pivot.to_vec()).magnitude().max(0.5) * 0.14;
    let endpoints = [gizmo::GizmoAxis::X, gizmo::GizmoAxis::Y, gizmo::GizmoAxis::Z].map(|axis| {
        let endpoint = pivot + axis.vector() * gizmo_length;
        let screen = gizmo::project_point(view_projection, [endpoint.x, endpoint.y, endpoint.z], width, height).unwrap_or(center);
        (axis, screen)
    });
    let (axis, _) = gizmo::pick_axis(
        gizmo::ScreenPoint { x: cursor_x as f32, y: cursor_y as f32 },
        center, endpoints, 11.0
    )?;
    let ray = viewport_ray(cursor_x, cursor_y, width, height, view_projection)?;
    Some((selected.id.clone(), pivot, axis, ray))
}

/// Собирает базовые матрицы выбранных корней и их потомков.
/// Заблокированные узлы остаются на месте, но обход продолжается к их детям.
fn collect_gizmo_preview_objects(
    objects: &[SceneObject<'_>],
    selected_ids: &HashSet<String>,
    locked_ids: &HashSet<String>,
) -> Vec<(String, Matrix4<f32>)> {
    let mut roots = Vec::new();

    for object in objects.iter().filter(|object| {
        selected_ids.contains(&object.id) && !locked_ids.contains(&object.id)
    }) {
        let mut parent_id = object.parent_id.as_deref();
        let mut has_selected_ancestor = false;

        while let Some(id) = parent_id {
            // Locked-родитель не входит в перемещаемую группу: выбранный ребёнок становится корнем.
            if selected_ids.contains(id) && !locked_ids.contains(id) {
                has_selected_ancestor = true;
                break;
            }
            parent_id = objects
                .iter()
                .find(|candidate| candidate.id == id)
                .and_then(|parent| parent.parent_id.as_deref());
        }

        if !has_selected_ancestor {
            roots.push(object.id.clone());
        }
    }

    let mut stack = roots;
    let mut visited = HashSet::new();
    let mut preview = Vec::new();

    while let Some(id) = stack.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }

        if let Some(object) = objects.iter().find(|object| object.id == id) {
            if !locked_ids.contains(&id) {
                preview.push((id.clone(), object.world_transform));
            }

            // Даже если текущий узел locked, его незаблокированные потомки
            // могут перемещаться независимо — так же работает state/scene.ts.
            stack.extend(
                objects
                    .iter()
                    .filter(|child| child.parent_id.as_deref() == Some(id.as_str()))
                    .map(|child| child.id.clone()),
            );
        }
    }

    preview
}

/// Применяет равномерный масштаб вокруг pivot к исходным world-матрицам.
fn apply_gizmo_scale_preview(
    objects: &mut [SceneObject<'_>],
    baseline: &[(String, Matrix4<f32>)],
    pivot: Point3<f32>,
    factor: f32,
) {
    let around_pivot = Matrix4::from_translation(pivot.to_vec())
        * Matrix4::from_scale(factor)
        * Matrix4::from_translation(-pivot.to_vec());

    for (id, original) in baseline {
        if let Some(object) = objects.iter_mut().find(|object| object.id == *id) {
            object.world_transform = around_pivot * *original;
        }
    }
}

/// Обновляет только world-матрицы; GPU buffers, descriptors и DFF не пересоздаются.
fn apply_gizmo_preview(
    objects: &mut [SceneObject<'_>],
    baseline: &[(String, Matrix4<f32>)],
    delta: Vector3<f32>,
) {
    for (id, original) in baseline {
        if let Some(object) = objects.iter_mut().find(|object| object.id == *id) {
            let mut world = *original;
            world.w.x += delta.x;
            world.w.y += delta.y;
            world.w.z += delta.z;
            object.world_transform = world;
        }
    }
}

/// Строит мировой луч по координатам нативного viewport.
fn viewport_ray(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    view_projection: Matrix4<f32>,
) -> Option<(Point3<f32>, Vector3<f32>)> {
    if width == 0 || height == 0 || x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
        return None;
    }

    let inverse = view_projection.invert()?;
    let ndc_x = (x as f32 / width as f32) * 2.0 - 1.0;
    // perspective_vk уже выполняет Y-flip для положительной Vulkan viewport.
    let ndc_y = (y as f32 / height as f32) * 2.0 - 1.0;
    let near = inverse.transform_point(Point3::new(ndc_x, ndc_y, 0.0));
    let far = inverse.transform_point(Point3::new(ndc_x, ndc_y, 1.0));
    let direction = far - near;
    let magnitude_squared = direction.magnitude2();
    if !magnitude_squared.is_finite() || magnitude_squared <= 1.0e-12 {
        return None;
    }
    Some((near, direction / magnitude_squared.sqrt()))
}

/// Möller–Trumbore: возвращает параметр луча для положительного пересечения.
fn ray_triangle(
    origin: Point3<f32>,
    direction: Vector3<f32>,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
) -> Option<f32> {
    let a = Point3::new(a[0], a[1], a[2]);
    let b = Point3::new(b[0], b[1], b[2]);
    let c = Point3::new(c[0], c[1], c[2]);
    let edge1 = b - a;
    let edge2 = c - a;
    let p = direction.cross(edge2);
    let determinant = edge1.dot(p);
    if determinant.abs() < 1.0e-7 { return None; }

    let inverse_determinant = 1.0 / determinant;
    let offset = origin - a;
    let u = offset.dot(p) * inverse_determinant;
    if !(0.0..=1.0).contains(&u) { return None; }

    let q = offset.cross(edge1);
    let v = direction.dot(q) * inverse_determinant;
    if v < 0.0 || u + v > 1.0 { return None; }

    let distance = edge2.dot(q) * inverse_determinant;
    (distance >= 0.0 && distance.is_finite()).then_some(distance)
}

/// Возвращает ближайший видимый объект; локальные лучи учитывают Parent/Child и scale.

#[cfg(test)]
mod picking_tests {
    use super::{ray_triangle, viewport_ray};
    use cgmath::{InnerSpace, Matrix4, Point3, SquareMatrix, Vector3};

    #[test]
    fn ray_triangle_returns_nearest_positive_intersection() {
        let distance = ray_triangle(
            Point3::new(0.25, 0.25, 1.0),
            Vector3::new(0.0, 0.0, -1.0),
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        );

        assert!((distance.unwrap_or_default() - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn ray_triangle_rejects_points_outside_triangle() {
        let distance = ray_triangle(
            Point3::new(1.5, 1.5, 1.0),
            Vector3::new(0.0, 0.0, -1.0),
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        );

        assert!(distance.is_none());
    }

    #[test]
    fn viewport_ray_rejects_coordinates_outside_viewport() {
        assert!(viewport_ray(-1, 0, 100, 100, Matrix4::identity()).is_none());
        assert!(viewport_ray(100, 0, 100, 100, Matrix4::identity()).is_none());
    }

    #[test]
    fn viewport_ray_builds_a_normalized_center_ray() {
        let (origin, direction) = viewport_ray(50, 50, 100, 100, Matrix4::identity())
            .expect("identity projection should produce a valid ray");

        assert!(origin.x.abs() < 1.0e-6);
        assert!(origin.y.abs() < 1.0e-6);
        assert!((direction.magnitude() - 1.0).abs() < 1.0e-6);
    }
}

fn pick_scene_object(
    objects: &[SceneObject<'_>],
    ray_origin: Point3<f32>,
    ray_direction: Vector3<f32>,
) -> Option<String> {
    let mut nearest: Option<(f32, String)> = None;

    for object in objects.iter().filter(|object| object.visible) {
        let world = object.world_matrix();
        let Some(inverse_world) = world.invert() else { continue };
        let local_origin = inverse_world.transform_point(ray_origin);
        let local_direction = inverse_world.transform_vector(ray_direction);

        for geometry in &object.geometries {
            for submesh in &geometry.submeshes {
                for triangle in submesh.cpu_indices.chunks_exact(3) {
                    let Some(&a) = geometry.cpu_vertices.get(triangle[0] as usize) else { continue };
                    let Some(&b) = geometry.cpu_vertices.get(triangle[1] as usize) else { continue };
                    let Some(&c) = geometry.cpu_vertices.get(triangle[2] as usize) else { continue };
                    let Some(local_distance) = ray_triangle(local_origin, local_direction, a, b, c) else {
                        continue;
                    };

                    // Сравниваем попадания в мировом пространстве: локальный t зависит от scale.
                    let local_hit = local_origin + local_direction * local_distance;
                    let world_hit = world.transform_point(local_hit);
                    let world_distance_squared = (world_hit - ray_origin).magnitude2();
                    if !world_distance_squared.is_finite() {
                        continue;
                    }

                    if nearest.as_ref().map_or(true, |(best, _)| world_distance_squared < *best) {
                        nearest = Some((world_distance_squared, object.id.clone()));
                    }
                }
            }
        }
    }

    nearest.map(|(_, id)| id)
}

pub fn start_on_hwnd(
    hwnd_val: isize,
    cam: SharedCam,
    scene_id: SceneId,
    on_pick: Option<PickCallback>,
    on_gizmo_drag: Option<GizmoDragCallback>,
    on_gizmo_rotate: Option<GizmoRotateCallback>,
    on_gizmo_scale: Option<GizmoScaleCallback>,
    on_gizmo_preview: Option<GizmoPreviewCallback>,
) -> Result<VkHandle> {
    let stop = Arc::new(AtomicBool::new(false));
    let resized = Arc::new(AtomicBool::new(true));
    let hidden = Arc::new(AtomicBool::new(false));
    let (commands, command_receiver) = bounded_command_queue(DEFAULT_RENDER_COMMAND_CAPACITY);
    let lifecycle = Arc::new(RendererLifecycle::new());
    let deferred_retirement = Arc::new(DeferredRetirementMetrics::default());

    let stop_thread = Arc::clone(&stop);
    let resized_thread = Arc::clone(&resized);
    let lifecycle_thread = Arc::clone(&lifecycle);
    let deferred_retirement_thread = Arc::clone(&deferred_retirement);
    let cam_thread = cam.clone();
    let on_pick_thread = on_pick.clone();
    let on_gizmo_drag_thread = on_gizmo_drag.clone();
    let on_gizmo_rotate_thread = on_gizmo_rotate.clone();
    let on_gizmo_scale_thread = on_gizmo_scale.clone();
    let on_gizmo_preview_thread = on_gizmo_preview.clone();

    let thread = std::thread::Builder::new()
        .name("vk-render".into())
        .spawn(move || {
            let hwnd = HWND(hwnd_val as *mut _);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_render(
                    hwnd,
                    &stop_thread,
                    &resized_thread,
                    &cam_thread,
                    command_receiver,
                    &lifecycle_thread,
                    deferred_retirement_thread,
                    scene_id,
                    on_pick_thread,
                    on_gizmo_drag_thread,
                    on_gizmo_rotate_thread,
                    on_gizmo_scale_thread,
                    on_gizmo_preview_thread,
                )
            }));

            match result {
                Ok(Ok(())) => lifecycle_thread.mark_stopped(),
                Ok(Err(error)) => {
                    lifecycle_thread.mark_failed(format!("{error:#}"));
                    eprintln!("[vulkan] render loop ended: {error:#}");
                }
                Err(_) => {
                    lifecycle_thread.mark_failed("Vulkan render thread panicked");
                    eprintln!("[vulkan] render thread panicked");
                }
            }
        })
        .context("spawn vk-render thread")?;

    Ok(VkHandle {
        hwnd: hwnd_val,
        scene: scene_id,
        stop,
        resized,
        hidden,
        commands,
        lifecycle,
        deferred_retirement,
        thread: Some(thread),
    })
}

pub fn resize(h: &VkHandle, x: i32, y: i32, w: i32, h_: i32) {
    unsafe {
        let flags = if h.hidden.load(Ordering::Relaxed) {
            SWP_NOACTIVATE
        } else {
            SWP_NOACTIVATE | SWP_SHOWWINDOW
        };
        let _ = SetWindowPos(
            HWND(h.hwnd as *mut _),
            HWND_TOP,
            x,
            y,
            w.max(1),
            h_.max(1),
            flags,
        );
    }
    h.resized.store(true, Ordering::Relaxed);
}

pub fn stop(mut h: VkHandle) -> Result<()> {
    h.request_stop();
    h.join()
}

pub fn set_visible(h: &VkHandle, visible: bool) {
    h.hidden.store(!visible, Ordering::Relaxed);
    unsafe {
        let _ = ShowWindow(
            HWND(h.hwnd as *mut _),
            if visible { SW_SHOW } else { SW_HIDE },
        );
    }
}

/// Ставит замену Editor Scene в последовательную GPU command queue.
pub fn replace_scene(handle: &VkHandle, objects: Vec<SceneObjectSpec>) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Замена объектов доступна только в Editor Scene".into());
    }
    handle.commands.submit(RendererCommand::ReplaceScene(objects)).map(|_| ())
}

/// Ставит world batch в append-поток, не удаляя уже загруженную геометрию.
pub fn append_scene(handle: &VkHandle, specs: Vec<SceneObjectSpec>, clear_existing: bool) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Добавление объектов доступно только в Editor Scene".into());
    }
    handle.commands.submit(RendererCommand::AppendScene { specs, clear_existing }).map(|_| ())
}

/// Переключает режим отображения Transform Gizmo без пересоздания сцены.
pub fn set_gizmo_mode(handle: &VkHandle, mode: GizmoMode) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Transform Gizmo доступен только в Editor Scene".into());
    }
    handle.commands.submit(RendererCommand::SetGizmoMode(mode)).map(|_| ())
}

/// Обновляет настройки SHIFT-привязки Move/Rotate/Scale.
pub fn set_gizmo_snap_settings(
    handle: &VkHandle,
    enabled: bool,
    move_step: f32,
    rotate_step_degrees: f32,
    scale_step: f32,
) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Привязка Transform Gizmo доступна только в Editor Scene".into());
    }
    if !move_step.is_finite()
        || !(0.001..=1000.0).contains(&move_step)
        || !rotate_step_degrees.is_finite()
        || !(0.1..=180.0).contains(&rotate_step_degrees)
        || !scale_step.is_finite()
        || !(0.001..=10.0).contains(&scale_step)
    {
        return Err("Некорректные значения привязки Transform Gizmo".into());
    }
    handle.commands.submit(RendererCommand::SetGizmoSnapSettings {
        enabled,
        move_step,
        rotate_step_degrees,
        scale_step,
    }).map(|_| ())
}

/// Передаёт набор выделенных ID в render thread для подсветки объектов.
pub fn set_selection(handle: &VkHandle, ids: Vec<String>, active_id: Option<String>) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Выделение доступно только в Editor Scene".into());
    }
    handle.commands.submit(RendererCommand::SetSelection { ids, active_id }).map(|_| ())
}

/// Передаёт locked ID отдельно от scene replacement, не пересоздавая GPU-ресурсы.
pub fn set_locked_objects(handle: &VkHandle, ids: Vec<String>) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Блокировка доступна только в Editor Scene".into());
    }
    handle.commands.submit(RendererCommand::SetLockedObjects(ids)).map(|_| ())
}

/// Ставит reset камеры в render thread, сохраняя единого владельца scene state.
pub fn reset_camera(handle: &VkHandle) -> Result<(), String> {
    handle
        .commands
        .submit(RendererCommand::ResetCamera)
        .map(|_| ())
}

/// Наводит камеру на центр загруженной карты после завершения ReplaceScene.
pub fn focus_camera(handle: &VkHandle, target: [f32; 3], distance: f32) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Фокус камеры карты доступен только в Editor Scene".into());
    }
    if !target.iter().all(|value| value.is_finite())
        || !distance.is_finite()
        || !(8.0..=3000.0).contains(&distance)
    {
        return Err("Некорректная цель или дистанция фокусировки камеры".into());
    }
    handle
        .commands
        .submit(RendererCommand::FocusCamera { target, distance })
        .map(|_| ())
}

pub fn spawn_object(
    handle: &VkHandle,
    gta_root: String,
    model: String,
    position: [f32; 3],
) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Создание объектов доступно только в Editor Scene".into());
    }

    handle
        .commands
        .submit(RendererCommand::SpawnModel {
            gta_root,
            model,
            position,
        })
        .map(|_| ())
}

pub fn load_texture(handle: &VkHandle, gta_root: String, txd: String) -> Result<(), String> {
    if handle.scene != SceneId::Editor {
        return Err("Загрузка TXD доступна только в Editor Scene".into());
    }

    handle
        .commands
        .submit(RendererCommand::LoadTexture { gta_root, txd })
        .map(|_| ())
}

pub fn preview_asset(handle: &VkHandle, request: AssetPreviewRequest) -> Result<(), String> {
    if handle.scene != SceneId::AssetPreview {
        return Err("Команда доступна только в AssetPreview Scene".into());
    }

    handle
        .commands
        .submit(RendererCommand::AssetPreview(request))
        .map(|_| ())
}

/// Возвращает lifecycle и статистику command queue для Diagnostics.
pub fn runtime_snapshot(handle: &VkHandle) -> RendererRuntimeSnapshot {
    handle
        .lifecycle
        .snapshot(&handle.commands, &handle.deferred_retirement)
}

fn write_tex_set(gpu: &Gpu, set: vk::DescriptorSet, tex: &Texture<'_>) {
    let info = [vk::DescriptorImageInfo::default()
        .sampler(tex.sampler)
        .image_view(tex.view)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
    let write = vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(0)
        .dst_array_element(0)
        .descriptor_count(1)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .image_info(&info);
    let writes = [write];
    unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
}

fn load_asset_preview_object<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    txd_name: Option<&str>,
    texture_cache: &mut scene::TextureCache<'gpu>,
    mesh_cache: &mut scene::MeshCache<'gpu>,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
) -> Result<SceneObject<'gpu>> {
    dff_parser::validate_dff_name(model).map_err(anyhow::Error::msg)?;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        scene::load_dff_to_scene_with_txd(
            gpu,
            root,
            model,
            txd_name,
            [0.0, 0.0, 0.0],
            fallback_set,
            descriptor_pool,
            descriptor_set_layout,
            texture_cache,
            mesh_cache,
            &|g, s, t| write_tex_set(g, s, t),
        )
    }));

    match result {
        Ok(result) => result,

        Err(_) => Err(anyhow::anyhow!(
            "DFF parser panicked while loading Preview model: {model}"
        )),
    }
}

fn retire_asset_preview_scene<'gpu>(
    scenes: &mut SceneStore<SceneObject<'gpu>>,
    deferred_scene_objects: &mut DeferredDropQueue<Vec<SceneObject<'gpu>>>,
    retire_after_serial: u64,
) {
    // Старые объекты сохраняют DescriptorSet, Buffer и Texture до fence watermark.
    let previous = std::mem::take(scenes.objects_mut(SceneId::AssetPreview));

    if !previous.is_empty() {
        let resource_count = previous.len();
        deferred_scene_objects.retire(retire_after_serial, previous, resource_count);
    }
}

/// Данные одной отложенной команды SpawnModel.
struct PendingSpawnModel {
    gta_root: String,
    model: String,
    position: [f32; 3],
    preferred_txd: Option<String>,
    /// Включает сохранение исходного масштаба DFF для GTA World.
    world_geometry: bool,
    /// Индекс объекта присутствует только у заданий транзакции ReplaceScene.
    scene_index: Option<usize>,
}

/// Результат CPU-подготовки. Внутри нет Vulkan handles — только статус задачи.
struct PreparedSpawnModel {
    request: PendingSpawnModel,
    result: std::result::Result<scene::PreparedSceneCpuAssets, String>,
}

/// Ограниченный пул CPU workers. Все GPU-операции остаются на render thread.
struct SpawnAssetWorkers {
    request_tx: SyncSender<PendingSpawnModel>,
    result_rx: Receiver<PreparedSpawnModel>,
    _threads: Vec<JoinHandle<()>>,
}

impl SpawnAssetWorkers {
    fn new(worker_count: usize) -> Result<Self> {
        let (request_tx, request_rx) = sync_channel::<PendingSpawnModel>(8);
        let (result_tx, result_rx) = sync_channel::<PreparedSpawnModel>(8);
        let shared_rx = Arc::new(Mutex::new(request_rx));
        let mut threads = Vec::with_capacity(worker_count);

        for worker_index in 0..worker_count {
            let requests = Arc::clone(&shared_rx);
            let results = result_tx.clone();
            let worker = std::thread::Builder::new()
                .name(format!("samp-asset-worker-{worker_index}"))
                .spawn(move || loop {
                    // Блокировка удерживается только на время получения задания.
                    let request = {
                        let receiver = match requests.lock() {
                            Ok(receiver) => receiver,
                            Err(_) => break,
                        };
                        match receiver.recv() {
                            Ok(request) => request,
                            Err(_) => break,
                        }
                    };

                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        scene::prepare_scene_cpu_assets(
                            &request.gta_root,
                            &request.model,
                            request.preferred_txd.as_deref(),
                            request.world_geometry,
                        )
                    }))
                    .map_err(|_| format!("CPU asset worker panicked: {}", request.model))
                    .and_then(|result| result.map_err(|error| format!("{error:#}")));

                    if results.send(PreparedSpawnModel { request, result }).is_err() {
                        break;
                    }
                })
                .context("Не удалось запустить CPU asset worker")?;
            threads.push(worker);
        }

        Ok(Self {
            request_tx,
            result_rx,
            _threads: threads,
        })
    }
}

/// Очередь SpawnModel и состояние двух независимых CPU-подготовок.
struct PendingSpawnGpu<'gpu> {
    gta_root: String,
    model: String,
    position: [f32; 3],
    object: scene::PendingSceneObject<'gpu>,
}

/// Очередь SpawnModel и состояние CPU/GPU-подготовки.
struct PendingSpawnModels<'gpu> {
    scheduler: UploadScheduler<PendingSpawnModel>,
    workers: SpawnAssetWorkers,
    in_flight: usize,
    /// Ровно один активный GPU upload сохраняет FIFO и ограничивает staging.
    pending_upload: Option<PendingSpawnGpu<'gpu>>,
}

impl<'gpu> PendingSpawnModels<'gpu> {
    fn new() -> Result<Self> {
        Ok(Self {
            scheduler: UploadScheduler::with_limits(
                UploadBudget {
                    max_bytes: 32 * 1024 * 1024,
                    max_jobs: 1,
                    promotion_after_frames: 120,
                },
                UploadQueueLimits {
                    max_jobs: 256,
                    max_bytes: 256 * 1024 * 1024,
                },
            ),
            workers: SpawnAssetWorkers::new(2)?,
            in_flight: 0,
            pending_upload: None,
        })
    }

    fn has_pending(&self) -> bool {
        self.scheduler.queued_jobs() > 0 || self.in_flight > 0 || self.pending_upload.is_some()
    }
}

/// Незавершённая транзакция восстановления Editor Scene.
///
/// Новые GPU-объекты создаются по одному за кадр. Текущая сцена остаётся
/// активной до полного успеха, поэтому пользователь не видит частичную карту.
struct PendingSceneReplacement<'gpu> {
    specs: Vec<SceneObjectSpec>,
    scheduler: UploadScheduler<usize>,
    /// CPU-парсинг DFF/TXD выполняется вне render thread.
    workers: SpawnAssetWorkers,
    in_flight: usize,
    /// CPU payload, material metadata и GPU upload остаются вместе до готовности.
    pending_upload: Option<(usize, scene::PendingSceneObject<'gpu>)>,
    objects: Vec<SceneObject<'gpu>>,
    world_matrices: HashMap<String, Matrix4<f32>>,
    skipped_objects: usize,
    /// Append-поток публикует каждый готовый объект сразу после GPU fence.
    append_mode: bool,
    completed_objects: usize,
}

/// Оценивает стоимость подготовки модели по loose DFF, если он доступен.
/// Для моделей из IMG используется консервативная оценка, чтобы очередь
/// сохраняла ограничение даже до распаковки архива.
fn estimate_scene_model_bytes(spec: &SceneObjectSpec) -> u64 {
    const IMG_MODEL_ESTIMATE: u64 = 4 * 1024 * 1024;

    if dff_parser::validate_dff_name(&spec.model).is_err() {
        return IMG_MODEL_ESTIMATE;
    }

    let stem = spec.model
        .strip_suffix(".dff")
        .or_else(|| spec.model.strip_suffix(".DFF"))
        .unwrap_or(&spec.model);
    let path = std::path::Path::new(&spec.gta_root)
        .join("models")
        .join(format!("{stem}.dff"));

    let dff_bytes = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => metadata.len().max(1),
        _ => IMG_MODEL_ESTIMATE,
    };

    // TXD тоже создаёт GPU-ресурсы, поэтому учитываем его размер в бюджете.
    // Для отсутствующего loose TXD оставляем оценку DFF: архивный путь не читаем
    // синхронно только ради статистики планировщика.
    let txd_bytes = spec
        .txd_name
        .as_deref()
        .filter(|name| txd_parser::validate_txd_name(name).is_ok())
        .and_then(|name| {
            let txd_path = std::path::Path::new(&spec.gta_root)
                .join("models")
                .join(format!("{name}.txd"));
            std::fs::symlink_metadata(txd_path)
                .ok()
                .filter(|metadata| metadata.file_type().is_file())
                .map(|metadata| metadata.len())
        })
        .unwrap_or(0);

    dff_bytes.saturating_add(txd_bytes).max(1)
}

/// Находит видимые объекты и всех их предков, чтобы приоритетная очередь
/// никогда не загружала видимого Child раньше необходимого Parent.
fn collect_visible_scene_dependencies(specs: &[SceneObjectSpec]) -> HashSet<String> {
    let parents = specs
        .iter()
        .map(|spec| (spec.id.as_str(), spec.parent_id.as_deref()))
        .collect::<HashMap<_, _>>();
    let mut required = HashSet::new();

    for spec in specs.iter().filter(|spec| spec.visible) {
        let mut current = Some(spec.id.as_str());
        while let Some(id) = current {
            if !required.insert(id.to_string()) {
                // Предок уже обработан: вся его цепочка также добавлена.
                break;
            }
            current = parents.get(id).copied().flatten();
        }
    }

    required
}

/// Загружает пакет задач pending-сцены в пределах бюджета кадра.
///
/// Возвращает true, если на этом кадре выполнялась работа над новой сценой.
fn advance_pending_scene_replacement<'gpu>(
    pending_scene: &mut Option<PendingSceneReplacement<'gpu>>,
    gpu: &'gpu Gpu,
    texture_cache: &mut scene::TextureCache<'gpu>,
    mesh_cache: &mut scene::MeshCache<'gpu>,
    deferred_scene_objects: &mut DeferredDropQueue<Vec<SceneObject<'gpu>>>,
    frame_fences: &FrameFenceTracker,
    frame_serial: u64,
    scenes: &mut SceneStore<SceneObject<'gpu>>,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
    upload_budget: &mut UploadFrameBudget,
    lifecycle: &RendererLifecycle,
) -> Result<bool> {
    let Some(pending) = pending_scene.as_mut() else {
        return Ok(false);
    };

    // Продвигаем уже созданный PendingSceneObject до завершения fence.
    // Сначала заканчиваем mutable borrow upload, затем извлекаем его из Option.
    let upload_ready = if let Some((_, upload)) = pending.pending_upload.as_mut() {
        upload.advance(upload_budget, texture_cache)?;
        upload.is_complete()
    } else {
        false
    };

    if upload_ready {
        let (spec_index, upload) = pending.pending_upload.take()
            .ok_or_else(|| anyhow::anyhow!("PendingSceneObject исчез до финализации"))?;
        let (assets, completed, uploaded_textures) = upload.into_completed()?;
        lifecycle.record_scene_gpu_uploaded();
        let spec = pending.specs.get(spec_index)
            .ok_or_else(|| anyhow::anyhow!("Не найден SceneObjectSpec #{spec_index}"))?;

        let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scene::load_prepared_dff_to_scene_with_uploads(
                gpu, &spec.gta_root, &spec.model, spec.position, assets, Some(completed),
                Some(uploaded_textures), fallback_set, descriptor_pool, descriptor_set_layout,
                texture_cache, mesh_cache,
                &|g, set, texture| write_tex_set(g, set, texture),
            )
        }));

        let mut object = match loaded {
            Ok(Ok(object)) => object,
            Ok(Err(error)) => {
                eprintln!("[vulkan] ReplaceScene: финализация {} завершилась ошибкой: {error:#}", spec.model);
                if spec.world_geometry {
                    pending.skipped_objects = pending.skipped_objects.saturating_add(1);
                    lifecycle.record_scene_skipped();
                    return Ok(true);
                }
                *pending_scene = None;
                return Ok(true);
            }
            Err(_) => {
                eprintln!("[vulkan] ReplaceScene: финализатор {} завершился panic", spec.model);
                if spec.world_geometry {
                    pending.skipped_objects = pending.skipped_objects.saturating_add(1);
                    lifecycle.record_scene_skipped();
                    return Ok(true);
                }
                *pending_scene = None;
                return Ok(true);
            }
        };

        object.id = spec.id.clone();
        object.pos = spec.position;
        object.rot = spec.rotation_deg.map(f32::to_radians);
        object.scale = spec.scale;
        object.visible = spec.visible;
        object.world_geometry = spec.world_geometry;
        object.parent_id = spec.parent_id.clone();

        let local = object.local_matrix();
        object.world_transform = if let Some(parent_id) = object.parent_id.as_deref() {
            let Some(parent_world) = pending.world_matrices.get(parent_id) else {
                eprintln!("[vulkan] ReplaceScene отменена: отсутствует матрица родителя {parent_id}");
                if spec.world_geometry { lifecycle.record_scene_skipped(); }
                *pending_scene = None;
                return Ok(true);
            };
            *parent_world * local
        } else {
            local
        };

        pending.world_matrices.insert(object.id.clone(), object.world_transform);
        if pending.append_mode {
            // Публикуем готовый объект сразу; существующая геометрия не пересоздаётся.
            scenes.objects_mut(SceneId::Editor).push(object);
            pending.completed_objects = pending.completed_objects.saturating_add(1);
            lifecycle.record_scene_published();
        } else {
            pending.objects.push(object);
        }
        return Ok(true);
    }

    // Получаем CPU payload и превращаем его в PendingSceneObject.
    if pending.in_flight > 0 {
        match pending.workers.result_rx.try_recv() {
            Ok(prepared) => {
                pending.in_flight = pending.in_flight.saturating_sub(1);
                let spec_index = prepared.request.scene_index
                    .ok_or_else(|| anyhow::anyhow!("CPU worker вернул SpawnModel в ReplaceScene"))?;
                let spec = pending.specs.get(spec_index)
                    .ok_or_else(|| anyhow::anyhow!("CPU worker вернул неизвестный индекс SceneObject"))?;

                let assets = match prepared.result {
                    Ok(assets) => {
                        lifecycle.record_scene_cpu_prepared();
                        assets
                    }
                    Err(error) => {
                        lifecycle.record_scene_skipped();
                        eprintln!("[vulkan] GTA World: модель {} пропущена при CPU-подготовке: {error}", spec.model);
                        if spec.world_geometry {
                            pending.skipped_objects = pending.skipped_objects.saturating_add(1);
                            return Ok(true);
                        }
                        *pending_scene = None;
                        return Ok(true);
                    }
                };

                let cached_geometries = scene::cached_geometry_mask(
                    &spec.gta_root,
                    &spec.model,
                    &assets,
                    mesh_cache,
                );
                match scene::PendingSceneObject::new(
                    gpu,
                    &spec.gta_root,
                    spec.id.clone(),
                    assets,
                    cached_geometries,
                ) {
                    Ok(upload) => pending.pending_upload = Some((spec_index, upload)),
                    Err(error) => {
                        lifecycle.record_scene_skipped();
                        eprintln!("[vulkan] GTA World: модель {} пропущена при создании upload: {error:#}", spec.model);
                        if spec.world_geometry {
                            pending.skipped_objects = pending.skipped_objects.saturating_add(1);
                        } else {
                            *pending_scene = None;
                        }
                    }
                }
                return Ok(true);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                anyhow::bail!("CPU asset worker result channel disconnected для Editor Scene");
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(true),
        }
    }

    // Атомарно публикуем сцену только после завершения всех объектов.
    if pending.scheduler.queued_jobs() == 0 && pending.in_flight == 0 && pending.pending_upload.is_none() {
        let loaded_objects = if pending.append_mode { pending.completed_objects } else { pending.objects.len() };
        let completed_count = loaded_objects.saturating_add(pending.skipped_objects);
        if completed_count != pending.specs.len() {
            anyhow::bail!(
                "Editor Scene завершилась неполной: готово {}, пропущено {} из {} объектов",
                loaded_objects,
                pending.skipped_objects,
                pending.specs.len()
            );
        }
        let skipped_objects = pending.skipped_objects;
        let append_mode = pending.append_mode;
        if append_mode { lifecycle.finish_scene_streaming(); }
        if append_mode {
            *pending_scene = None;
            eprintln!(
                "[vulkan] Editor Scene append завершён: добавлено {}, пропущено {}, всего {}",
                loaded_objects, skipped_objects, scenes.objects(SceneId::Editor).len()
            );
        } else {
            let replacement = std::mem::take(&mut pending.objects);
            *pending_scene = None;
            let previous = std::mem::replace(scenes.objects_mut(SceneId::Editor), replacement);
            if !previous.is_empty() {
                let resource_count = previous.len();
                deferred_scene_objects.retire(frame_fences.latest_submitted_serial(), previous, resource_count);
            }
            eprintln!(
                "[vulkan] Editor Scene восстановлена: {} объектов, пропущено {}",
                scenes.objects(SceneId::Editor).len(), skipped_objects
            );
        }
        return Ok(true);
    }

    // Parent-before-child сохраняется scheduler-ом: следующая CPU-задача
    // отправляется только после завершения GPU upload предыдущего объекта.
    let (jobs, _stats) = pending.scheduler.take_frame_batch(frame_serial);
    let Some(job) = jobs.into_iter().next() else { return Ok(true); };
    let spec_index = job.payload;
    let spec = pending.specs.get(spec_index)
        .ok_or_else(|| anyhow::anyhow!("Очередь Editor Scene содержит неизвестный индекс"))?;
    pending.workers.request_tx.send(PendingSpawnModel {
        gta_root: spec.gta_root.clone(),
        model: spec.model.clone(),
        position: spec.position,
        preferred_txd: spec.txd_name.clone(),
        world_geometry: spec.world_geometry,
        scene_index: Some(spec_index),
    }).map_err(|_| anyhow::anyhow!("CPU asset worker request channel disconnected для Editor Scene"))?;
    pending.in_flight = pending.in_flight.saturating_add(1);
    Ok(true)
}

/// Передаёт DFF/TXD CPU workers и применяет готовый результат на render thread.
/// За кадр обрабатывается не более одного результата или отправки задания.
fn advance_pending_spawn_models<'gpu>(
    pending_spawns: &mut PendingSpawnModels<'gpu>,
    gpu: &'gpu Gpu,
    texture_cache: &mut scene::TextureCache<'gpu>,
    mesh_cache: &mut scene::MeshCache<'gpu>,
    scenes: &mut SceneStore<SceneObject<'gpu>>,
    frame_serial: u64,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
    upload_budget: &mut UploadFrameBudget,
) -> Result<bool> {
    // GPU upload имеет приоритет над приёмом новых CPU результатов.
    if let Some(active) = pending_spawns.pending_upload.as_mut() {
        active.object.advance(upload_budget, texture_cache)?;
        if !active.object.is_complete() {
            return Ok(true);
        }

        let active = pending_spawns.pending_upload.take()
            .ok_or_else(|| anyhow::anyhow!("Pending SpawnModel исчез до финализации"))?;
        let (assets, completed, uploaded_textures) = active.object.into_completed()?;
        let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scene::load_prepared_dff_to_scene_with_uploads(
                gpu, &active.gta_root, &active.model, active.position, assets, Some(completed),
                Some(uploaded_textures), fallback_set, descriptor_pool, descriptor_set_layout,
                texture_cache, mesh_cache,
                &|g, set, texture| write_tex_set(g, set, texture),
            )
        }));

        match loaded {
            Ok(Ok(object)) => {
                scenes.objects_mut(SceneId::Editor).push(object);
                eprintln!("[vulkan] SpawnModel incremental upload complete: {}", active.model);
            }
            Ok(Err(error)) => eprintln!("[vulkan] SpawnModel {} finalize failed: {error:#}", active.model),
            Err(_) => eprintln!("[vulkan] SpawnModel {} finalizer panicked", active.model),
        }
        return Ok(true);
    }

    match pending_spawns.workers.result_rx.try_recv() {
        Ok(prepared) => {
            pending_spawns.in_flight = pending_spawns.in_flight.saturating_sub(1);
            let PendingSpawnModel { gta_root, model, position, .. } = prepared.request;
            match prepared.result {
                Ok(assets) => {
                    let cached_geometries = scene::cached_geometry_mask(
                        &gta_root,
                        &model,
                        &assets,
                        mesh_cache,
                    );
                    match scene::PendingSceneObject::new(
                        gpu,
                        &gta_root,
                        model.clone(),
                        assets,
                        cached_geometries,
                    ) {
                    Ok(object) => pending_spawns.pending_upload = Some(PendingSpawnGpu {
                        gta_root, model, position, object,
                    }),
                    Err(error) => eprintln!("[vulkan] SpawnModel {model} could not create pending upload: {error:#}"),
                    }
                }
                Err(error) => eprintln!("[vulkan] SpawnModel {model} CPU preparation failed: {error}"),
            }
            return Ok(true);
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            anyhow::bail!("CPU asset worker result channel disconnected");
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => {}
    }

    // Не накапливаем больше двух активных CPU задач.
    if pending_spawns.in_flight < 2 {
        let (jobs, _stats) = pending_spawns.scheduler.take_frame_batch(frame_serial);
        if let Some(job) = jobs.into_iter().next() {
            pending_spawns.workers.request_tx.send(job.payload)
                .map_err(|_| anyhow::anyhow!("CPU asset worker request channel disconnected"))?;
            pending_spawns.in_flight = pending_spawns.in_flight.saturating_add(1);
            return Ok(true);
        }
    }
    Ok(false)
}

/// Исполняет одну команду строго на render thread.
/// Вызовов Vulkan из Tauri/UI producer threads здесь нет.
fn process_renderer_command<'gpu>(
    command: RendererCommand,
    gpu: &'gpu Gpu,
    scene_id: SceneId,
    cam: &Mutex<camera::Camera>,
    scenes: &mut SceneStore<SceneObject<'gpu>>,
    texture_cache: &mut scene::TextureCache<'gpu>,
    mesh_cache: &mut scene::MeshCache<'gpu>,
    selected_object_ids: &mut HashSet<String>,
    active_object_id: &mut Option<String>,
    locked_object_ids: &mut HashSet<String>,
    gizmo_mode: &mut GizmoMode,
    gizmo_snap_settings: &mut GizmoSnapSettings,
    current_texture: &mut Texture<'gpu>,
    deferred_scene_objects: &mut DeferredDropQueue<Vec<SceneObject<'gpu>>>,
    frame_fences: &mut FrameFenceTracker,
    pending_scene_replacement: &mut Option<PendingSceneReplacement<'gpu>>,
    pending_spawns: &mut PendingSpawnModels<'gpu>,
    lifecycle: &RendererLifecycle,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
) -> Result<()> {
    match command {
        RendererCommand::SetSelection { ids, active_id } => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("SetSelection получена не для Editor Scene");
            }
            *selected_object_ids = ids.into_iter().collect();
            *active_object_id = active_id.filter(|id| selected_object_ids.contains(id));
        }

        RendererCommand::SetLockedObjects(ids) => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("SetLockedObjects получена не для Editor Scene");
            }
            *locked_object_ids = ids.into_iter().collect();
        }

        RendererCommand::SetGizmoMode(mode) => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("SetGizmoMode получена не для Editor Scene");
            }
            *gizmo_mode = mode;
        }

        RendererCommand::SetGizmoSnapSettings {
            enabled,
            move_step,
            rotate_step_degrees,
            scale_step,
        } => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("SetGizmoSnapSettings получена не для Editor Scene");
            }
            if !move_step.is_finite()
                || !(0.001..=1000.0).contains(&move_step)
                || !rotate_step_degrees.is_finite()
                || !(0.1..=180.0).contains(&rotate_step_degrees)
                || !scale_step.is_finite()
                || !(0.001..=10.0).contains(&scale_step)
            {
                anyhow::bail!("Некорректные значения привязки Transform Gizmo");
            }
            *gizmo_snap_settings = GizmoSnapSettings {
                enabled,
                move_step,
                rotate_step_degrees,
                scale_step,
            };
        }

        RendererCommand::ReplaceScene(specs) => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("ReplaceScene получена не для Editor Scene");
            }

            // Сначала проверяем всю иерархию: ошибки Parent/Child не должны
            // запускать длительную загрузку и не должны затрагивать активную сцену.
            let order = scene::scene_hierarchy_order(&specs)?;
            let mut scheduler = UploadScheduler::with_limits(
                UploadBudget {
                    max_bytes: 32 * 1024 * 1024,
                    // Одна модель за кадр: её DFF/TXD и GPU batch могут быть тяжёлыми.
                    max_jobs: 1,
                    promotion_after_frames: 120,
                },
                UploadQueueLimits {
                    max_jobs: 4096,
                    // CPU scheduler хранит только индексы/метаданные; 16 GiB позволяют принять стартовую GTA map batch.
                    max_bytes: 16 * 1024 * 1024 * 1024,
                },
            );

            // Видимые объекты и вся их цепочка родителей получают высокий приоритет.
            // Это сохраняет parent-before-child даже при обходе нескольких веток.
            let visible_dependencies = collect_visible_scene_dependencies(&specs);
            for spec_index in order {
                let spec = &specs[spec_index];
                let estimated_bytes = estimate_scene_model_bytes(spec);
                let priority = if visible_dependencies.contains(&spec.id) {
                    UploadPriority::Visible
                } else {
                    UploadPriority::Background
                };
                scheduler
                    .enqueue(
                        spec_index as u64,
                        priority,
                        estimated_bytes,
                        spec_index,
                    )
                    .map_err(|job| anyhow::anyhow!(
                        "Очередь загрузки сцены переполнена на модели {} ({} байт)",
                        specs[job.payload].model,
                        job.estimated_bytes
                    ))?;
            }

            *pending_scene_replacement = Some(PendingSceneReplacement {
                objects: Vec::with_capacity(specs.len()),
                world_matrices: HashMap::with_capacity(specs.len()),
                workers: SpawnAssetWorkers::new(2)?,
                in_flight: 0,
                pending_upload: None,
                specs,
                scheduler,
                skipped_objects: 0,
                append_mode: false,
                completed_objects: 0,
            });

            eprintln!(
                "[vulkan] Начата поэтапная загрузка Editor Scene: {} объектов",
                pending_scene_replacement
                    .as_ref()
                    .map_or(0, |pending| pending.scheduler.queued_jobs())
            );
        }

        RendererCommand::AppendScene { specs, clear_existing } => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("AppendScene получена не для Editor Scene");
            }
            if specs.len() > 256 {
                anyhow::bail!("AppendScene принимает не более 256 объектов за пакет");
            }
            let order = scene::scene_hierarchy_order(&specs)?;
            let mut ids = HashSet::with_capacity(specs.len());
            for spec in &specs {
                if spec.id.trim().is_empty() || !ids.insert(spec.id.clone()) {
                    anyhow::bail!("AppendScene содержит пустой или повторяющийся ID: {}", spec.id);
                }
            }
            lifecycle.begin_scene_batch(specs.len(), clear_existing);

            if clear_existing {
                // Удаляем старую сцену на render thread; GPU-ресурсы освобождаются после fence.
                let previous = std::mem::take(scenes.objects_mut(SceneId::Editor));
                if !previous.is_empty() {
                    let count = previous.len();
                    deferred_scene_objects.retire(frame_fences.latest_submitted_serial(), previous, count);
                }
                selected_object_ids.clear();
                *active_object_id = None;
                *pending_scene_replacement = None;
            }

            if let Some(pending) = pending_scene_replacement.as_mut() {
                if !pending.append_mode {
                    anyhow::bail!("Нельзя добавлять world batch во время ReplaceScene");
                }
                let base = pending.specs.len();
                let existing: HashSet<&str> = pending.specs.iter().map(|item| item.id.as_str()).collect();
                for spec in &specs {
                    if existing.contains(spec.id.as_str())
                        || scenes.objects(SceneId::Editor).iter().any(|item| item.id == spec.id)
                    {
                        anyhow::bail!("AppendScene: ID объекта уже существует: {}", spec.id);
                    }
                }
                let visible = collect_visible_scene_dependencies(&specs);
                for index in order {
                    let spec = &specs[index];
                    pending.scheduler.enqueue(
                        (base + index) as u64,
                        if visible.contains(&spec.id) { UploadPriority::Visible } else { UploadPriority::Background },
                        estimate_scene_model_bytes(spec),
                        base + index,
                    ).map_err(|job| anyhow::anyhow!(
                        "Очередь AppendScene переполнена на модели {} ({} байт)",
                        specs[job.payload.saturating_sub(base)].model, job.estimated_bytes
                    ))?;
                }
                pending.specs.extend(specs);
            } else {
                let mut scheduler = UploadScheduler::with_limits(
                    UploadBudget { max_bytes: 32 * 1024 * 1024, max_jobs: 1, promotion_after_frames: 120 },
                    // Оценка 4 MiB на IMG-модель — консервативная; очередь хранит индексы, не payload.
                    UploadQueueLimits { max_jobs: 65_536, max_bytes: 512 * 1024 * 1024 * 1024 },
                );
                let visible = collect_visible_scene_dependencies(&specs);
                for index in order {
                    let spec = &specs[index];
                    scheduler.enqueue(
                        index as u64,
                        if visible.contains(&spec.id) { UploadPriority::Visible } else { UploadPriority::Background },
                        estimate_scene_model_bytes(spec), index,
                    ).map_err(|job| anyhow::anyhow!(
                        "Очередь AppendScene переполнена на модели {} ({} байт)",
                        specs[job.payload].model, job.estimated_bytes
                    ))?;
                }
                *pending_scene_replacement = Some(PendingSceneReplacement {
                    specs, scheduler, workers: SpawnAssetWorkers::new(2)?,
                    in_flight: 0, pending_upload: None, objects: Vec::new(),
                    world_matrices: HashMap::new(), skipped_objects: 0,
                    append_mode: true, completed_objects: 0,
                });
            }
            eprintln!("[vulkan] AppendScene принят: пакет {}, в сцене {}", ids.len(), scenes.objects(SceneId::Editor).len());
        }

        RendererCommand::SpawnModel {
            gta_root,
            model,
            position,
        } => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("SpawnModel получена не для Editor Scene");
            }

            dff_parser::validate_dff_name(&model).map_err(anyhow::Error::msg)?;
            if !position.iter().all(|value| value.is_finite()) {
                anyhow::bail!("Некорректные координаты DFF: {model}");
            }

            // Loose DFF оцениваем по размеру файла; IMG получает безопасную
            // оценку по умолчанию, поскольку архив не читаем на render thread.
            let stem = model
                .strip_suffix(".dff")
                .or_else(|| model.strip_suffix(".DFF"))
                .unwrap_or(&model);
            let dff_path = std::path::Path::new(&gta_root)
                .join("models")
                .join(format!("{stem}.dff"));
            let estimated_bytes = std::fs::symlink_metadata(dff_path)
                .ok()
                .filter(|metadata| metadata.file_type().is_file())
                .map(|metadata| metadata.len().max(1))
                .unwrap_or(4 * 1024 * 1024);

            let spawn_job_id = pending_spawns
                .scheduler
                .metrics()
                .submitted_jobs
                .saturating_add(pending_spawns.scheduler.queued_jobs() as u64);

            pending_spawns
                .scheduler
                .enqueue(
                    spawn_job_id,
                    UploadPriority::Visible,
                    estimated_bytes,
                    PendingSpawnModel {
                        gta_root,
                        model: model.clone(),
                        position,
                        preferred_txd: None,
                        world_geometry: false,
                        scene_index: None,
                    },
                )
                .map_err(|job| anyhow::anyhow!(
                    "Очередь SpawnModel переполнена: {} ({} байт)",
                    job.payload.model,
                    job.estimated_bytes
                ))?;

            eprintln!(
                "[vulkan] SpawnModel поставлен в очередь: {}, queued={}",
                model,
                pending_spawns.scheduler.queued_jobs()
            );
        }

        RendererCommand::LoadTexture { gta_root, txd } => {
            let (txd_name, raster_filter) = if let Some(index) = txd.find(':') {
                (&txd[..index], Some(&txd[index + 1..]))
            } else {
                (txd.as_str(), None)
            };

            let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                txd_parser::validate_txd_name(txd_name).map_err(anyhow::Error::msg)?;
                txd_parser::load_txd_rasters(&gta_root, txd_name)
            }));

            let rasters = match loaded {
                Ok(Ok(rasters)) => rasters,
                Ok(Err(error)) => anyhow::bail!("load TXD {txd_name} failed: {error}"),
                Err(_) => anyhow::bail!("TXD parser panicked: {txd_name}"),
            };

            let selected = if let Some(filter) = raster_filter {
                rasters
                    .iter()
                    .find(|raster| raster.name.eq_ignore_ascii_case(filter))
                    .or_else(|| rasters.first())
            } else {
                rasters
                    .iter()
                    .find(|raster| raster.width >= 64 && raster.height >= 64)
                    .or_else(|| rasters.first())
            }
            .ok_or_else(|| anyhow::anyhow!("TXD {txd_name} не содержит растров"))?;

            let new_texture =
                texture::create_texture_rgba(gpu, selected.width, selected.height, &selected.rgba)
                    .context("create GPU texture from TXD raster")?;

            // Общий fallback DescriptorSet используется несколькими кадрами.
            // До его обновления ждём GPU: deferred Drop изображения не защищает
            // сам descriptor от конкурентного чтения предыдущим кадром.
            unsafe {
                gpu.device
                    .device_wait_idle()
                    .context("wait for GPU before replacing texture")?;
            }
            let completed_serial = frame_fences.mark_device_idle();
            drop(deferred_scene_objects.collect(completed_serial));

            let previous = std::mem::replace(current_texture, new_texture);
            write_tex_set(gpu, fallback_set, current_texture);
            drop(previous);

            eprintln!(
                "[vulkan] текстура применена: {} {}x{}",
                selected.name, selected.width, selected.height
            );
        }

        RendererCommand::AssetPreview(request) => {
            if scene_id != SceneId::AssetPreview {
                anyhow::bail!("AssetPreview command получена не для AssetPreview Scene");
            }

            match request {
                AssetPreviewRequest::Clear => {
                    retire_asset_preview_scene(
                        scenes,
                        deferred_scene_objects,
                        frame_fences.latest_submitted_serial(),
                    );
                    eprintln!("[vulkan] AssetPreview cleared");
                }

                AssetPreviewRequest::Load {
                    gta_root,
                    model,
                    txd_name,
                } => {
                    // Сначала создаём новую модель. Если загрузка упадёт,
                    // текущий Preview остаётся видимым.
                    let object = load_asset_preview_object(
                        gpu,
                        &gta_root,
                        &model,
                        txd_name.as_deref(),
                        texture_cache,
                        mesh_cache,
                        fallback_set,
                        descriptor_pool,
                        descriptor_set_layout,
                    )?;

                    retire_asset_preview_scene(
                        scenes,
                        deferred_scene_objects,
                        frame_fences.latest_submitted_serial(),
                    );
                    scenes.objects_mut(SceneId::AssetPreview).push(object);

                    let mut camera = cam
                        .lock()
                        .map_err(|error| anyhow::anyhow!("Camera mutex poisoned: {error}"))?;
                    camera.fit_preview();

                    eprintln!("[vulkan] AssetPreview loaded: {model}");
                }
            }
        }

        RendererCommand::FocusCamera { target, distance } => {
            if scene_id != SceneId::Editor {
                anyhow::bail!("FocusCamera получена не для Editor Scene");
            }
            if !target.iter().all(|value| value.is_finite())
                || !distance.is_finite()
                || !(8.0..=3000.0).contains(&distance)
            {
                anyhow::bail!("Некорректные параметры FocusCamera");
            }
            let mut camera = cam
                .lock()
                .map_err(|error| anyhow::anyhow!("Camera mutex poisoned: {error}"))?;
            camera.yaw = -45.0;
            camera.pitch = 25.0;
            camera.tx = target[0];
            camera.ty = target[1];
            camera.tz = target[2];
            camera.dist = distance;
        }

        RendererCommand::ResetCamera => {
            let mut camera = cam
                .lock()
                .map_err(|error| anyhow::anyhow!("Camera mutex poisoned: {error}"))?;

            if scene_id == SceneId::AssetPreview {
                camera.fit_preview();
            } else {
                camera.reset();
            }
        }
    }

    Ok(())
}

fn run_render(
    hwnd: HWND,
    stop: &AtomicBool,
    resized: &AtomicBool,
    cam: &Mutex<camera::Camera>,
    mut command_receiver: RendererCommandReceiver,
    lifecycle: &RendererLifecycle,
    deferred_retirement: Arc<DeferredRetirementMetrics>,
    scene_id: SceneId,
    on_pick: Option<PickCallback>,
    on_gizmo_drag: Option<GizmoDragCallback>,
    on_gizmo_rotate: Option<GizmoRotateCallback>,
    on_gizmo_scale: Option<GizmoScaleCallback>,
    on_gizmo_preview: Option<GizmoPreviewCallback>,
) -> Result<()> {
    let gpu = init_gpu().context("init_gpu")?;
    let surface = create_surface(&gpu, hwnd.0 as isize).context("create_surface")?;
    let (w, h) = camera::client_size(hwnd);
    let sl = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);

    let formats =
        unsafe { sl.get_physical_device_surface_formats(gpu.physical_device, surface.handle)? };
    if formats.is_empty() {
        anyhow::bail!("Vulkan surface returned no supported formats");
    }
    let format = formats
        .iter()
        .find(|f| {
            f.format == vk::Format::B8G8R8A8_UNORM
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .copied()
        .unwrap_or(formats[0])
        .format;

    let rp = create_render_pass(&gpu.device, format)?;

    let grid_pipeline = create_grid_pipeline(&gpu.device, rp.handle)?;

    let mesh_pipeline = create_mesh_pipeline(&gpu.device, rp.handle)?;

    // Gizmo использует отдельный pipeline: всегда поверх геометрии и без текстур.
    let gizmo_pipeline = create_gizmo_pipeline(&gpu.device, rp.handle)?;

    let tex_set_layout = mesh_pipeline
        .descriptor_set_layout
        .ok_or_else(|| anyhow::anyhow!("Mesh pipeline has no descriptor set layout"))?;

    // Descriptor pool: отдельный набор для каждого объекта сцены.
    let desc_pool = DescriptorPoolGuard {
        device: &gpu.device,
        handle: unsafe {
            gpu.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(MAX_DESCRIPTOR_SETS)
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .pool_sizes(&[vk::DescriptorPoolSize::default()
                        .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .descriptor_count(MAX_DESCRIPTOR_SETS)]),
                None,
            )?
        },
    };

    let cube_layouts = [tex_set_layout];
    let alloc_info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(desc_pool.handle)
        .set_layouts(&cube_layouts);

    let all_sets = unsafe { gpu.device.allocate_descriptor_sets(&alloc_info)? };

    let mut cur_tex = texture::create_checkerboard(&gpu, 8)?;
    write_tex_set(&gpu, all_sets[0], &cur_tex);

    let mut scenes: SceneStore<SceneObject<'_>> = SceneStore::default();
    // Кеш принадлежит render thread и уничтожается до Vulkan Device.
    let mut texture_cache = scene::TextureCache::new(512 * 1024 * 1024);
    let mut mesh_cache = scene::MeshCache::new(1024 * 1024 * 1024);
    let mut selected_object_ids = HashSet::<String>::new();
    let mut active_object_id: Option<String> = None;
    let mut locked_object_ids = HashSet::<String>::new();
    let mut gizmo_mode = GizmoMode::Hidden;
    let mut gizmo_snap_settings = GizmoSnapSettings::default();
    let mut active_gizmo_drag: Option<ActiveGizmoDrag> = None;
    let mut active_gizmo_rotation: Option<ActiveGizmoRotation> = None;
    let mut active_gizmo_scale: Option<ActiveGizmoScale> = None;
    // Удерживает click capture между кадрами, пока кольцо Rotate нажато.
    let mut gizmo_pointer_captured = false;

    let mut sc = swapchain::create_swapchain(&gpu, surface.handle, w, h, vk::SwapchainKHR::null())?;

    let mut depth = swapchain::create_depth(&gpu, sc.extent.width, sc.extent.height)?;

    let mut fbs = create_framebuffers(&gpu.device, rp.handle, &sc.views, depth.view, sc.extent)?;

    let cube = if scene_id == SceneId::Editor {
        let (cv, ci) = mesh::create_cube();
        let cube = Mesh::new(&gpu, &cv, &ci)?;

        eprintln!("[vulkan] cube uploaded, {} indices", cube.index_count);

        Some(cube)
    } else {
        None
    };

    let pool = CommandPoolGuard {
        device: &gpu.device,
        handle: unsafe {
            gpu.device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(gpu.queue_family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )?
        },
    };

    let cmds = unsafe {
        gpu.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool.handle)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(FRAMES as u32),
        )?
    };

    let mut frame_sync = FrameSyncGuard {
        device: &gpu.device,
        fences: Vec::with_capacity(FRAMES),
        acquire_sems: Vec::with_capacity(FRAMES),
    };

    for _ in 0..FRAMES {
        frame_sync.fences.push(unsafe {
            gpu.device.create_fence(
                &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                None,
            )?
        });

        frame_sync.acquire_sems.push(unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        });
    }

    let mut frame = 0usize;
    let mut frame_fences = FrameFenceTracker::new(FRAMES).map_err(anyhow::Error::msg)?;
    let mut deferred_scene_objects = DeferredDropQueue::new(Arc::clone(&deferred_retirement));
    // Pending replacement живёт только на render thread и владеет частично
    // созданными GPU-ресурсами до успешного commit либо безопасной отмены.
    let mut pending_scene_replacement: Option<PendingSceneReplacement<'_>> = None;
    let mut pending_spawns = PendingSpawnModels::new()?;
    let mut msg = MSG::default();
    eprintln!("[vulkan] loop start");

    // Guard объявлен после deferred queue: при unwind он дождётся GPU,
    // а уже затем RAII-очередь уничтожит отложенные объекты сцены.
    let _device_idle = DeviceIdleGuard {
        device: &gpu.device,
    };

    lifecycle.mark_running();

    while !stop.load(Ordering::Acquire) {
        while unsafe { PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // Пока строится replacement, каждый кадр загружаем ровно одну модель.
        // Команды остаются в bounded queue, чтобы сохранять FIFO после commit.
        let scene_load_was_pending = pending_scene_replacement.is_some();
        let spawn_load_was_pending = pending_spawns.has_pending();
        // Один лимит на кадр для всех mesh uploads Renderer.
        let mut upload_frame_budget = UploadFrameBudget::new(32 * 1024 * 1024, 1);
        if scene_load_was_pending {
            if let Err(error) = advance_pending_scene_replacement(
                &mut pending_scene_replacement,
                &gpu,
                &mut texture_cache,
                &mut mesh_cache,
                &mut deferred_scene_objects,
                &frame_fences,
                frame_fences.latest_submitted_serial().saturating_add(1),
                &mut scenes,
                all_sets[0],
                desc_pool.handle,
                tex_set_layout,
                &mut upload_frame_budget,
                lifecycle,
            ) {
                eprintln!("[vulkan] Ошибка поэтапной загрузки Editor Scene: {error:#}");
                lifecycle.finish_scene_streaming();
                pending_scene_replacement = None;
            }
        } else if spawn_load_was_pending {
            if let Err(error) = advance_pending_spawn_models(
                &mut pending_spawns,
                &gpu,
                &mut texture_cache,
                &mut mesh_cache,
                &mut scenes,
                frame_fences.latest_submitted_serial().saturating_add(1),
                all_sets[0],
                desc_pool.handle,
                tex_set_layout,
                &mut upload_frame_budget,
            ) {
                eprintln!("[vulkan] Ошибка отложенного SpawnModel: {error:#}");
            }
        }

        // Команды исполняются до чтения сцены и записи GPU command buffer.
        // Tauri producer threads не получают доступ к Vulkan handles.
        // Длинная загрузка сцены не блокирует обработку кадров и ввод камеры.
        if !scene_load_was_pending && !spawn_load_was_pending {
        for _ in 0..MAX_COMMANDS_PER_FRAME {
            // После stop request новые GPU-операции не начинаем:
            // очередь ниже будет учтена как discarded при shutdown.
            if stop.load(Ordering::Acquire) {
                break;
            }

            let Some(envelope) = command_receiver.try_recv() else {
                break;
            };

            let command_id = envelope.id;
            let starts_scene_replacement = matches!(&envelope.command, RendererCommand::ReplaceScene(_));
            let starts_scene_append = matches!(&envelope.command, RendererCommand::AppendScene { .. });
            let starts_spawn_model = matches!(&envelope.command, RendererCommand::SpawnModel { .. });
            let previous_gizmo_mode = gizmo_mode;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                process_renderer_command(
                    envelope.command,
                    &gpu,
                    scene_id,
                    cam,
                    &mut scenes,
                    &mut texture_cache,
                    &mut mesh_cache,
                    &mut selected_object_ids,
                    &mut active_object_id,
                    &mut locked_object_ids,
                    &mut gizmo_mode,
                    &mut gizmo_snap_settings,
                    &mut cur_tex,
                    &mut deferred_scene_objects,
                    &mut frame_fences,
                    &mut pending_scene_replacement,
                    &mut pending_spawns,
                    lifecycle,
                    all_sets[0],
                    desc_pool.handle,
                    tex_set_layout,
                )
            }));

            match result {
                Ok(command_result) => {
                    let mode_changed = command_result.is_ok() && previous_gizmo_mode != gizmo_mode;
                    command_receiver.complete(command_result.is_err());

                    if let Err(error) = command_result {
                        if starts_scene_append {
                            lifecycle.finish_scene_streaming();
                        }
                        eprintln!("[vulkan] command #{command_id} failed: {error:#}");
                    }

                    // Смена инструмента отменяет незавершённый drag без события commit.
                    if mode_changed {
                        gizmo_pointer_captured = false;
                        if let Some(scale) = active_gizmo_scale.take() {
                            apply_gizmo_scale_preview(
                                scenes.objects_mut(scene_id),
                                &scale.preview_objects,
                                scale.pivot,
                                1.0,
                            );
                        }
                        if let Some(rotation) = active_gizmo_rotation.take() {
                            apply_gizmo_rotation_preview(
                                scenes.objects_mut(scene_id),
                                &rotation.preview_objects,
                                rotation.pivot,
                                rotation.axis.vector(),
                                0.0,
                            );
                        }
                        if let Some(drag) = active_gizmo_drag.take() {
                            apply_gizmo_preview(
                                scenes.objects_mut(scene_id),
                                &drag.preview_objects,
                                Vector3::new(0.0, 0.0, 0.0),
                            );
                        }
                        if let Some(callback) = on_gizmo_preview.as_ref() {
                            callback(None);
                        }
                    }
                }
                Err(_) => {
                    // Panic одной команды не должен убивать Renderer и оставлять
                    // pending counter незавершённым.
                    command_receiver.complete(true);
                    eprintln!("[vulkan] command #{command_id} panicked");
                }
            }

            // После ReplaceScene или SpawnModel останавливаем обработку FIFO:
            // сначала выделяем отдельные кадры для соответствующей GPU-загрузки.
            if starts_scene_replacement || starts_scene_append || starts_spawn_model {
                break;
            }
        }
        }

        // Не начинаем новый frame после команды остановки.
        if stop.load(Ordering::Acquire) {
            break;
        }

        // Ресурсы, retire serial которых уже завершён, можно освободить сразу.
        drop(deferred_scene_objects.collect(frame_fences.completed_serial()));

        let (cw, ch) = camera::client_size(hwnd);
        if cw < 2 || ch < 2 {
            std::thread::sleep(std::time::Duration::from_millis(16));
            continue;
        }

        if resized.swap(false, Ordering::Relaxed) || cw != sc.extent.width || ch != sc.extent.height
        {
            swapchain::recreate_swapchain(
                &gpu,
                surface.handle,
                &mut sc,
                &mut depth,
                &mut fbs,
                rp.handle,
                cw,
                ch,
            )?;
            // recreate_swapchain ждёт device idle перед уничтожением старых
            // Framebuffer / Depth / Swapchain resources.
            let completed_serial = frame_fences.mark_device_idle();
            drop(deferred_scene_objects.collect(completed_serial));
            continue;
        }

        let frame_wait = unsafe {
            gpu.device
                .wait_for_fences(&[frame_sync.fences[frame]], true, 50_000_000)
        };

        match frame_wait {
            Ok(()) => {
                let completed_serial = frame_fences
                    .mark_frame_complete(frame)
                    .map_err(anyhow::Error::msg)?;
                drop(deferred_scene_objects.collect(completed_serial));
            }
            Err(vk::Result::TIMEOUT) => continue,
            Err(error) => return Err(error.into()),
        }

        let (idx, acquire_suboptimal) = unsafe {
            match sc.loader.acquire_next_image(
                sc.swapchain,
                50_000_000,
                frame_sync.acquire_sems[frame],
                vk::Fence::null(),
            ) {
                Ok((index, suboptimal)) => (index, suboptimal),

                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    resized.store(true, Ordering::Relaxed);
                    continue;
                }

                Err(vk::Result::TIMEOUT) => continue,

                Err(error) => return Err(error.into()),
            }
        };

        let image_fence = sc.images_in_flight[idx as usize];

        if image_fence != vk::Fence::null() {
            // Изображение уже получено, поэтому нельзя пропускать
            // кадр при TIMEOUT: acquire semaphore уже сигнализирован.
            // Дожидаемся завершения предыдущей GPU-работы.
            unsafe {
                gpu.device.wait_for_fences(&[image_fence], true, u64::MAX)?;
            }

            // Сопоставляем fence изображения со слотом frame tracker.
            let image_frame_slot = frame_sync
                .fences
                .iter()
                .position(|fence| *fence == image_fence)
                .ok_or_else(|| anyhow::anyhow!("Swapchain image references an unknown frame fence"))?;
            let completed_serial = frame_fences
                .mark_frame_complete(image_frame_slot)
                .map_err(anyhow::Error::msg)?;
            drop(deferred_scene_objects.collect(completed_serial));
        }

        sc.images_in_flight[idx as usize] = frame_sync.fences[frame];
        unsafe { gpu.device.reset_fences(&[frame_sync.fences[frame]])? };

        let cmd = cmds[frame];
        let (view_proj, eye, pending_click, pointer_events, pending_escape) = {
            let mut c = cam
                .lock()
                .map_err(|error| anyhow::anyhow!("Camera mutex poisoned: {error}"))?;
            let pending_click = c.take_pending_click();
            let pointer_events = c.take_pending_pointer_events();
            let pending_escape = c.take_pending_escape();
            let eye = c.eye();
            let view = Matrix4::look_at_rh(
                Point3::from_vec(eye),
                Point3::new(c.tx, c.ty, c.tz),
                Vector3::new(0.0, 0.0, 1.0),
            );
            let aspect = sc.extent.width as f32 / sc.extent.height.max(1) as f32;
            (
                camera::perspective_vk(60.0f32.to_radians(), aspect, 0.1, 5000.0) * view,
                eye,
                pending_click,
                pointer_events,
                pending_escape,
            )
        };

        // Escape отменяет preview: возвращаем исходные матрицы и не отправляем событие commit.
        let mut gizmo_consumed_click = false;
        if pending_escape {
            gizmo_pointer_captured = false;
            if let Some(scale) = active_gizmo_scale.take() {
                apply_gizmo_scale_preview(
                    scenes.objects_mut(scene_id),
                    &scale.preview_objects,
                    scale.pivot,
                    1.0,
                );
                gizmo_consumed_click = true;
            }
            if let Some(rotation) = active_gizmo_rotation.take() {
                apply_gizmo_rotation_preview(
                    scenes.objects_mut(scene_id),
                    &rotation.preview_objects,
                    rotation.pivot,
                    rotation.axis.vector(),
                    0.0,
                );
                // Escape отменяет жест и не должен пропускать исходный click в picking.
                gizmo_consumed_click = true;
            }
            if let Some(drag) = active_gizmo_drag.take() {
                apply_gizmo_preview(
                    scenes.objects_mut(scene_id),
                    &drag.preview_objects,
                    Vector3::new(0.0, 0.0, 0.0),
                );
                gizmo_consumed_click = true;
            }
            if let Some(callback) = on_gizmo_preview.as_ref() {
                callback(None);
            }
        }

        // Обрабатываем pointer-события до picking: клик по оси не выбирает меш под ней.
        for pointer in pointer_events {
            if pending_escape {
                break;
            }
            match pointer.kind {
                ViewportPointerKind::Down if scene_id == SceneId::Editor => {
                    if gizmo_mode == GizmoMode::Move {
                        if let Some((object_id, pivot, axis, start_ray)) = hit_test_move_gizmo(
                            scenes.objects(scene_id),
                            &selected_object_ids,
                            active_object_id.as_deref(),
                            &locked_object_ids,
                            pointer.x,
                            pointer.y,
                            sc.extent.width,
                            sc.extent.height,
                            view_proj,
                            eye,
                        ) {
                            let preview_objects = collect_gizmo_preview_objects(
                                scenes.objects(scene_id),
                                &selected_object_ids,
                                &locked_object_ids,
                            );

                            if !preview_objects.is_empty() {
                                active_gizmo_drag = Some(ActiveGizmoDrag {
                                    object_id,
                                    pivot,
                                    axis,
                                    start_ray,
                                    delta: 0.0,
                                    preview_objects,
                                });
                                gizmo_consumed_click = true;
                            }
                        }
                    } else if gizmo_mode == GizmoMode::Rotate {
                        // Кольцо перехватывает клик, чтобы он не выбирал меш под gizmo.
                        let selected = find_gizmo_object(
                            scenes.objects(scene_id),
                            &selected_object_ids,
                            active_object_id.as_deref(),
                            &locked_object_ids,
                        );

                        if let Some(selected) = selected {
                            let world = selected.world_matrix();
                            let pivot = [world.w.x, world.w.y, world.w.z];
                            let radius = (eye - Vector3::new(world.w.x, world.w.y, world.w.z))
                                .magnitude()
                                .max(0.5)
                                * 0.14
                                * 0.72;

                            if let Some((axis, _)) = gizmo::pick_rotation_axis(
                                gizmo::ScreenPoint {
                                    x: pointer.x as f32,
                                    y: pointer.y as f32,
                                },
                                view_proj,
                                pivot,
                                radius,
                                sc.extent.width,
                                sc.extent.height,
                                11.0,
                                48,
                            ) {
                                // Сам hit-test уже подтвердил клик по кольцу: не допускаем picking под ним,
                                // даже если луч почти параллелен плоскости кольца и drag начать нельзя.
                                gizmo_pointer_captured = true;
                                gizmo_consumed_click = true;

                                if let Some(start_ray) = viewport_ray(
                                    pointer.x,
                                    pointer.y,
                                    sc.extent.width,
                                    sc.extent.height,
                                    view_proj,
                                ) {
                                    let preview_objects = collect_gizmo_preview_objects(
                                        scenes.objects(scene_id),
                                        &selected_object_ids,
                                        &locked_object_ids,
                                    );
                                    if !preview_objects.is_empty() {
                                        active_gizmo_rotation = Some(ActiveGizmoRotation {
                                            object_id: selected.id.clone(),
                                            pivot: Point3::new(pivot[0], pivot[1], pivot[2]),
                                            axis,
                                            last_ray: start_ray,
                                            angle: 0.0,
                                            preview_objects,
                                        });
                                    }
                                }
                            }
                        }
                    } else if gizmo_mode == GizmoMode::Scale {
                        // Центральный куб включает равномерное масштабирование группы.
                        if let Some(selected) = find_gizmo_object(
                            scenes.objects(scene_id),
                            &selected_object_ids,
                            active_object_id.as_deref(),
                            &locked_object_ids,
                        ) {
                            let world = selected.world_matrix();
                            let pivot = Point3::new(world.w.x, world.w.y, world.w.z);
                            let center = gizmo::project_point(
                                view_proj,
                                [pivot.x, pivot.y, pivot.z],
                                sc.extent.width,
                                sc.extent.height,
                            );
                            if center.is_some_and(|point| {
                                let dx = pointer.x as f32 - point.x;
                                let dy = pointer.y as f32 - point.y;
                                dx * dx + dy * dy <= 14.0 * 14.0
                            }) {
                                let preview_objects = collect_gizmo_preview_objects(
                                    scenes.objects(scene_id),
                                    &selected_object_ids,
                                    &locked_object_ids,
                                );
                                if !preview_objects.is_empty() {
                                    // Ограничиваем общий factor так, чтобы каждый объект группы
                                    // оставался в диапазоне scale, который принимает Scene IPC.
                                    let world_scales = preview_objects.iter().filter_map(|(id, _)| {
                                        scenes.objects(scene_id).iter()
                                            .find(|object| object.id == *id)
                                            .map(|object| {
                                                // Frontend хранит world scale, поэтому учитываем и масштабы родителей.
                                                let world = object.world_matrix();
                                                let x = Vector3::new(world.x.x, world.x.y, world.x.z).magnitude();
                                                let y = Vector3::new(world.y.x, world.y.y, world.y.z).magnitude();
                                                let z = Vector3::new(world.z.x, world.z.y, world.z.z).magnitude();
                                                (x + y + z) / 3.0
                                            })
                                    }).collect::<Vec<_>>();
                                    let min_factor = world_scales.iter()
                                        .map(|scale| 0.001 / *scale)
                                        .fold(0.01_f32, f32::max);
                                    let max_factor = world_scales.iter()
                                        .map(|scale| 1000.0 / *scale)
                                        .fold(100.0_f32, f32::min);
                                    if min_factor <= max_factor {
                                        gizmo_pointer_captured = true;
                                        gizmo_consumed_click = true;
                                        active_gizmo_scale = Some(ActiveGizmoScale {
                                            object_id: selected.id.clone(),
                                            pivot,
                                            start_y: pointer.y,
                                            min_factor,
                                            max_factor,
                                            preview_objects,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                ViewportPointerKind::Move => {
                    if let Some(scale) = active_gizmo_scale.as_mut() {
                        gizmo_consumed_click = true;
                        // Экспоненциальная шкала симметрична: вверх увеличивает, вниз уменьшает.
                        let exponent = (scale.start_y - pointer.y) as f32 * 0.01;
                        let raw_factor = exponent.exp().clamp(scale.min_factor, scale.max_factor);
                        let factor = if pointer.shift && gizmo_snap_settings.enabled {
                            (1.0 + snap_gizmo_value(raw_factor - 1.0, gizmo_snap_settings.scale_step))
                                .clamp(scale.min_factor, scale.max_factor)
                        } else { raw_factor };
                        if factor.is_finite() {
                            apply_gizmo_scale_preview(
                                scenes.objects_mut(scene_id),
                                &scale.preview_objects,
                                scale.pivot,
                                factor,
                            );
                            notify_gizmo_preview(on_gizmo_preview.as_ref(), scenes.objects(scene_id), &scale.object_id);
                        }
                    }
                    if let Some(rotation) = active_gizmo_rotation.as_mut() {
                        gizmo_consumed_click = true;
                        if let Some(ray) = viewport_ray(
                            pointer.x,
                            pointer.y,
                            sc.extent.width,
                            sc.extent.height,
                            view_proj,
                        ) {
                            if let Some(delta) = gizmo::rotation_drag_angle(
                                rotation.last_ray,
                                ray,
                                rotation.pivot,
                                rotation.axis.vector(),
                            ) {
                                // Каждый шаг малый и подписанный: накопление не даёт углу
                                // перескакивать при прохождении отметки ±180 градусов.
                                let angle = rotation.angle + delta;
                                if angle.is_finite() {
                                    rotation.angle = angle;
                                    rotation.last_ray = ray;
                                    let preview_angle = if pointer.shift && gizmo_snap_settings.enabled {
                                        snap_gizmo_value(angle, gizmo_snap_settings.rotate_step_degrees.to_radians())
                                    } else { angle };
                                    apply_gizmo_rotation_preview(
                                        scenes.objects_mut(scene_id),
                                        &rotation.preview_objects,
                                        rotation.pivot,
                                        rotation.axis.vector(),
                                        preview_angle,
                                    );
                                    notify_gizmo_preview(on_gizmo_preview.as_ref(), scenes.objects(scene_id), &rotation.object_id);
                                }
                            }
                        }
                    }
                    if let Some(drag) = active_gizmo_drag.as_mut() {
                        gizmo_consumed_click = true;
                        if let Some(ray) = viewport_ray(pointer.x, pointer.y, sc.extent.width, sc.extent.height, view_proj) {
                            if let Some(delta) = gizmo::axis_drag_delta(
                                drag.start_ray,
                                ray,
                                drag.pivot,
                                drag.axis.vector(),
                            ) {
                                let snapped_delta = if pointer.shift && gizmo_snap_settings.enabled {
                                    snap_gizmo_value(delta, gizmo_snap_settings.move_step)
                                } else { delta };
                                drag.delta = snapped_delta;
                                let movement = drag.axis.vector() * snapped_delta;
                                apply_gizmo_preview(
                                    scenes.objects_mut(scene_id),
                                    &drag.preview_objects,
                                    movement,
                                );
                                notify_gizmo_preview(on_gizmo_preview.as_ref(), scenes.objects(scene_id), &drag.object_id);
                            }
                        }
                    }
                }
                ViewportPointerKind::Up => {
                    if gizmo_pointer_captured {
                        gizmo_pointer_captured = false;
                        gizmo_consumed_click = true;
                    }
                    if let Some(scale) = active_gizmo_scale.take() {
                        gizmo_consumed_click = true;
                        let exponent = (scale.start_y - pointer.y) as f32 * 0.01;
                        let raw_factor = exponent.exp().clamp(scale.min_factor, scale.max_factor);
                        let factor = if pointer.shift && gizmo_snap_settings.enabled {
                            (1.0 + snap_gizmo_value(raw_factor - 1.0, gizmo_snap_settings.scale_step))
                                .clamp(scale.min_factor, scale.max_factor)
                        } else { raw_factor };
                        if factor.is_finite() {
                            apply_gizmo_scale_preview(
                                scenes.objects_mut(scene_id),
                                &scale.preview_objects,
                                scale.pivot,
                                factor,
                            );
                            if (factor - 1.0).abs() > 1.0e-6 {
                                if let Some(callback) = on_gizmo_scale.as_ref() {
                                    callback(scale.object_id, factor);
                                }
                            }
                        }
                    }
                    if let Some(rotation) = active_gizmo_rotation.take() {
                        gizmo_consumed_click = true;
                        let angle = viewport_ray(
                            pointer.x,
                            pointer.y,
                            sc.extent.width,
                            sc.extent.height,
                            view_proj,
                        )
                        .and_then(|ray| {
                            gizmo::rotation_drag_angle(
                                rotation.last_ray,
                                ray,
                                rotation.pivot,
                                rotation.axis.vector(),
                            )
                            .map(|delta| rotation.angle + delta)
                        })
                        .unwrap_or(rotation.angle);

                        let angle = if pointer.shift && gizmo_snap_settings.enabled {
                            snap_gizmo_value(angle, gizmo_snap_settings.rotate_step_degrees.to_radians())
                        } else { angle };

                        if angle.is_finite() {
                            apply_gizmo_rotation_preview(
                                scenes.objects_mut(scene_id),
                                &rotation.preview_objects,
                                rotation.pivot,
                                rotation.axis.vector(),
                                angle,
                            );
                            if angle.abs() > 1.0e-6 {
                                if let Some(callback) = on_gizmo_rotate.as_ref() {
                                    let axis = rotation.axis.vector();
                                    callback(
                                        rotation.object_id,
                                        [axis.x, axis.y, axis.z],
                                        angle,
                                    );
                                }
                            }
                        }
                    }
                    if let Some(drag) = active_gizmo_drag.take() {
                        gizmo_consumed_click = true;
                        let delta = viewport_ray(pointer.x, pointer.y, sc.extent.width, sc.extent.height, view_proj)
                            .and_then(|ray| gizmo::axis_drag_delta(drag.start_ray, ray, drag.pivot, drag.axis.vector()))
                            .unwrap_or(drag.delta);
                        let delta = if pointer.shift && gizmo_snap_settings.enabled {
                            snap_gizmo_value(delta, gizmo_snap_settings.move_step)
                        } else { delta };
                        if delta.is_finite() {
                            let movement = drag.axis.vector() * delta;
                            apply_gizmo_preview(
                                scenes.objects_mut(scene_id),
                                &drag.preview_objects,
                                movement,
                            );
                        }
                        if delta.is_finite() && delta.abs() > 1.0e-6 {
                            if let Some(callback) = on_gizmo_drag.as_ref() {
                                let movement = drag.axis.vector() * delta;
                                callback(drag.object_id, [movement.x, movement.y, movement.z]);
                            }
                        }
                    }
                    if let Some(callback) = on_gizmo_preview.as_ref() {
                        callback(None);
                    }
                }
                _ => {}
            }
        }

        if !gizmo_consumed_click {
            if let (Some(click), Some(callback)) = (pending_click, on_pick.as_ref()) {
            let picked_id = viewport_ray(
                click.x,
                click.y,
                sc.extent.width,
                sc.extent.height,
                view_proj,
            )
            .and_then(|(origin, direction)| {
                pick_scene_object(scenes.objects(scene_id), origin, direction)
            });
                callback(picked_id, click.additive);
            }
        }

        unsafe {
            gpu.device
                .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
            gpu.device
                .begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default())?;
            let clears = [
                vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: [0.13, 0.13, 0.14, 1.0],
                    },
                },
                vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                },
            ];
            gpu.device.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(rp.handle)
                    .framebuffer(fbs[idx as usize])
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent: sc.extent,
                    })
                    .clear_values(&clears),
                vk::SubpassContents::INLINE,
            );
            gpu.device.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: sc.extent.width as f32,
                    height: sc.extent.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            gpu.device.cmd_set_scissor(
                cmd,
                0,
                &[vk::Rect2D {
                    offset: vk::Offset2D::default(),
                    extent: sc.extent,
                }],
            );

            // --- Проход 1: сетка ---
            gpu.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                grid_pipeline.pipeline,
            );
            #[repr(C)]
            struct GridPc {
                inv_vp: [[f32; 4]; 4],
                cam: [f32; 4],
                vp: [f32; 4],
            }
            let gpc = GridPc {
                inv_vp: view_proj.invert().unwrap_or_else(Matrix4::identity).into(),
                cam: [eye.x, eye.y, eye.z, 1.0],
                vp: [sc.extent.width as f32, sc.extent.height as f32, 0.0, 0.0],
            };
            gpu.device.cmd_push_constants(
                cmd,
                grid_pipeline.layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                std::slice::from_raw_parts(&gpc as *const GridPc as *const u8, 96),
            );
            gpu.device.cmd_draw(cmd, 3, 1, 0, 0);

            // --- Проход 2: меши ---
            gpu.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                mesh_pipeline.pipeline,
            );

            #[repr(C)]
            struct MeshPc {
                mvp: [[f32; 4]; 4],
                color: [f32; 4],
            }

            // Стартовый тестовый куб не рисуем: viewport показывает только объекты сцены.

            for object in scenes.objects(scene_id) {
                // Скрытые объекты остаются загруженными, но пропускаются при записи draw calls.
                if !object.visible {
                    continue;
                }

                // Пока TXD копируется в GPU, пропускаем только эту модель.
                // Остальная сцена продолжает рендериться без ожидания queue/device idle.
                if !object.textures_ready() || !object.meshes_ready() {
                    // Пропускаем только модель, пока её TXD/VBO/EBO копируются в GPU.
                    // Остальная сцена продолжает рендериться без ожидания очереди.
                    continue;
                }

                let model = object.world_matrix();

                let mpc = MeshPc {
                    mvp: (view_proj * model).into(),
                    // Выделенные объекты получают янтарный тон поверх исходной текстуры.
                    color: if selected_object_ids.contains(&object.id) {
                        [1.0, 0.62, 0.16, 1.0]
                    } else {
                        [1.0, 1.0, 1.0, 1.0]
                    },
                };

                gpu.device.cmd_push_constants(
                    cmd,
                    mesh_pipeline.layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80),
                );

                for geometry in &object.geometries {
                    // Все Submesh используют один Vertex Buffer Geometry.
                    gpu.device.cmd_bind_vertex_buffers(
                        cmd,
                        0,
                        &[geometry.vertex_buffer.buffer],
                        &[0u64],
                    );

                    for submesh in &geometry.submeshes {
                        let sets = [submesh.descriptor_set];

                        gpu.device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            mesh_pipeline.layout,
                            0,
                            &sets,
                            &[],
                        );

                        gpu.device.cmd_bind_index_buffer(
                            cmd,
                            submesh.index_buffer.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );

                        gpu.device
                            .cmd_draw_indexed(cmd, submesh.index_count, 1, 0, 0, 0);
                    }
                }
            }

            // --- Проход 3: Transform Gizmo ---
            // Геометрия gizmo рисуется поверх мешей; размер зависит от дистанции камеры.
            if scene_id == SceneId::Editor
                && cube.as_ref().is_some_and(|mesh| mesh.is_ready())
            {
                if let Some(selected) = find_gizmo_object(
                    scenes.objects(scene_id),
                    &selected_object_ids,
                    active_object_id.as_deref(),
                    &locked_object_ids,
                ) {
                    let world = selected.world_matrix();
                    let center = Vector3::new(world.w.x, world.w.y, world.w.z);
                    let gizmo_length = (eye - center).magnitude().max(0.5) * 0.14;
                    // Depth test/write отключены в gizmo_pipeline: оси видны сквозь любой меш.
                    gpu.device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, gizmo_pipeline.pipeline);
                    let gizmo_mesh = cube.as_ref().ok_or_else(|| anyhow::anyhow!("Transform Gizmo mesh is unavailable"))?;
                    gpu.device.cmd_bind_vertex_buffers(cmd, 0, &[gizmo_mesh.vbo.buffer], &[0u64]);
                    gpu.device.cmd_bind_index_buffer(cmd, gizmo_mesh.ebo.buffer, 0, vk::IndexType::UINT32);

                    if gizmo_mode == GizmoMode::Move {
                        let gizmo_radius = gizmo_length * 0.025;
                        let axis_specs = [
                            (gizmo::GizmoAxis::X, Matrix4::from_angle_y(cgmath::Rad(std::f32::consts::FRAC_PI_2))),
                            (gizmo::GizmoAxis::Y, Matrix4::from_angle_x(cgmath::Rad(-std::f32::consts::FRAC_PI_2))),
                            (gizmo::GizmoAxis::Z, Matrix4::identity()),
                        ];
                        for (axis, rotation) in axis_specs {
                            let direction = axis.vector();
                            let axis_is_active = active_gizmo_drag.as_ref().is_some_and(|drag| drag.axis == axis);
                            let axis_radius = if axis_is_active { gizmo_radius * 1.45 } else { gizmo_radius };
                            let model = Matrix4::from_translation(center + direction * (gizmo_length * 0.5))
                                * rotation
                                * Matrix4::from_nonuniform_scale(axis_radius, axis_radius, gizmo_length * 0.5);
                            let mpc = MeshPc {
                                mvp: (view_proj * model).into(),
                                color: if axis_is_active { [1.0, 0.95, 0.18, 1.0] } else { axis.color() },
                            };
                            gpu.device.cmd_push_constants(cmd, gizmo_pipeline.layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80));
                            gpu.device.cmd_draw_indexed(cmd, gizmo_mesh.index_count, 1, 0, 0, 0);
                        }
                    } else if gizmo_mode == GizmoMode::Scale {
                        // Центральный куб — единый uniform-scale handle, чтобы не создавать shear
                        // в текущей модели трансформаций с uniform scale.
                        let active = active_gizmo_scale.is_some();
                        let radius = gizmo_length * if active { 0.105 } else { 0.085 };
                        let model = Matrix4::from_translation(center)
                            * Matrix4::from_scale(radius);
                        let mpc = MeshPc {
                            mvp: (view_proj * model).into(),
                            color: if active { [1.0, 0.95, 0.18, 1.0] } else { [0.92, 0.92, 0.95, 1.0] },
                        };
                        gpu.device.cmd_push_constants(
                            cmd,
                            gizmo_pipeline.layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80),
                        );
                        gpu.device.cmd_draw_indexed(cmd, gizmo_mesh.index_count, 1, 0, 0, 0);
                    } else if gizmo_mode == GizmoMode::Rotate {
                        // Кольца собраны из 48 ориентированных сегментов; отдельные GPU-буферы не нужны.
                        let ring_radius = gizmo_length * 0.72;
                        let segment_half_length = ring_radius * std::f32::consts::PI / 48.0 * 1.15;
                        let thickness = gizmo_length * 0.012;
                        let ring_specs = [
                            (gizmo::GizmoAxis::X, Vector3::new(0.0, 1.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
                            (gizmo::GizmoAxis::Y, Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
                            (gizmo::GizmoAxis::Z, Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)),
                        ];
                        for (axis, basis_u, basis_v) in ring_specs {
                            let normal = axis.vector();
                            let active_axis = active_gizmo_rotation
                                .as_ref()
                                .is_some_and(|rotation| rotation.axis == axis);
                            let ring_color = if active_axis {
                                [1.0, 0.95, 0.18, 1.0]
                            } else {
                                axis.color()
                            };
                            let ring_thickness = if active_axis {
                                thickness * 1.45
                            } else {
                                thickness
                            };
                            for segment in 0..48 {
                                let angle = std::f32::consts::TAU * segment as f32 / 48.0;
                                let radial = basis_u * angle.cos() + basis_v * angle.sin();
                                let tangent = -basis_u * angle.sin() + basis_v * angle.cos();
                                let midpoint = center + radial * ring_radius;
                                let model = Matrix4::from_cols(
                                    Vector4::new(normal.x, normal.y, normal.z, 0.0),
                                    Vector4::new(radial.x, radial.y, radial.z, 0.0),
                                    Vector4::new(tangent.x, tangent.y, tangent.z, 0.0),
                                    Vector4::new(midpoint.x, midpoint.y, midpoint.z, 1.0),
                                ) * Matrix4::from_nonuniform_scale(ring_thickness, ring_thickness, segment_half_length);
                                let mpc = MeshPc { mvp: (view_proj * model).into(), color: ring_color };
                                gpu.device.cmd_push_constants(cmd, gizmo_pipeline.layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, std::slice::from_raw_parts(&mpc as *const MeshPc as *const u8, 80));
                                gpu.device.cmd_draw_indexed(cmd, gizmo_mesh.index_count, 1, 0, 0, 0);
                            }
                        }
                    }
                }
            }

            gpu.device.cmd_end_render_pass(cmd);
            gpu.device.end_command_buffer(cmd)?;
        }

        let wait_sems = [frame_sync.acquire_sems[frame]];
        let wait_stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let cmd_bufs = [cmd];
        let signal_sems = [sc.render_sems[idx as usize]];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&wait_sems)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(&cmd_bufs)
            .signal_semaphores(&signal_sems);
        gpu.queue_submit(&[submit], frame_sync.fences[frame])?;
        // Serial назначается только после успешного queue_submit.
        frame_fences
            .record_submission(frame)
            .map_err(anyhow::Error::msg)?;

        let present_sems = [sc.render_sems[idx as usize]];
        let present_swapchains = [sc.swapchain];
        let present_indices = [idx];
        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(&present_sems)
            .swapchains(&present_swapchains)
            .image_indices(&present_indices);
        match gpu.queue_present(&sc.loader, &present) {
            Ok(present_suboptimal) => {
                if acquire_suboptimal || present_suboptimal {
                    resized.store(true, Ordering::Relaxed);
                }
            }

            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                resized.store(true, Ordering::Relaxed);
            }

            Err(error) => return Err(error.into()),
        }
        frame = (frame + 1) % FRAMES;
    }

    // Последний кадр мог ещё выполняться на GPU.
    unsafe {
        gpu.device.device_wait_idle()?;
    }

    // Финальный device_wait_idle подтверждает каждый оставшийся frame serial.
    // После этого вся deferred очередь освобождается на render thread.
    let completed_serial = frame_fences.mark_device_idle();
    drop(deferred_scene_objects.collect(completed_serial));

    // Оставшиеся команды больше не исполняются после shutdown.
    command_receiver.discard_pending();

    // Не уничтожаем DescriptorPool вручную раньше SceneObject:
    // их DescriptorSetCollection освобождает sets в своём Drop.
    // Rust reverse declaration order гарантирует:
    // frame_sync → command pool → Mesh → Framebuffers → Depth → Swapchain
    // → SceneObject (free DescriptorSet) → Texture → DescriptorPool
    // → Pipeline → RenderPass → Surface → Gpu.
    //
    // Поэтому DescriptorPoolGuard намеренно остаётся до конца scope.

    Ok(())
}
