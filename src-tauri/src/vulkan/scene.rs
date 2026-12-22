//! Сцена: объекты, загрузка DFF, задел под скелет/анимации.
use super::init::Gpu;
use super::mesh::{self, GpuBuffer, Vertex};
use super::texture;
use super::texture::Texture;
use crate::dff_parser;
use crate::txd_parser;
use anyhow::Result;
use ash::vk;
use cgmath::{Matrix4, SquareMatrix, Vector3};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;


/// GPU-кеш текстур, принадлежащий render thread.
///
/// Активные SceneObject и deferred batches сохраняют Rc до завершения GPU fence.
struct CachedGpuTexture<'gpu> {
    texture: Rc<Texture<'gpu>>,
    bytes: usize,
    last_used: u64,
}

pub struct TextureCache<'gpu> {
    entries: HashMap<String, CachedGpuTexture<'gpu>>,
    max_bytes: usize,
    current_bytes: usize,
    clock: u64,
}

impl<'gpu> TextureCache<'gpu> {
    pub fn new(max_bytes: usize) -> Self {
        Self { entries: HashMap::new(), max_bytes, current_bytes: 0, clock: 0 }
    }

    fn get(&mut self, key: &str) -> Option<Rc<Texture<'gpu>>> {
        self.clock = self.clock.saturating_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some(Rc::clone(&entry.texture))
    }

    fn insert(&mut self, key: String, texture: Rc<Texture<'gpu>>) {
        let bytes = (texture.width as usize).saturating_mul(texture.height as usize).saturating_mul(4);
        if bytes == 0 || bytes > self.max_bytes { return; }

        if let Some(previous) = self.entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(previous.bytes);
        }

        while self.current_bytes.saturating_add(bytes) > self.max_bytes {
            let oldest = self.entries.iter()
                .filter(|(_, entry)| Rc::strong_count(&entry.texture) == 1)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());

            let Some(oldest_key) = oldest else {
                // Все кешированные текстуры ещё используются сценой или GPU fence.
                return;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.current_bytes = self.current_bytes.saturating_sub(removed.bytes);
            }
        }

        self.clock = self.clock.saturating_add(1);
        self.current_bytes = self.current_bytes.saturating_add(bytes);
        self.entries.insert(key, CachedGpuTexture { texture, bytes, last_used: self.clock });
    }
}

/// Запись GPU-кеша одной геометрии: общий VBO и набор EBO по материалам.
struct CachedGpuGeometry<'gpu> {
    vertex_buffer: Rc<GpuBuffer<'gpu>>,
    index_buffers: Vec<Rc<GpuBuffer<'gpu>>>,
    bytes: usize,
    last_used: u64,
}

/// Кеш GPU-геометрии принадлежит render thread.
/// Активные сцены удерживают Rc, поэтому вытеснение не уничтожает используемые буферы.
pub struct MeshCache<'gpu> {
    entries: HashMap<String, CachedGpuGeometry<'gpu>>,
    max_bytes: usize,
    current_bytes: usize,
    clock: u64,
}

/// Строит cache mask для PendingSceneObject до начала staging upload.
pub(crate) fn cached_geometry_mask<'gpu>(
    root: &str,
    model: &str,
    assets: &PreparedSceneCpuAssets,
    mesh_cache: &mut MeshCache<'gpu>,
) -> Vec<bool> {
    assets.geometries.iter().enumerate().map(|(index, _)| {
        let key = mesh_cache_key(root, model, &assets.source_fingerprint, assets.world_geometry, index);
        mesh_cache.get(&key).is_some()
    }).collect()
}

fn mesh_cache_key(
    root: &str,
    model: &str,
    source_fingerprint: &str,
    world_geometry: bool,
    geometry_index: usize,
) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        root.to_ascii_lowercase(),
        model.to_ascii_lowercase(),
        source_fingerprint,
        if world_geometry { "world" } else { "preview" },
        geometry_index
    )
}

impl<'gpu> MeshCache<'gpu> {
    pub fn new(max_bytes: usize) -> Self {
        Self { entries: HashMap::new(), max_bytes, current_bytes: 0, clock: 0 }
    }

    fn get(&mut self, key: &str) -> Option<(Rc<GpuBuffer<'gpu>>, Vec<Rc<GpuBuffer<'gpu>>>)> {
        self.clock = self.clock.saturating_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some((Rc::clone(&entry.vertex_buffer), entry.index_buffers.clone()))
    }

    fn insert(&mut self, key: String, vertex_buffer: Rc<GpuBuffer<'gpu>>,
        index_buffers: Vec<Rc<GpuBuffer<'gpu>>>, bytes: usize) {
        if bytes == 0 || bytes > self.max_bytes { return; }
        if let Some(previous) = self.entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(previous.bytes);
        }
        while self.current_bytes.saturating_add(bytes) > self.max_bytes {
            let oldest = self.entries.iter()
                .filter(|(_, entry)| Rc::strong_count(&entry.vertex_buffer) == 1
                    && entry.index_buffers.iter().all(|buffer| Rc::strong_count(buffer) == 1))
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());
            let Some(oldest_key) = oldest else { return; };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.current_bytes = self.current_bytes.saturating_sub(removed.bytes);
            }
        }
        self.clock = self.clock.saturating_add(1);
        self.current_bytes = self.current_bytes.saturating_add(bytes);
        self.entries.insert(key, CachedGpuGeometry {
            vertex_buffer, index_buffers, bytes, last_used: self.clock,
        });
    }
}

/// Максимум костей на объект (для uniform buffer скининга)
#[allow(dead_code)] // Зарезервировано для системы скелетной анимации.
pub const MAX_BONES: usize = 64;

/// Кость скелета (Этап 4)
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub offset: Matrix4<f32>,       // локальная матрица кости
    pub inverse_bind: Matrix4<f32>, // инверсная bind-матрица
}

/// Скелет (Этап 4)
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct Skeleton {
    pub bones: Vec<Bone>,
    pub pose: Vec<Matrix4<f32>>, // текущая pose матрица каждой кости
}

#[allow(dead_code)]
impl Skeleton {
    pub fn new(bones: Vec<Bone>) -> Self {
        let pose = vec![Matrix4::identity(); bones.len()];
        Self { bones, pose }
    }
    /// Пересчитать world-матрицы костей (для скининга)
    pub fn update_world(&mut self) {
        // TODO: рекурсивно пересчитать от root
    }
}

/// Один материал геометрии: отдельный Index Buffer и DescriptorSet.
pub struct SceneSubmesh<'gpu> {
    pub index_buffer: Rc<GpuBuffer<'gpu>>,
    pub index_count: u32,
    pub descriptor_set: vk::DescriptorSet,
    /// CPU-копия индексов для точного ray-triangle picking.
    pub cpu_indices: Vec<u32>,
}

/// Geometry использует общий Vertex Buffer для всех своих материалов.
pub struct SceneGeometry<'gpu> {
    pub vertex_buffer: Rc<GpuBuffer<'gpu>>,
    /// Позиции в том же нормализованном локальном пространстве, что и GPU VBO.
    pub cpu_vertices: Vec<[f32; 3]>,
    pub submeshes: Vec<SceneSubmesh<'gpu>>,
}

/// RAII-владелец DescriptorSet.
///
/// Должен уничтожаться раньше текстур, на которые ссылаются его наборы.
struct DescriptorSetCollection<'gpu> {
    device: &'gpu ash::Device,
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
}

impl<'gpu> DescriptorSetCollection<'gpu> {
    fn new(device: &'gpu ash::Device, pool: vk::DescriptorPool) -> Self {
        Self {
            device,
            pool,
            sets: Vec::new(),
        }
    }

    fn allocate(&mut self, layout: vk::DescriptorSetLayout) -> Result<vk::DescriptorSet> {
        let layouts = [layout];

        let allocation = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.pool)
            .set_layouts(&layouts);

        let allocated = unsafe { self.device.allocate_descriptor_sets(&allocation)? };

        let set = *allocated
            .first()
            .ok_or_else(|| anyhow::anyhow!("Не удалось выделить Material DescriptorSet"))?;

        self.sets.push(set);

        Ok(set)
    }
}

impl Drop for DescriptorSetCollection<'_> {
    fn drop(&mut self) {
        if self.sets.is_empty() {
            return;
        }

        if let Err(error) = unsafe { self.device.free_descriptor_sets(self.pool, &self.sets) } {
            eprintln!(
                "[scene] Не удалось освободить {} Material DescriptorSet: {error:?}",
                self.sets.len()
            );
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneObjectSpec {
    pub id: String,
    pub gta_root: String,
    pub model: String,
    /// Имя TXD из IDE; используется для привязки материалов DFF.
    #[serde(default)]
    pub txd_name: Option<String>,
    pub position: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: f32,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default = "default_scene_object_visibility")]
    pub visible: bool,
    /// Мировая геометрия сохраняет исходный масштаб и локальный origin DFF.
    #[serde(default)]
    pub world_geometry: bool,
}

fn default_scene_object_visibility() -> bool {
    true
}

/// Объект сцены.
pub struct SceneObject<'gpu> {
    pub id: String,

    // Важно: DescriptorSet уничтожаются раньше текстур.
    _descriptor_sets: DescriptorSetCollection<'gpu>,

    pub geometries: Vec<SceneGeometry<'gpu>>,
    _textures: Vec<Rc<Texture<'gpu>>>,

    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scale: f32,
    pub visible: bool,
    /// GTA World DFF использует нулевой origin offset; Preview сохраняет legacy offset.
    pub world_geometry: bool,
    pub parent_id: Option<String>,
    pub world_transform: Matrix4<f32>,

    #[allow(dead_code)]
    pub name: String,

    #[allow(dead_code)]
    pub skeleton: Option<Skeleton>,
}

impl SceneObject<'_> {
    /// Отложенные TXD не должны попадать в draw calls до завершения upload.
    pub fn textures_ready(&self) -> bool {
        self._textures.iter().all(|texture| texture.is_ready())
    }

    /// Проверяет VBO/EBO всех геометрий и освобождает staging после fence.
    pub fn meshes_ready(&self) -> bool {
        self.geometries.iter().all(|geometry| {
            geometry.vertex_buffer.is_ready()
                && geometry.submeshes.iter().all(|submesh| submesh.index_buffer.is_ready())
        })
    }
}

impl SceneObject<'_> {
    /// Локальная матрица объекта; порядок операций совместим с прежним Renderer.
    pub fn local_matrix(&self) -> Matrix4<f32> {
        let origin_offset = if self.world_geometry { 0.0 } else { 1.0 };
        Matrix4::from_translation(Vector3::new(
            self.pos[0],
            self.pos[1],
            self.pos[2] + origin_offset,
        ))
            * Matrix4::from_angle_z(cgmath::Rad(self.rot[2]))
            * Matrix4::from_angle_y(cgmath::Rad(self.rot[1]))
            * Matrix4::from_angle_x(cgmath::Rad(self.rot[0]))
            * Matrix4::from_scale(self.scale)
    }

    pub fn world_matrix(&self) -> Matrix4<f32> { self.world_transform }
}

/// Валидирует граф и возвращает parent-before-child порядок индексов.
pub fn scene_hierarchy_order(specs: &[SceneObjectSpec]) -> Result<Vec<usize>> {
    fn visit(i: usize, specs: &[SceneObjectSpec], ids: &HashMap<String, usize>, state: &mut [u8], out: &mut Vec<usize>) -> Result<()> {
        if state[i] == 2 { return Ok(()); }
        if state[i] == 1 { anyhow::bail!("Обнаружен цикл Parent/Child около объекта {}", specs[i].id); }
        state[i] = 1;
        if let Some(parent) = specs[i].parent_id.as_deref() {
            let p = *ids.get(parent).ok_or_else(|| anyhow::anyhow!("Родитель {} объекта {} отсутствует в сцене", parent, specs[i].id))?;
            if p == i { anyhow::bail!("Объект {} не может быть родителем самому себе", specs[i].id); }
            visit(p, specs, ids, state, out)?;
        }
        state[i] = 2;
        out.push(i);
        Ok(())
    }
    let mut ids = HashMap::with_capacity(specs.len());
    for (i, spec) in specs.iter().enumerate() {
        if spec.id.trim().is_empty() { anyhow::bail!("Scene Object ID не может быть пустым"); }
        if ids.insert(spec.id.clone(), i).is_some() { anyhow::bail!("Повторяющийся Scene Object ID: {}", spec.id); }
    }
    let mut state = vec![0; specs.len()];
    let mut out = Vec::with_capacity(specs.len());
    for i in 0..specs.len() { visit(i, specs, &ids, &mut state, &mut out)?; }
    Ok(out)
}

/// Конвертация вершин DFF (GTA Y-up) → Vulkan Z-up + нормализация масштаба
fn position_bounds(positions: &[f32], nverts: usize) -> Option<([f32; 3], [f32; 3])> {
    let coordinate_count = nverts.checked_mul(3)?;
    let positions = positions.get(..coordinate_count)?;

    if nverts == 0 {
        return None;
    }

    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for vertex in positions.chunks_exact(3) {
        for axis in 0..3 {
            let value = vertex[axis];

            if !value.is_finite() {
                return None;
            }

            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }

    Some((min, max))
}

fn model_bounds(meshes: &[dff_parser::DffMesh]) -> Option<([f32; 3], [f32; 3])> {
    if meshes.is_empty() {
        return None;
    }

    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for mesh in meshes {
        if mesh.positions.len() % 3 != 0 {
            return None;
        }

        let nverts = mesh.positions.len() / 3;
        let (mesh_min, mesh_max) = position_bounds(&mesh.positions, nverts)?;

        for axis in 0..3 {
            min[axis] = min[axis].min(mesh_min[axis]);
            max[axis] = max[axis].max(mesh_max[axis]);
        }
    }

    Some((min, max))
}

// pub fn convert_dff_vertices(positions: &[f32], uvs: &[f32], nverts: usize) -> Vec<Vertex> {
//     let Some((min, max)) = position_bounds(positions, nverts) else {
//         return Vec::new();
//     };

//     convert_dff_vertices_with_bounds(positions, uvs, nverts, min, max)
// }

/// Конвертирует DFF в мировом режиме без preview-нормализации и центрирования.
fn convert_dff_vertices_world(
    positions: &[f32],
    uvs: &[f32],
    nverts: usize,
) -> Vec<Vertex> {
    let mut vertices = Vec::with_capacity(nverts);
    for index in 0..nverts {
        let uv = if uvs.len() >= (index + 1) * 2 {
            [uvs[index * 2], uvs[index * 2 + 1]]
        } else {
            [0.0, 0.0]
        };

        // GTA SA DFF: X=right, Y=up, Z=forward.
        // Vulkan world: X=right, Y=forward, Z=up. Размеры и origin сохраняются.
        vertices.push(Vertex {
            position: [
                positions[index * 3],
                -positions[index * 3 + 2],
                positions[index * 3 + 1],
            ],
            uv,
        });
    }
    vertices
}

fn convert_dff_vertices_with_bounds(
    positions: &[f32],
    uvs: &[f32],
    nverts: usize,
    min: [f32; 3],
    max: [f32; 3],
) -> Vec<Vertex> {
    let size_x = (max[0] - min[0]).max(0.001);
    let size_y = (max[1] - min[1]).max(0.001);
    let size_z = (max[2] - min[2]).max(0.001);

    let max_size = size_x.max(size_y).max(size_z);
    let scale = 2.0 / max_size;

    let cx = (min[0] + max[0]) * 0.5;
    let cy = (min[1] + max[1]) * 0.5;
    let cz = (min[2] + max[2]) * 0.5;

    let mut verts = Vec::with_capacity(nverts);

    for i in 0..nverts {
        let x = (positions[i * 3] - cx) * scale;
        let y = (positions[i * 3 + 1] - cy) * scale;
        let z = (positions[i * 3 + 2] - cz) * scale;

        let uv = if uvs.len() >= (i + 1) * 2 {
            [uvs[i * 2], uvs[i * 2 + 1]]
        } else {
            [0.0, 0.0]
        };

        // GTA: X=right, Y=up, Z=forward → Vulkan: X=right, Y=forward, Z=up.
        verts.push(Vertex {
            position: [x, -z, y],
            uv,
        });
    }

    verts
}

/// Формирует порядок поиска TXD с учётом цепочки наследования TXDP.
fn preview_txd_candidates(
    model: &str,
    preferred_txd: Option<&str>,
    parent_links: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    let mut candidates = Vec::<String>::new();
    let mut pending = Vec::<String>::new();

    if let Some(name) = preferred_txd.filter(|name| !name.trim().is_empty()) {
        pending.push(name.trim().to_string());
    }
    pending.push(model.to_string());

    // Обходим родителей в ширину: сначала словарь модели, затем общие словари.
    while !pending.is_empty() {
        let candidate = pending.remove(0);
        if candidate.trim().is_empty()
            || candidates.iter().any(|value| value.eq_ignore_ascii_case(&candidate))
        {
            continue;
        }
        let key = candidate.to_ascii_lowercase();
        candidates.push(candidate);
        if let Some(parents) = parent_links.get(&key) {
            pending.extend(parents.iter().cloned());
        }
    }

    candidates
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MaterialGroup {
    pub(crate) texture_name: Option<String>,
    pub(crate) indices: Vec<u32>,
}

/// Разделяет треугольники по Material ID.
///
/// Порядок появления материалов и порядок треугольников внутри
/// каждого материала сохраняются.
///
/// Некорректный Material ID безопасно отправляется в fallback-группу.
fn group_material_indices(
    indices: &[u32],
    triangle_materials: &[u16],
    material_texture_names: &[Option<String>],
    vertex_count: usize,
) -> Result<Vec<MaterialGroup>> {
    if indices.is_empty() || indices.len() % 3 != 0 {
        anyhow::bail!("Некорректный Index Buffer геометрии");
    }

    let triangle_count = indices.len() / 3;

    if !triangle_materials.is_empty() && triangle_materials.len() != triangle_count {
        anyhow::bail!("Количество Material ID не соответствует количеству треугольников");
    }

    for &index in indices {
        let index = usize::try_from(index)
            .map_err(|_| anyhow::anyhow!("Индекс вершины не помещается в usize"))?;

        if index >= vertex_count {
            anyhow::bail!("Индекс вершины выходит за границы Vertex Buffer");
        }
    }

    let mut groups = Vec::<MaterialGroup>::new();
    let mut group_lookup = HashMap::<Option<usize>, usize>::new();

    for (triangle_index, triangle) in indices.chunks_exact(3).enumerate() {
        let material_id = triangle_materials.get(triangle_index).and_then(|value| {
            let id = usize::from(*value);

            (id < material_texture_names.len()).then_some(id)
        });

        let group_index = if let Some(index) = group_lookup.get(&material_id) {
            *index
        } else {
            let index = groups.len();

            let texture_name = material_id.and_then(|id| material_texture_names[id].clone());

            groups.push(MaterialGroup {
                texture_name,
                indices: Vec::new(),
            });

            group_lookup.insert(material_id, index);

            index
        };

        groups[group_index].indices.extend_from_slice(triangle);
    }

    Ok(groups)
}

/// Загружает необходимые растры из TXD.
///
/// IDE TXD имеет приоритет. Если в нём отсутствуют необходимые текстуры,
/// недостающие растры ищутся в TXD с именем модели.
fn load_preview_txd_rasters(
    root: &str,
    model: &str,
    preferred_txd: Option<&str>,
    wanted_textures: &HashSet<String>,
) -> HashMap<String, (String, txd_parser::TxdRaster)> {
    let mut result = HashMap::new();

    if wanted_textures.is_empty() {
        return result;
    }

    // TXDP связывает индивидуальный словарь модели с общими vehicle/общими текстурами.
    let parent_links = crate::gta_assets::parse_txd_parent_links(std::path::Path::new(root));
    let candidates = preview_txd_candidates(model, preferred_txd, &parent_links);

    eprintln!(
        "[scene] DFF {} texture lookup: wanted={:?}, TXDP candidates={:?}",
        model, wanted_textures, candidates
    );

    for candidate in candidates {
        match txd_parser::load_txd_rasters(root, &candidate) {
            Ok(rasters) if !rasters.is_empty() => {
                let before = result.len();

                for raster in rasters {
                    let key = raster.name.to_lowercase();

                    if !key.is_empty() {
                        result.entry(key).or_insert_with(|| (candidate.to_string(), raster));
                    }
                }

                eprintln!(
                    "[scene] DFF {}: TXD {} добавил {} растров",
                    model,
                    candidate,
                    result.len().saturating_sub(before)
                );

                if wanted_textures.iter().all(|name| result.contains_key(name)) {
                    break;
                }
            }

            Ok(_) => {
                eprintln!("[scene] TXD {} не содержит растров", candidate);
            }

            Err(error) => {
                eprintln!(
                    "[scene] Не удалось загрузить TXD {} для {}: {}",
                    candidate, model, error
                );
            }
        }
    }

    // TXDP задаёт наследование словарей, но не гарантирует, что имя общего
    // словаря известно или что он вообще существует отдельным файлом.
    // Поэтому оставшиеся имена ищем напрямую внутри всех TXD в IMG.
    let unresolved = wanted_textures
        .iter()
        .filter(|name| !result.contains_key(*name))
        .cloned()
        .collect::<HashSet<_>>();
    if !unresolved.is_empty() {
        match txd_parser::load_txd_rasters_for_textures(root, &unresolved) {
            Ok(found) => {
                for (name, (dictionary, raster)) in found {
                    result.entry(name).or_insert((dictionary, raster));
                }
            }
            Err(error) => {
                eprintln!(
                    "[scene] DFF {}: глобальный поиск текстур завершился ошибкой: {error:#}",
                    model
                );
            }
        }
    }

    let missing = wanted_textures.iter()
        .filter(|name| !result.contains_key(*name))
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        eprintln!(
            "[scene] DFF {} missing textures after TXD lookup: {:?}; loaded_rasters={}",
            model, missing, result.len()
        );
    }

    result
}

/// Полностью владеющие CPU-данные модели. Структура безопасно передаётся worker → render thread.
/// Полностью проверенная CPU-геометрия, готовая к передаче в GPU upload queue.
/// CPU-геометрия, готовая к передаче в incremental GPU upload pipeline.
pub(crate) struct PreparedGeometryCpu {
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) groups: Vec<MaterialGroup>,
}

/// CPU-пакет модели. В нём больше нет необходимости повторно разбирать DFF
/// или конвертировать вершины на render thread.
pub struct PreparedSceneCpuAssets {
    /// Геометрия остаётся CPU-owned до завершения admission в GPU очередь.
    pub(crate) geometries: Vec<PreparedGeometryCpu>,
    pub(crate) txd_rasters: HashMap<String, (String, txd_parser::TxdRaster)>,
    pub(crate) source_fingerprint: String,
    pub(crate) wanted_textures: HashSet<String>,
    pub(crate) estimated_geometry_bytes: u64,
    pub(crate) world_geometry: bool,
}


/// Ожидающий GPU-объект: CPU payload и материал-метаданные живут до полной
/// готовности всех VBO/EBO. Частично загруженные буферы наружу не выдаются.
pub(crate) struct PendingSceneObject<'gpu> {
    gpu: &'gpu Gpu,
    object_id: String,
    assets: Option<PreparedSceneCpuAssets>,
    geometry_queue: mesh::IncrementalGeometryQueue<'gpu>,
    completed_geometries: Vec<Option<mesh::CompletedGeometryUpload<'gpu>>>,
    cached_geometries: Vec<bool>,
    /// TXD raster, ожидающие выделения GPU-бюджета по кадрам.
    texture_queue: std::collections::VecDeque<(String, String, u32, u32, Vec<u8>)>,
    /// Загруженные и найденные в кеше текстуры, готовые к привязке материалов.
    loaded_textures: HashMap<String, Rc<Texture<'gpu>>>,
    textures_initialized: bool,
}

impl<'gpu> PendingSceneObject<'gpu> {
    /// Создаёт назначения VBO/EBO и ставит каждую геометрию в bounded очередь.
    /// На этом этапе queue_submit не выполняется: загрузка начинается в advance.
    pub(crate) fn new(
        gpu: &'gpu Gpu,
        root: &str,
        object_id: String,
        mut assets: PreparedSceneCpuAssets,
        cached_geometries: Vec<bool>,
    ) -> Result<Self> {
        if object_id.trim().is_empty() {
            anyhow::bail!("PendingSceneObject требует непустой ID");
        }
        if assets.geometries.is_empty() {
            anyhow::bail!("PendingSceneObject не может содержать пустую геометрию");
        }

        let geometry_count = assets.geometries.len();
        if cached_geometries.len() != geometry_count {
            anyhow::bail!("PendingSceneObject cache mask не совпадает с количеством геометрий");
        }
        let max_bytes = assets.estimated_geometry_bytes.max(4);
        let mut geometry_queue =
            mesh::IncrementalGeometryQueue::new(geometry_count, max_bytes)?;

        // Incremental upload владеет staging payload, а assets сохраняет CPU
        // вершины и группы материалов для picking и финальной сборки SceneObject.
        for (index, geometry) in assets.geometries.iter().enumerate() {
            if cached_geometries[index] {
                // Геометрия уже находится в MeshCache: повторный VBO/EBO upload не нужен.
                continue;
            }
            let index_groups = geometry
                .groups
                .iter()
                .map(|group| group.indices.as_slice())
                .collect::<Vec<_>>();
            let upload =
                mesh::IncrementalGeometryUpload::new(gpu, &geometry.vertices, &index_groups)?;
            geometry_queue.enqueue(format!("{object_id}:{index}"), upload)?;
        }

        // Сортируем имена, чтобы порядок texture uploads был детерминированным.
        let mut texture_names = assets.wanted_textures.iter().cloned().collect::<Vec<_>>();
        texture_names.sort_unstable();
        let mut texture_queue = std::collections::VecDeque::new();
        for texture_name in texture_names {
            let Some((source_txd, raster)) = assets.txd_rasters.get_mut(&texture_name) else {
                continue;
            };
            let cache_key = format!(
                "{}:{}:{}:{}",
                root.to_ascii_lowercase(),
                source_txd.to_ascii_lowercase(),
                texture_name,
                assets.source_fingerprint
            );
            texture_queue.push_back((
                texture_name,
                cache_key,
                raster.width,
                raster.height,
                std::mem::take(&mut raster.rgba),
            ));
        }

        Ok(Self {
            gpu,
            object_id,
            assets: Some(assets),
            geometry_queue,
            completed_geometries: (0..geometry_count).map(|_| None).collect(),
            cached_geometries,
            texture_queue,
            loaded_textures: HashMap::new(),
            textures_initialized: false,
        })
    }

    /// Отправляет не более разрешённого общим бюджетом числа GPU chunks.
    /// Fence проверяется неблокирующе; готовые буферы остаются приватными.
    pub(crate) fn advance(
        &mut self,
        budget: &mut crate::vulkan::renderer::UploadFrameBudget,
        texture_cache: &mut TextureCache<'gpu>,
    ) -> Result<bool> {
        self.geometry_queue.advance_with_budget(budget)?;

        while let Some(completed) = self.geometry_queue.take_completed() {
            // ID upload содержит исходный индекс геометрии, чтобы cache hit не сдвигал результаты.
            let index = completed
                .id
                .rsplit(':')
                .next()
                .and_then(|value| value.parse::<usize>().ok())
                .ok_or_else(|| anyhow::anyhow!("PendingSceneObject получил upload с некорректным ID"))?;
            let cached = self.cached_geometries.get(index)
                .ok_or_else(|| anyhow::anyhow!("PendingSceneObject получил неизвестный geometry index {index}"))?;
            if *cached || self.completed_geometries[index].is_some() {
                anyhow::bail!("PendingSceneObject получил повторный upload geometry #{index}");
            }
            self.completed_geometries[index] = Some(completed);
        }

        // Cache hits не требуют staging и Vulkan submit.
        if !self.textures_initialized {
            let mut misses = std::collections::VecDeque::new();
            while let Some((name, key, width, height, rgba)) = self.texture_queue.pop_front() {
                if let Some(cached) = texture_cache.get(&key) {
                    self.loaded_textures.insert(name, cached);
                } else {
                    misses.push_back((name, key, width, height, rgba));
                }
            }
            self.texture_queue = misses;
            self.textures_initialized = true;
        }

        // Отправляем один batch за кадр. Обычные текстуры соблюдают общий
        // byte budget; oversized raster получает отдельный submit только если
        // в текущем кадре ещё не было других GPU upload операций.
        if !self.texture_queue.is_empty()
            && budget.remaining_jobs() > 0
            && (budget.remaining_bytes() >= 4
                || (budget.consumed_bytes() == 0 && budget.consumed_jobs() == 0))
        {
            let mut batch_bytes = 0u64;
            let mut batch = Vec::new();
            while let Some((_, _, _, _, rgba)) = self.texture_queue.front() {
                let bytes = u64::try_from(rgba.len())?;
                if bytes == 0 {
                    self.texture_queue.pop_front();
                    continue;
                }
                if batch_bytes.saturating_add(bytes) > budget.remaining_bytes() {
                    // Oversized raster отправляется отдельным submit только
                    // в пустом бюджете кадра: он не должен навсегда блокировать очередь.
                    if batch.is_empty()
                        && budget.consumed_bytes() == 0
                        && budget.consumed_jobs() == 0
                    {
                        let item = self.texture_queue.pop_front()
                            .ok_or_else(|| anyhow::anyhow!("Texture queue изменилась во время batch"))?;
                        batch_bytes = bytes;
                        batch.push(item);
                    }
                    break;
                }
                let item = self.texture_queue.pop_front()
                    .ok_or_else(|| anyhow::anyhow!("Texture queue изменилась во время batch"))?;
                batch_bytes = batch_bytes.saturating_add(bytes);
                batch.push(item);
                if batch.len() >= 64 {
                    break;
                }
            }

            if !batch.is_empty() {
                // Передаём пиксели в staging без второго полного CPU-копирования.
                let entries = batch.iter_mut()
                    .map(|(_, _, width, height, rgba)| {
                        (*width, *height, std::mem::take(rgba))
                    })
                    .collect::<Vec<_>>();
                match texture::create_textures_rgba_batch_async(self.gpu, &entries) {
                    Ok(created) => {
                        // Фиксируем расход только после успешного queue_submit.
                        budget.record_submission(batch_bytes)?;
                        for ((name, key, _, _, _), texture) in batch.into_iter().zip(created) {
                            let shared = Rc::new(texture);
                            texture_cache.insert(key, Rc::clone(&shared));
                            self.loaded_textures.insert(name, shared);
                        }
                    }
                    Err(error) => {
                        eprintln!(
                            "[scene] Texture upload batch для {} завершился ошибкой: {error:#}; используем fallback",
                            self.object_id
                        );
                    }
                }
            }
        }

        Ok(self.is_complete())
    }

    /// Объект готов после геометрии, texture queue и всех Vulkan upload fences.
    pub(crate) fn is_complete(&self) -> bool {
        self.assets.as_ref().is_some_and(|assets| {
            assets.geometries.len() == self.completed_geometries.len()
                && self.cached_geometries.iter().enumerate().all(|(index, cached)| {
                    *cached || self.completed_geometries[index].is_some()
                })
                && self.geometry_queue.is_empty()
                && self.texture_queue.is_empty()
                && self.loaded_textures.values().all(|texture| texture.is_ready())
        })
    }

    pub(crate) fn object_id(&self) -> &str {
        &self.object_id
    }

    pub(crate) fn completed_geometry_count(&self) -> usize {
        self.completed_geometries.iter().filter(|upload| upload.is_some()).count()
    }

    /// Передаёт CPU материалы и полностью завершённые GPU буферы финализатору.
    /// Вызов до завершения всех fence запрещён.
    pub(crate) fn into_completed(
        mut self,
    ) -> Result<(
        PreparedSceneCpuAssets,
        Vec<Option<mesh::CompletedGeometryUpload<'gpu>>>,
        HashMap<String, Rc<Texture<'gpu>>>,
    )> {
        if !self.is_complete() {
            anyhow::bail!(
                "PendingSceneObject {} ещё не завершил все GPU uploads",
                self.object_id
            );
        }
        let assets = self
            .assets
            .take()
            .ok_or_else(|| anyhow::anyhow!("CPU payload PendingSceneObject уже извлечён"))?;
        Ok((assets, self.completed_geometries, self.loaded_textures))
    }
}

impl PreparedSceneCpuAssets {
    /// Оценка полного объёма VBO/EBO для admission control очереди GPU upload.
    pub fn estimated_geometry_bytes(&self) -> u64 {
        self.estimated_geometry_bytes
    }

    /// Количество геометрий, которые предстоит передать в GPU upload pipeline.
    pub fn geometry_count(&self) -> usize {
        self.geometries.len()
    }

    /// Количество уникальных текстур, найденных в материалах DFF.
    pub fn texture_count(&self) -> usize {
        self.wanted_textures.len()
    }
}

/// Читает DFF, декодирует нужные TXD и подготавливает CPU-данные вне render thread.
pub fn prepare_scene_cpu_assets(
    root: &str,
    model: &str,
    preferred_txd: Option<&str>,
    world_geometry: bool,
) -> Result<PreparedSceneCpuAssets> {
    let dff = dff_parser::load_dff_model(std::path::Path::new(root), model)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    // Bounds и список материалов считаются на worker-е, чтобы не занимать render thread.
    let model_bounds = model_bounds(&dff.meshes)
        .ok_or_else(|| anyhow::anyhow!("Пустая или некорректная геометрия"))?;
    let wanted_textures: HashSet<String> = dff
        .meshes
        .iter()
        .flat_map(|geometry| geometry.material_texture_names.iter().flatten())
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();

    // Диагностика отделяет ошибку разбора Material List от отсутствующего TXD.
    let material_slots = dff.meshes.iter()
        .map(|geometry| geometry.material_texture_names.len())
        .sum::<usize>();
    let named_material_slots = dff.meshes.iter()
        .flat_map(|geometry| geometry.material_texture_names.iter())
        .filter(|name| name.as_ref().is_some_and(|value| !value.trim().is_empty()))
        .count();
    let mut global_texture_names = dff.texture_names.clone();
    global_texture_names.sort_unstable();
    global_texture_names.dedup_by(|left, right| left.eq_ignore_ascii_case(right));

    eprintln!(
        "[scene] DFF {} materials: geometries={}, slots={}, named={}, wanted={:?}, global_names={:?}",
        model,
        dff.meshes.len(),
        material_slots,
        named_material_slots,
        wanted_textures,
        global_texture_names
    );

    // Конвертацию вершин и группировку индексов выполняем здесь, на CPU worker.
    // Render thread получит готовые payload и будет заниматься только Vulkan/cache.
    let mut geometries = Vec::with_capacity(dff.meshes.len());
    let mut estimated_geometry_bytes = 0u64;
    for (geometry_index, geometry) in dff.meshes.iter().enumerate() {
        let vertex_count = geometry.positions.len() / 3;
        if vertex_count == 0 || geometry.indices.is_empty() {
            anyhow::bail!("Пустая геометрия #{geometry_index}");
        }

        let vertices = if world_geometry {
            convert_dff_vertices_world(&geometry.positions, &geometry.uvs, vertex_count)
        } else {
            convert_dff_vertices_with_bounds(
                &geometry.positions,
                &geometry.uvs,
                vertex_count,
                model_bounds.0,
                model_bounds.1,
            )
        };
        if vertices.len() != vertex_count {
            anyhow::bail!("Некорректные позиции геометрии #{geometry_index}");
        }

        let groups = group_material_indices(
            &geometry.indices,
            &geometry.triangle_materials,
            &geometry.material_texture_names,
            vertex_count,
        )?;
        if groups.is_empty() {
            anyhow::bail!("Геометрия #{geometry_index} не содержит Submesh");
        }

        // Считаем реальный объём всех VBO/EBO, включая разбиение по материалам.
        let vertex_bytes = u64::try_from(std::mem::size_of_val(vertices.as_slice()))?;
        let index_bytes = groups.iter().try_fold(0u64, |total, group| {
            let bytes = u64::try_from(
                group.indices.len().saturating_mul(std::mem::size_of::<u32>())
            )?;
            Ok::<u64, anyhow::Error>(total.saturating_add(bytes))
        })?;
        estimated_geometry_bytes = estimated_geometry_bytes
            .saturating_add(vertex_bytes)
            .saturating_add(index_bytes);

        geometries.push(PreparedGeometryCpu { vertices, groups });
    }

    let txd_rasters = load_preview_txd_rasters(root, model, preferred_txd, &wanted_textures);
    let source_fingerprint =
        crate::asset_cache::model_sources_fingerprint(std::path::Path::new(root));

    Ok(PreparedSceneCpuAssets {
        geometries,
        txd_rasters,
        source_fingerprint,
        wanted_textures,
        estimated_geometry_bytes,
        world_geometry,
    })
}

pub fn load_dff_to_scene<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    pos: [f32; 3],
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
    texture_cache: &mut TextureCache<'gpu>,
    mesh_cache: &mut MeshCache<'gpu>,
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    load_dff_to_scene_with_txd(
        gpu,
        root,
        model,
        None,
        pos,
        fallback_set,
        descriptor_pool,
        descriptor_set_layout,
        texture_cache,
        mesh_cache,
        write_tex_set,
    )
}

pub fn load_dff_to_scene_with_txd<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    txd_name: Option<&str>,
    pos: [f32; 3],
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
    texture_cache: &mut TextureCache<'gpu>,
    mesh_cache: &mut MeshCache<'gpu>,
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    let prepared = prepare_scene_cpu_assets(root, model, txd_name, false)?;
    load_prepared_dff_to_scene(
        gpu, root, model, pos, prepared, fallback_set, descriptor_pool,
        descriptor_set_layout, texture_cache, mesh_cache, write_tex_set,
    )
}

/// Создаёт Vulkan-ресурсы из уже подготовленных CPU-данных.
pub fn load_prepared_dff_to_scene<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    pos: [f32; 3],
    prepared: PreparedSceneCpuAssets,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
    texture_cache: &mut TextureCache<'gpu>,
    mesh_cache: &mut MeshCache<'gpu>,
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    load_prepared_dff_to_scene_with_uploads(
        gpu, root, model, pos, prepared, None, None, fallback_set, descriptor_pool,
        descriptor_set_layout, texture_cache, mesh_cache, write_tex_set,
    )
}

/// Финализирует PendingSceneObject, используя только полностью завершённые VBO/EBO.
/// Частично загруженные буферы не могут попасть в SceneObject или MeshCache.
pub(crate) fn load_prepared_dff_to_scene_with_uploads<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    pos: [f32; 3],
    prepared: PreparedSceneCpuAssets,
    uploaded_geometries: Option<Vec<Option<mesh::CompletedGeometryUpload<'gpu>>>>,
    preloaded_textures: Option<HashMap<String, Rc<Texture<'gpu>>>>,
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
    texture_cache: &mut TextureCache<'gpu>,
    mesh_cache: &mut MeshCache<'gpu>,
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    let mut uploaded_geometries = uploaded_geometries.unwrap_or_default().into_iter();

    let PreparedSceneCpuAssets {
        geometries,
        mut txd_rasters,
        source_fingerprint,
        wanted_textures,
        estimated_geometry_bytes: _,
        world_geometry,
    } = prepared;

    // Ресурсы объявлены до DescriptorSetCollection.
    // При ошибке DescriptorSet будут освобождены раньше текстур.
    // Сохраняем сильные ссылки до уничтожения DescriptorSetCollection.
    let has_preloaded_textures = preloaded_textures.is_some();
    let mut loaded_textures = preloaded_textures.unwrap_or_default();
    let mut gpu_textures: Vec<Rc<Texture<'gpu>>> = loaded_textures.values().cloned().collect();

    // Обычный синхронный путь использует batch fallback; PendingSceneObject
    // передаёт сюда уже загруженные в пределах frame budget текстуры.
    
    let mut pending_textures = Vec::<(String, String, u32, u32, Vec<u8>)>::new();

    for texture_name in &wanted_textures {
        if loaded_textures.contains_key(texture_name) || has_preloaded_textures {
            // PendingSceneObject уже обработал этот raster: при ошибке оставляем fallback.
            continue;
        }
        let Some((source_txd, raster)) = txd_rasters.get_mut(texture_name) else {
            continue;
        };
        let cache_key = format!(
            "{}:{}:{}:{}",
            root.to_ascii_lowercase(),
            source_txd.to_ascii_lowercase(),
            texture_name,
            source_fingerprint
        );

        if let Some(cached) = texture_cache.get(&cache_key) {
            loaded_textures.insert(texture_name.clone(), Rc::clone(&cached));
            gpu_textures.push(cached);
        } else {
            // Передаём RGBA буфер в staging без дополнительного полного clone().
            // Raster сохраняет метаданные для material lookup, а его пиксели
            // после этого принадлежат очереди GPU upload.
            pending_textures.push((
                texture_name.clone(),
                cache_key,
                raster.width,
                raster.height,
                std::mem::take(&mut raster.rgba),
            ));
        }
    }

    if !pending_textures.is_empty() {
        let batch_entries = pending_textures
            .iter_mut()
            .map(|(_, _, width, height, rgba)| {
                (*width, *height, std::mem::take(rgba))
            })
            .collect::<Vec<_>>();

        match texture::create_textures_rgba_batch_async(gpu, &batch_entries) {
            Ok(created_textures) => {
                for ((texture_name, cache_key, _, _, _), created) in
                    pending_textures.into_iter().zip(created_textures)
                {
                    let shared = Rc::new(created);
                    texture_cache.insert(cache_key, Rc::clone(&shared));
                    loaded_textures.insert(texture_name, Rc::clone(&shared));
                    gpu_textures.push(shared);
                }
            }
            Err(error) => {
                // Ошибка одного batch не ломает геометрию: материалы без
                // доступной GPU-текстуры ниже получат штатный fallback descriptor.
                eprintln!(
                    "[scene] Не удалось пакетно загрузить {} текстур для {}: {}",
                    pending_textures.len(),
                    model,
                    error
                );
            }
        }
    }

    // CPU payload уже подготовлен: размер берём из переданного пакета геометрии.
    let mut gpu_geometries = Vec::with_capacity(geometries.len());

    let mut texture_sets = HashMap::<String, vk::DescriptorSet>::new();

    let mut descriptor_sets = DescriptorSetCollection::new(&gpu.device, descriptor_pool);

    let mut total_vertices = 0usize;
    let mut total_submeshes = 0usize;

    for (geometry_index, prepared_geometry) in geometries.into_iter().enumerate() {
        // Все CPU-операции уже выполнены worker-ом; здесь только потребление payload.
        let vertices = prepared_geometry.vertices;
        let groups = prepared_geometry.groups;
        let vertex_count = vertices.len();

        // Ключ учитывает GTA root, версию исходников, модель и геометрию.
        let mesh_key = mesh_cache_key(
            root,
            model,
            &source_fingerprint,
            world_geometry,
            geometry_index,
        );
        let cached_buffers = mesh_cache.get(&mesh_key);
        let was_cached = cached_buffers.is_some();
        let completed_upload = uploaded_geometries.next().flatten();
        let (vertex_buffer, index_buffers) = if let Some((vertex, indices)) = cached_buffers {
            // При cache hit ранее созданные incremental buffers освобождаются через RAII.
            drop(completed_upload);
            (vertex, indices)
        } else if let Some(completed) = completed_upload {
            // Проверяем соответствие завершённого upload исходному CPU payload.
            let expected_indices = groups.iter().map(|group| group.indices.len()).collect::<Vec<_>>();
            if completed.vertex_count != vertex_count
                || completed.index_counts != expected_indices
                || !completed.id.ends_with(&format!(":{geometry_index}"))
            {
                anyhow::bail!("Incremental upload не соответствует геометрии #{geometry_index} модели {model}");
            }
            (
                Rc::new(completed.vertex_buffer),
                completed.index_buffers.into_iter().map(Rc::new).collect(),
            )
        } else {
            // Обычный синхронный путь остаётся для preview и старых вызовов API.
            let index_groups = groups.iter()
                .map(|group| group.indices.as_slice())
                .collect::<Vec<_>>();
            let (vertex, indices) =
                mesh::create_geometry_buffers(gpu, &vertices, &index_groups)?;
            (Rc::new(vertex), indices.into_iter().map(Rc::new).collect())
        };

        let mut submeshes = Vec::with_capacity(groups.len());
        let mut geometry_cache_bytes = std::mem::size_of_val(vertices.as_slice());
        for group in &groups {
            geometry_cache_bytes = geometry_cache_bytes.saturating_add(
                group.indices.len().saturating_mul(std::mem::size_of::<u32>())
            );
        }

        for group in groups {
            let descriptor_set = if let Some(texture_name) = group.texture_name {
                let key = texture_name.to_lowercase();

                if let Some(set) = texture_sets.get(&key) {
                    *set
                } else {
                    let resolved_set = if let Some((_, raster)) = txd_rasters.get(&key) {
                        if let Some(shared_texture) = loaded_textures.get(&key).cloned() {
                            let set = descriptor_sets.allocate(descriptor_set_layout)?;
                            write_tex_set(gpu, set, &shared_texture);
                            eprintln!("[scene] DFF {}: материал использует текстуру {}", model, raster.name);
                            set
                        } else {
                            fallback_set
                        }
                    } else {
                        eprintln!(
                            "[scene] DFF {}: текстура {} не найдена, используется fallback",
                            model, texture_name
                        );

                        fallback_set
                    };

                    // Кэшируем и успешный, и fallback-результат.
                    texture_sets.insert(key, resolved_set);

                    resolved_set
                }
            } else {
                fallback_set
            };

            let index_count = u32::try_from(group.indices.len())
                .map_err(|_| anyhow::anyhow!("Слишком много индексов в Submesh"))?;

            let index_buffer = index_buffers.get(submeshes.len())
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Для Submesh отсутствует Index Buffer"))?;

            submeshes.push(SceneSubmesh {
                index_buffer,
                index_count,
                descriptor_set,
                cpu_indices: group.indices,
            });
        }

        total_vertices = total_vertices.saturating_add(vertex_count);
        total_submeshes = total_submeshes.saturating_add(submeshes.len());

        let cpu_vertices = vertices.iter().map(|vertex| vertex.position).collect();

        if !was_cached {
            mesh_cache.insert(
                mesh_key,
                Rc::clone(&vertex_buffer),
                index_buffers,
                geometry_cache_bytes,
            );
        }

        gpu_geometries.push(SceneGeometry {
            vertex_buffer,
            cpu_vertices,
            submeshes,
        });
    }

    if uploaded_geometries.next().is_some() {
        anyhow::bail!("PendingSceneObject содержит лишние завершённые геометрии для модели {model}");
    }

    if gpu_geometries.is_empty() || total_submeshes == 0 {
        anyhow::bail!("DFF не содержит пригодных для отрисовки Submesh");
    }

    eprintln!(
        "[scene] DFF {}: geometries={}, submeshes={}, verts={}, textures={}",
        model,
        gpu_geometries.len(),
        total_submeshes,
        total_vertices,
        gpu_textures.len()
    );

    Ok(SceneObject {
        id: String::new(),

        // Важно: DescriptorSet уничтожаются раньше текстур.
        _descriptor_sets: descriptor_sets,

        geometries: gpu_geometries,
        _textures: gpu_textures,

        pos,
        rot: [0.0, 0.0, 0.0],
        scale: 1.0,
        visible: true,
        world_geometry,
        parent_id: None,
        // Preview сохраняет legacy offset; GTA World использует абсолютную координату.
        world_transform: Matrix4::from_translation(Vector3::new(
            pos[0],
            pos[1],
            pos[2] + if world_geometry { 0.0 } else { 1.0 },
        )),

        name: model.to_string(),
        skeleton: None,
    })
}

/// Логическая сцена, которой принадлежат GPU-объекты.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneId {
    Editor,
    AssetPreview,
}

/// Независимое хранилище объектов разных сцен.
///
/// Само по себе не владеет Vulkan Device и не создаёт GPU-ресурсы.
/// Оно только разделяет владение SceneObject между сценами.
pub struct SceneStore<T> {
    editor: Vec<T>,
    asset_preview: Vec<T>,
}

impl<T> Default for SceneStore<T> {
    fn default() -> Self {
        Self {
            editor: Vec::new(),
            asset_preview: Vec::new(),
        }
    }
}

impl<T> SceneStore<T> {
    pub fn objects(&self, scene: SceneId) -> &[T] {
        match scene {
            SceneId::Editor => &self.editor,
            SceneId::AssetPreview => &self.asset_preview,
        }
    }

    pub fn objects_mut(&mut self, scene: SceneId) -> &mut Vec<T> {
        match scene {
            SceneId::Editor => &mut self.editor,
            SceneId::AssetPreview => &mut self.asset_preview,
        }
    }
}

#[cfg(test)]
mod scene_store_tests {
    use super::{group_material_indices, SceneId, SceneStore};

    #[test]
    fn groups_triangles_by_material_without_reordering() {
        let indices = vec![0, 1, 2, 2, 1, 3, 0, 2, 3];

        let materials = vec![1, 0, 1];

        let texture_names = vec![Some("body".to_string()), Some("door".to_string())];

        let groups = group_material_indices(&indices, &materials, &texture_names, 4).unwrap();

        assert_eq!(groups.len(), 2);

        assert_eq!(groups[0].texture_name.as_deref(), Some("door"));

        assert_eq!(groups[0].indices, vec![0, 1, 2, 0, 2, 3]);

        assert_eq!(groups[1].texture_name.as_deref(), Some("body"));

        assert_eq!(groups[1].indices, vec![2, 1, 3]);
    }

    #[test]
    fn invalid_material_ids_use_fallback_group() {
        let indices = vec![0, 1, 2, 2, 1, 3];

        let materials = vec![0, 99];

        let texture_names = vec![Some("body".to_string())];

        let groups = group_material_indices(&indices, &materials, &texture_names, 4).unwrap();

        assert_eq!(groups.len(), 2);

        assert_eq!(groups[0].texture_name.as_deref(), Some("body"));

        assert_eq!(groups[1].texture_name, None);
        assert_eq!(groups[1].indices, vec![2, 1, 3]);
    }

    #[test]
    fn missing_material_table_uses_single_fallback_group() {
        let groups = group_material_indices(&[0, 1, 2, 2, 1, 3], &[], &[], 4).unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].texture_name, None);
        assert_eq!(groups[0].indices, vec![0, 1, 2, 2, 1, 3]);
    }

    #[test]
    fn rejects_mismatched_triangle_material_count() {
        let result =
            group_material_indices(&[0, 1, 2, 2, 1, 3], &[0], &[Some("body".to_string())], 4);

        assert!(result.is_err());
    }

    #[test]
    fn rejects_indices_outside_vertex_buffer() {
        let result = group_material_indices(&[0, 1, 4], &[0], &[Some("body".to_string())], 4);

        assert!(result.is_err());
    }

    #[test]
    fn clearing_preview_scene_keeps_editor_objects() {
        let mut scenes = SceneStore::<&str>::default();

        scenes.objects_mut(SceneId::Editor).push("editor-object");

        scenes
            .objects_mut(SceneId::AssetPreview)
            .push("preview-object");

        scenes.objects_mut(SceneId::AssetPreview).clear();

        assert!(scenes.objects(SceneId::AssetPreview).is_empty());
        assert_eq!(scenes.objects(SceneId::Editor), &["editor-object"]);
    }

    #[test]
    fn editor_and_preview_scenes_have_independent_storage() {
        let mut scenes = SceneStore::<&str>::default();

        scenes.objects_mut(SceneId::Editor).push("editor-object");
        scenes
            .objects_mut(SceneId::AssetPreview)
            .push("preview-object");

        assert_eq!(scenes.objects(SceneId::Editor), &["editor-object"]);

        assert_eq!(scenes.objects(SceneId::AssetPreview), &["preview-object"]);
    }

    #[test]
    fn empty_preview_scene_does_not_affect_editor_scene() {
        let mut scenes = SceneStore::<&str>::default();

        scenes.objects_mut(SceneId::Editor).push("editor-object");

        assert!(scenes.objects(SceneId::AssetPreview).is_empty());
        assert_eq!(scenes.objects(SceneId::Editor).len(), 1);
    }
}

#[test]
fn model_bounds_include_all_geometry_chunks() {
    use crate::dff_parser::DffMesh;

    let first = DffMesh {
        name: "first".into(),
        positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: vec![0, 1, 2],
        triangle_materials: vec![0],
        material_texture_names: Vec::new(),
    };

    let second = DffMesh {
        name: "second".into(),
        positions: vec![10.0, 0.0, 0.0, 11.0, 0.0, 1.0, 10.0, 1.0, 0.0],
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: vec![0, 1, 2],
        triangle_materials: vec![0],
        material_texture_names: Vec::new(),
    };

    assert_eq!(
        model_bounds(&[first, second]),
        Some(([0.0, 0.0, 0.0], [11.0, 1.0, 1.0]))
    );
}

#[test]
fn preview_prefers_ide_txd_before_model_name() {
    assert_eq!(
        preview_txd_candidates("vehicle", Some("vehicles"), &HashMap::new()),
        vec!["vehicles".to_string(), "vehicle".to_string()]
    );
}

#[test]
fn preview_does_not_duplicate_same_txd() {
    assert_eq!(
        preview_txd_candidates("vehicle", Some("Vehicle"), &HashMap::new()),
        vec!["Vehicle".to_string()]
    );
}

#[test]
fn preview_falls_back_when_ide_txd_is_empty() {
    assert_eq!(
        preview_txd_candidates("vehicle", Some("  "), &HashMap::new()),
        vec!["vehicle".to_string()]
    );
}

#[cfg(test)]
mod texture_lookup_tests {
    use super::preview_txd_candidates;
    use std::collections::HashMap;

    #[test]
    fn model_txd_is_followed_only_by_explicit_txdp_parents() {
        let mut parents = HashMap::new();
        parents.insert("admiral".to_string(), vec!["cars".to_string()]);
        parents.insert("cars".to_string(), vec!["vehicle".to_string()]);

        let candidates = preview_txd_candidates("admiral", None, &parents);

        assert_eq!(candidates, vec!["admiral", "cars", "vehicle"]);
    }

    #[test]
    fn explicit_txd_stays_first_and_fallbacks_are_deduplicated() {
        let mut parents = HashMap::new();
        parents.insert("custom".to_string(), vec!["vehicle".to_string()]);

        let candidates = preview_txd_candidates("admiral", Some("custom"), &parents);

        assert_eq!(candidates, vec!["custom", "admiral", "vehicle"]);
    }
}

#[cfg(test)]
mod hierarchy_tests {
    use super::{scene_hierarchy_order, SceneObjectSpec};
    fn spec(id: &str, parent: Option<&str>) -> SceneObjectSpec {
        SceneObjectSpec { id: id.into(), gta_root: String::new(), model: String::new(), txd_name: None, position: [0.0; 3], rotation_deg: [0.0; 3], scale: 1.0, parent_id: parent.map(str::to_string), visible: true, world_geometry: false }
    }
    #[test] fn parent_is_ordered_before_child() {
        let v = vec![spec("child", Some("parent")), spec("parent", None)];
        assert_eq!(scene_hierarchy_order(&v).expect("valid graph"), vec![1, 0]);
    }
    #[test] fn nested_hierarchy_is_ordered() {
        let v = vec![spec("leaf", Some("child")), spec("root", None), spec("child", Some("root"))];
        let o = scene_hierarchy_order(&v).expect("valid graph");
        let p = |id: &str| o.iter().position(|i| v[*i].id == id).expect("node");
        assert!(p("root") < p("child") && p("child") < p("leaf"));
    }
    #[test] fn missing_parent_is_rejected() { assert!(scene_hierarchy_order(&[spec("a", Some("missing"))]).is_err()); }
    #[test] fn self_parent_is_rejected() { assert!(scene_hierarchy_order(&[spec("a", Some("a"))]).is_err()); }
    #[test] fn cycle_is_rejected() { assert!(scene_hierarchy_order(&[spec("a", Some("b")), spec("b", Some("a"))]).is_err()); }
    #[test] fn duplicate_ids_are_rejected() { assert!(scene_hierarchy_order(&[spec("a", None), spec("a", None)]).is_err()); }
}


#[cfg(test)]
mod world_geometry_tests {
    use super::convert_dff_vertices_world;

    #[test]
    fn world_geometry_keeps_native_scale_and_model_origin() {
        let positions = [
            100.0, 200.0, 300.0,
            101.0, 200.0, 300.0,
            100.0, 201.0, 300.0,
        ];
        let vertices = convert_dff_vertices_world(&positions, &[], 3);

        assert_eq!(vertices.len(), 3);
        assert_eq!(vertices[0].position, [100.0, -300.0, 200.0]);
        assert_eq!(vertices[1].position, [101.0, -300.0, 200.0]);
        assert_eq!(vertices[2].position, [100.0, -300.0, 201.0]);
    }
}
