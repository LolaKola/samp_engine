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
    pub index_buffer: GpuBuffer<'gpu>,
    pub index_count: u32,
    pub descriptor_set: vk::DescriptorSet,
    /// CPU-копия индексов для точного ray-triangle picking.
    pub cpu_indices: Vec<u32>,
}

/// Geometry использует общий Vertex Buffer для всех своих материалов.
pub struct SceneGeometry<'gpu> {
    pub vertex_buffer: GpuBuffer<'gpu>,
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
    _textures: Vec<Texture<'gpu>>,

    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scale: f32,
    pub visible: bool,
    pub parent_id: Option<String>,
    pub world_transform: Matrix4<f32>,

    #[allow(dead_code)]
    pub name: String,

    #[allow(dead_code)]
    pub skeleton: Option<Skeleton>,
}

impl SceneObject<'_> {
    /// Локальная матрица объекта; порядок операций совместим с прежним Renderer.
    pub fn local_matrix(&self) -> Matrix4<f32> {
        Matrix4::from_translation(Vector3::new(self.pos[0], self.pos[1], self.pos[2] + 1.0))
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

/// Формирует порядок поиска TXD:
/// 1. Словарь из IDE.
/// 2. Словарь с именем модели, если он ещё не проверялся.
fn preview_txd_candidates<'a>(model: &'a str, preferred_txd: Option<&'a str>) -> Vec<&'a str> {
    let mut candidates = Vec::with_capacity(2);

    if let Some(name) = preferred_txd.filter(|name| !name.trim().is_empty()) {
        candidates.push(name);
    }

    if !candidates
        .iter()
        .any(|name| name.eq_ignore_ascii_case(model))
    {
        candidates.push(model);
    }

    candidates
}

#[derive(Debug, PartialEq, Eq)]
struct MaterialGroup {
    texture_name: Option<String>,
    indices: Vec<u32>,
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
) -> HashMap<String, txd_parser::TxdRaster> {
    let mut result = HashMap::new();

    if wanted_textures.is_empty() {
        return result;
    }

    for candidate in preview_txd_candidates(model, preferred_txd) {
        match txd_parser::load_txd_rasters(root, candidate) {
            Ok(rasters) if !rasters.is_empty() => {
                let before = result.len();

                for raster in rasters {
                    let key = raster.name.to_lowercase();

                    if !key.is_empty() {
                        result.entry(key).or_insert(raster);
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

    result
}

pub fn load_dff_to_scene<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    pos: [f32; 3],
    fallback_set: vk::DescriptorSet,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layout: vk::DescriptorSetLayout,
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
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    let dff = dff_parser::load_dff_model(std::path::Path::new(root), model)
        .map_err(|error| anyhow::anyhow!("{error}"))?;

    let (model_min, model_max) = model_bounds(&dff.meshes)
        .ok_or_else(|| anyhow::anyhow!("Пустая или некорректная геометрия"))?;

    let wanted_textures: HashSet<String> = dff
        .meshes
        .iter()
        .flat_map(|geometry| geometry.material_texture_names.iter().flatten())
        .map(|name| name.to_lowercase())
        .collect();

    let txd_rasters = load_preview_txd_rasters(root, model, txd_name, &wanted_textures);

    // Ресурсы объявлены до DescriptorSetCollection.
    // При ошибке DescriptorSet будут освобождены раньше текстур.
    let mut gpu_textures: Vec<Texture<'gpu>> = Vec::new();

    let mut gpu_geometries = Vec::with_capacity(dff.meshes.len());

    let mut texture_sets = HashMap::<String, vk::DescriptorSet>::new();

    let mut descriptor_sets = DescriptorSetCollection::new(&gpu.device, descriptor_pool);

    let mut total_vertices = 0usize;
    let mut total_submeshes = 0usize;

    for (geometry_index, geometry) in dff.meshes.iter().enumerate() {
        let vertex_count = geometry.positions.len() / 3;

        if vertex_count == 0 || geometry.indices.is_empty() {
            anyhow::bail!("Пустая геометрия #{geometry_index}");
        }

        let vertices = convert_dff_vertices_with_bounds(
            &geometry.positions,
            &geometry.uvs,
            vertex_count,
            model_min,
            model_max,
        );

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

        // Один Vertex Buffer на всю Geometry.
        let vertex_buffer = mesh::create_vertex_buffer(gpu, &vertices)?;

        let mut submeshes = Vec::with_capacity(groups.len());

        for group in groups {
            let descriptor_set = if let Some(texture_name) = group.texture_name {
                let key = texture_name.to_lowercase();

                if let Some(set) = texture_sets.get(&key) {
                    *set
                } else {
                    let resolved_set = if let Some(raster) = txd_rasters.get(&key) {
                        match texture::create_texture_rgba(
                            gpu,
                            raster.width,
                            raster.height,
                            &raster.rgba,
                        ) {
                            Ok(gpu_texture) => {
                                let set = descriptor_sets.allocate(descriptor_set_layout)?;

                                write_tex_set(gpu, set, &gpu_texture);

                                gpu_textures.push(gpu_texture);

                                eprintln!(
                                    "[scene] DFF {}: материал использует текстуру {}",
                                    model, raster.name
                                );

                                set
                            }

                            Err(error) => {
                                eprintln!(
                                    "[scene] Не удалось создать текстуру {} для {}: {}",
                                    texture_name, model, error
                                );

                                fallback_set
                            }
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

            let index_buffer = mesh::create_index_buffer(gpu, &group.indices)?;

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

        gpu_geometries.push(SceneGeometry {
            vertex_buffer,
            cpu_vertices,
            submeshes,
        });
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
        parent_id: None,
        // SpawnModel и AssetPreview тоже должны сразу иметь корректную root-матрицу.
        world_transform: Matrix4::from_translation(Vector3::new(pos[0], pos[1], pos[2] + 1.0)),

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
        preview_txd_candidates("vehicle", Some("vehicles")),
        vec!["vehicles", "vehicle"]
    );
}

#[test]
fn preview_does_not_duplicate_same_txd() {
    assert_eq!(
        preview_txd_candidates("vehicle", Some("Vehicle")),
        vec!["Vehicle"]
    );
}

#[test]
fn preview_falls_back_when_ide_txd_is_empty() {
    assert_eq!(
        preview_txd_candidates("vehicle", Some("  ")),
        vec!["vehicle"]
    );
}

#[cfg(test)]
mod hierarchy_tests {
    use super::{scene_hierarchy_order, SceneObjectSpec};
    fn spec(id: &str, parent: Option<&str>) -> SceneObjectSpec {
        SceneObjectSpec { id: id.into(), gta_root: String::new(), model: String::new(), txd_name: None, position: [0.0; 3], rotation_deg: [0.0; 3], scale: 1.0, parent_id: parent.map(str::to_string), visible: true }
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
