//! Сцена: объекты, загрузка DFF, задел под скелет/анимации.
use super::init::Gpu;
use super::mesh::{Mesh, Vertex};
use super::texture;
use super::texture::Texture;
use crate::dff_parser;
use crate::txd_parser;
use anyhow::Result;
use ash::vk;
use cgmath::{Matrix4, SquareMatrix, Vector3};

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

/// Объект сцены
pub struct SceneObject<'gpu> {
    pub meshes: Vec<Mesh<'gpu>>,
    pub _tex: Option<Texture<'gpu>>,
    pub set: vk::DescriptorSet,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scale: f32,

    #[allow(dead_code)]
    pub name: String,

    #[allow(dead_code)]
    pub skeleton: Option<Skeleton>,
}

impl SceneObject<'_> {
    pub fn world_matrix(&self) -> Matrix4<f32> {
        Matrix4::from_translation(Vector3::new(self.pos[0], self.pos[1], self.pos[2] + 1.0))
            * Matrix4::from_angle_z(cgmath::Rad(self.rot[2]))
            * Matrix4::from_angle_y(cgmath::Rad(self.rot[1]))
            * Matrix4::from_angle_x(cgmath::Rad(self.rot[0]))
            * Matrix4::from_scale(self.scale)
    }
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

pub fn convert_dff_vertices(positions: &[f32], uvs: &[f32], nverts: usize) -> Vec<Vertex> {
    let Some((min, max)) = position_bounds(positions, nverts) else {
        return Vec::new();
    };

    convert_dff_vertices_with_bounds(positions, uvs, nverts, min, max)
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

/// Загружает первый подходящий TXD по заданному порядку.
fn load_preview_txd_rasters(
    root: &str,
    model: &str,
    preferred_txd: Option<&str>,
) -> Option<Vec<txd_parser::TxdRaster>> {
    for candidate in preview_txd_candidates(model, preferred_txd) {
        match txd_parser::load_txd_rasters(root, candidate) {
            Ok(rasters) if !rasters.is_empty() => {
                eprintln!("[scene] DFF {}: выбран TXD {}", model, candidate);

                return Some(rasters);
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

    None
}

pub fn load_dff_to_scene<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    pos: [f32; 3],
    cur_tex: &Texture<'gpu>,
    set: vk::DescriptorSet,
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    load_dff_to_scene_with_txd(gpu, root, model, None, pos, cur_tex, set, write_tex_set)
}

/// Загрузить DFF-модель из очереди и создать SceneObject
pub fn load_dff_to_scene_with_txd<'gpu>(
    gpu: &'gpu Gpu,
    root: &str,
    model: &str,
    txd_name: Option<&str>,
    pos: [f32; 3],
    cur_tex: &Texture<'gpu>,
    set: vk::DescriptorSet,
    write_tex_set: &dyn Fn(&Gpu, vk::DescriptorSet, &Texture<'gpu>),
) -> Result<SceneObject<'gpu>> {
    let dff = dff_parser::load_dff_model(std::path::Path::new(root), model)
        .map_err(|e| anyhow::anyhow!("{}", e))?;

    let (model_min, model_max) = model_bounds(&dff.meshes)
        .ok_or_else(|| anyhow::anyhow!("пустая или некорректная геометрия"))?;

    // Все Geometry chunks принадлежат одному SceneObject.
    // Для них используются общие границы модели.
    let mut gpu_meshes = Vec::with_capacity(dff.meshes.len());
    let mut total_vertices = 0usize;

    for (geometry_index, geometry) in dff.meshes.iter().enumerate() {
        let nverts = geometry.positions.len() / 3;

        if nverts == 0 || geometry.indices.is_empty() {
            anyhow::bail!("пустая геометрия #{geometry_index}");
        }

        let vertices = convert_dff_vertices_with_bounds(
            &geometry.positions,
            &geometry.uvs,
            nverts,
            model_min,
            model_max,
        );

        if vertices.len() != nverts {
            anyhow::bail!("некорректные позиции геометрии #{geometry_index}");
        }

        total_vertices = total_vertices.saturating_add(nverts);

        // При ошибке создания последующего Mesh предыдущие Mesh
        // автоматически освобождаются через Drop.
        gpu_meshes.push(Mesh::new(gpu, &vertices, &geometry.indices)?);
    }

    // Сначала используем TXD из IDE, затем fallback по имени модели.
    let mut tex: Option<Texture> = None;

    if let Some(rasters) = load_preview_txd_rasters(root, model, txd_name) {
        let want = dff.texture_names.first().cloned();

        let pick = want
            .as_ref()
            .and_then(|w| rasters.iter().find(|r| r.name.eq_ignore_ascii_case(w)))
            .or_else(|| rasters.iter().find(|r| r.width >= 16 && r.height >= 16))
            .or_else(|| rasters.first());

        if let Some(p) = pick {
            tex = texture::create_texture_rgba(gpu, p.width, p.height, &p.rgba).ok();

            eprintln!(
                "[scene] DFF {}: geometries={}, verts={}, tex={}",
                model,
                gpu_meshes.len(),
                total_vertices,
                p.name
            );
        }
    }

    if let Some(t) = &tex {
        write_tex_set(gpu, set, t);
    } else {
        write_tex_set(gpu, set, cur_tex);
    }

    Ok(SceneObject {
        meshes: gpu_meshes,
        _tex: tex,
        set,
        pos,
        rot: [0.0, 0.0, 0.0],
        scale: 1.0,
        name: model.to_string(),
        skeleton: None, // Этап 4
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
    use super::{SceneId, SceneStore};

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
