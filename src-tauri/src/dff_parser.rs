use bincode::Options;
use crate::filesystem::{canonical_directory, resolve_directory_path, resolve_file_path};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

const MAX_IMG_ENTRIES: usize = 100_000;
const MAX_DFF_SIZE: u64 = 32 * 1024 * 1024;
const MAX_DFF_MATERIALS: usize = 4096;
const MAX_DFF_GEOMETRIES: usize = 4096;
const MAX_DFF_MORPH_TARGETS: usize = 8;
// Версия формата кеша меняется при изменении извлечения материалов/текстур.
const DFF_CACHE_SCHEMA_VERSION: u32 = 3;
const IMG_SECTOR_SIZE: u64 = 2048;

const ID_STRUCT: u32 = 0x01;
const ID_STRING: u32 = 0x02;
const ID_EXTENSION: u32 = 0x03;
#[allow(dead_code)]
const ID_CAMERA: u32 = 0x05;
#[allow(dead_code)]
const ID_TEXTURE: u32 = 0x06;
#[allow(dead_code)]
const ID_MATERIAL: u32 = 0x07;
const ID_MATLIST: u32 = 0x08;
const ID_ATOMIC: u32 = 0x14;
const ID_GEOMETRY: u32 = 0x0F;
const ID_CLUMP: u32 = 0x10;
#[allow(dead_code)]
const ID_LIGHT: u32 = 0x12;
const ID_FRAMELIST: u32 = 0x0E;
const ID_GEOMETRYLIST: u32 = 0x1A;
#[allow(dead_code)]
const ID_BINMESH: u32 = 0x50E;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DffMesh {
    pub name: String,
    pub positions: Vec<f32>, // xyz xyz ...
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>, // uv uv ...
    pub indices: Vec<u32>,

    pub triangle_materials: Vec<u16>,
    pub material_texture_names: Vec<Option<String>>,
}

/// Модель = все геометрии + имена текстур из материалов.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DffModel {
    pub meshes: Vec<DffMesh>,
    pub texture_names: Vec<String>,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    fn u32(&mut self) -> Option<u32> {
        if self.remaining() < 4 {
            return None;
        }
        let v = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().ok()?);
        self.pos += 4;
        Some(v)
    }
    fn u8(&mut self) -> Option<u8> {
        let value = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(value)
    }
    fn u16(&mut self) -> Option<u16> {
        if self.remaining() < 2 {
            return None;
        }
        let v = u16::from_le_bytes(self.data[self.pos..self.pos + 2].try_into().ok()?);
        self.pos += 2;
        Some(v)
    }
    fn f32(&mut self) -> Option<f32> {
        if self.remaining() < 4 {
            return None;
        }
        let v = f32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().ok()?);
        self.pos += 4;
        Some(v)
    }
    fn skip(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.data.len());
    }
    #[allow(dead_code)]
    fn slice(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.remaining() < n {
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn chunk_header(&mut self) -> Option<(u32, u32, u32)> {
        let id = self.u32()?;
        let size = self.u32()?;
        let version = self.u32()?;
        Some((id, size, version))
    }
}

fn parse_geometry_body(data: &[u8]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>, Vec<u32>, Vec<u16>)> {
    let mut r = Reader::new(data);

    // RenderWare Geometry STRUCT:
    // flags(u16), UV count(u8), native flags(u8),
    // triangle count, vertex count, morph target count.
    let flags = r.u16()?;
    let tex_coord_count = r.u8()? as usize;
    let _native_geometry_flags = r.u8()?;

    let num_tris = usize::try_from(r.u32()?).ok()?;
    let num_verts = usize::try_from(r.u32()?).ok()?;
    let num_morph_targets = usize::try_from(r.u32()?).ok()?;

    if num_verts == 0
        || num_verts > 200_000
        || num_tris == 0
        || num_tris > 400_000
        || num_morph_targets == 0
        || num_morph_targets > MAX_DFF_MORPH_TARGETS
        || tex_coord_count > 8
    {
        return None;
    }

    let mut positions = Vec::with_capacity(num_verts * 3);
    let mut normals = Vec::new();
    let mut uvs = Vec::new();

    let mut indices = Vec::with_capacity(num_tris * 3);
    let mut triangle_materials = Vec::with_capacity(num_tris);

    // RpGeometryFlag::PRELIT.
    if flags & 0x08 != 0 {
        r.slice(num_verts.checked_mul(4)?)?;
    }

    // RpGeometryFlag::TEXTURED | RpGeometryFlag::TEXTURED2.
    let has_textures = flags & (0x04 | 0x80) != 0;

    let uv_sets = if has_textures {
        tex_coord_count.max(1)
    } else {
        0
    };

    for set in 0..uv_sets {
        for _ in 0..num_verts {
            let u = r.f32()?;
            let v = r.f32()?;

            if set == 0 {
                uvs.push(u);
                uvs.push(v);
            }
        }
    }

    // RpTriangle:
    // vertex2, vertex1, material index, vertex3.
    for _ in 0..num_tris {
        let vertex2 = r.u16()? as u32;
        let vertex1 = r.u16()? as u32;
        let material_index = r.u16()?;
        let vertex3 = r.u16()? as u32;

        if vertex1 >= num_verts as u32 || vertex2 >= num_verts as u32 || vertex3 >= num_verts as u32
        {
            return None;
        }

        indices.extend_from_slice(&[vertex1, vertex2, vertex3]);

        triangle_materials.push(material_index);
    }

    // Морф-цели содержат bounding sphere,
    // флаги вершин и нормалей, затем соответствующие массивы.
    for morph_index in 0..num_morph_targets {
        r.slice(16)?;

        let has_vertices = r.u32()? != 0;
        let has_normals = r.u32()? != 0;

        if morph_index == 0 && !has_vertices {
            return None;
        }

        if has_vertices {
            for _ in 0..num_verts {
                let vertex = [r.f32()?, r.f32()?, r.f32()?];

                if !vertex.iter().all(|value| value.is_finite()) {
                    return None;
                }

                if morph_index == 0 {
                    positions.extend_from_slice(&vertex);
                }
            }
        }

        if has_normals {
            for _ in 0..num_verts {
                let normal = [r.f32()?, r.f32()?, r.f32()?];

                if !normal.iter().all(|value| value.is_finite()) {
                    return None;
                }

                if morph_index == 0 {
                    normals.extend_from_slice(&normal);
                }
            }
        }
    }

    if positions.len() != num_verts * 3
        || indices.is_empty()
        || triangle_materials.len() != num_tris
    {
        return None;
    }

    Some((positions, normals, uvs, indices, triangle_materials))
}

fn walk(data: &[u8], depth: usize, out: &mut Vec<DffMesh>, name: &str) -> bool {
    if depth > 24 {
        return false;
    }

    let mut r = Reader::new(data);

    while r.remaining() >= 12 {
        let Some((id, size, _version)) = r.chunk_header() else {
            break;
        };

        let Ok(payload_size) = usize::try_from(size) else {
            break;
        };

        let Some(payload) = r.slice(payload_size) else {
            break;
        };

        match id {
            ID_CLUMP | ID_GEOMETRYLIST | ID_ATOMIC | ID_FRAMELIST | ID_MATLIST | ID_EXTENSION => {
                if walk(payload, depth + 1, out, name) {
                    return true;
                }
            }

            ID_GEOMETRY => {
                let mut gr = Reader::new(payload);

                let mut geometry = None;
                let mut material_texture_names = Vec::new();

                while gr.remaining() >= 12 {
                    let Some((cid, csize, _)) = gr.chunk_header() else {
                        break;
                    };

                    let Ok(chunk_size) = usize::try_from(csize) else {
                        break;
                    };

                    let Some(chunk) = gr.slice(chunk_size) else {
                        break;
                    };

                    match cid {
                        ID_STRUCT => {
                            geometry = parse_geometry_body(chunk);
                        }

                        ID_MATLIST => {
                            material_texture_names = parse_material_list(chunk);
                        }

                        _ => {}
                    }
                }

                if let Some((pos, norm, uv, idx, triangle_materials)) = geometry {
                    // Не позволяем DFF бесконтрольно создавать GPU/CPU-объекты.
                    if out.len() >= MAX_DFF_GEOMETRIES {
                        return true;
                    }

                    out.push(DffMesh {
                        name: name.to_string(),
                        positions: pos,
                        normals: norm,
                        uvs: uv,
                        indices: idx,
                        triangle_materials,
                        material_texture_names,
                    });
                }
            }

            _ => {}
        }
    }

    false
}

/// Читает Material List и восстанавливает соответствие
/// между индексами материалов и именами diffuse-текстур.
///
/// Индекс -1 означает новый Material chunk.
/// Неотрицательный индекс ссылается на ранее добавленный материал.
fn parse_material_list(data: &[u8]) -> Vec<Option<String>> {
    let mut reader = Reader::new(data);

    let mut material_indices: Option<Vec<i32>> = None;
    let mut material_chunks: Vec<Option<String>> = Vec::new();

    while reader.remaining() >= 12 {
        let Some((id, size, _version)) = reader.chunk_header() else {
            break;
        };

        let Ok(payload_size) = usize::try_from(size) else {
            break;
        };

        let Some(payload) = reader.slice(payload_size) else {
            break;
        };

        match id {
            ID_STRUCT => {
                let mut structure = Reader::new(payload);

                let Some(count) = structure
                    .u32()
                    .and_then(|value| usize::try_from(value).ok())
                else {
                    return Vec::new();
                };

                if count > MAX_DFF_MATERIALS {
                    return Vec::new();
                }

                let mut indices = Vec::with_capacity(count);

                for _ in 0..count {
                    let Some(index) = structure.u32() else {
                        return Vec::new();
                    };

                    indices.push(index as i32);
                }

                material_indices = Some(indices);
            }

            ID_MATERIAL => {
                let mut names = Vec::new();

                collect_texture_names(payload, &mut names, 0);

                material_chunks.push(names.into_iter().next());
            }

            _ => {}
        }
    }

    let Some(indices) = material_indices else {
        return material_chunks;
    };

    let mut resolved = Vec::with_capacity(indices.len());
    let mut new_materials = material_chunks.into_iter();

    for index in indices {
        let texture_name = if index == -1 {
            new_materials.next().unwrap_or(None)
        } else if index >= 0 {
            resolved.get(index as usize).cloned().unwrap_or(None)
        } else {
            None
        };

        resolved.push(texture_name);
    }

    resolved
}

/// Извлекает имя текстуры из RenderWare Texture STRUCT.
/// Стандартный layout начинается с четырёхбайтового filter/addressing;
/// некоторые экспортёры добавляют ещё четыре байта platform metadata.
fn texture_name_from_struct(data: &[u8]) -> Option<String> {
    // Сначала проверяем стандартный layout, затем распространённый variant
    // с дополнительным DWORD перед фиксированными строками name/mask.
    for offset in [4usize, 8usize] {
        let Some(name_bytes) = data.get(offset..offset.saturating_add(32)) else {
            continue;
        };
        let name_end = name_bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(name_bytes.len());
        let candidate = &name_bytes[..name_end];
        if candidate.is_empty()
            || !candidate.iter().all(|byte| byte.is_ascii_graphic() || *byte == b' ')
        {
            continue;
        }
        let name = String::from_utf8_lossy(candidate).trim().to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }

    None
}

/// Читает строку RenderWare ID_STRING.
/// GTA SA хранит имя текстуры непосредственно в payload, без DWORD длины;
/// для совместимости также принимаем length-prefixed вариант других экспортёров.
fn decode_texture_string(payload: &[u8]) -> Option<String> {
    let candidate = if payload.len() >= 5 {
        let declared = u32::from_le_bytes(payload.get(..4)?.try_into().ok()?) as usize;
        if declared > 0 && declared <= 63 && declared <= payload.len().saturating_sub(4) {
            &payload[4..4 + declared]
        } else {
            payload
        }
    } else {
        payload
    };

    let end = candidate.iter().position(|byte| *byte == 0).unwrap_or(candidate.len());
    let bytes = &candidate[..end];
    if bytes.is_empty()
        || bytes.len() > 63
        || !bytes.iter().all(|byte| byte.is_ascii_graphic())
    {
        return None;
    }

    let value = std::str::from_utf8(bytes).ok()?.trim();
    if value.is_empty() {
        return None;
    }
    Some(value.to_string())
}

/// Разбирает отдельный Texture chunk.
/// В GTA SA diffuse и mask — два отдельных ID_STRING; для материала
/// используем только первый, чтобы mask не подменял основную текстуру.
fn collect_texture_chunk(data: &[u8], out: &mut Vec<String>, depth: usize) {
    if depth > 24 {
        return;
    }

    let mut texture = Reader::new(data);
    let mut diffuse_name = None;
    let mut extension_names = Vec::new();

    while texture.remaining() >= 12 {
        let Some((child_id, child_size, _)) = texture.chunk_header() else {
            break;
        };
        let Ok(child_size) = usize::try_from(child_size) else {
            break;
        };
        let Some(child_payload) = texture.slice(child_size) else {
            break;
        };

        match child_id {
            ID_STRING => {
                if diffuse_name.is_none() {
                    diffuse_name = decode_texture_string(child_payload);
                }
            }
            ID_STRUCT => {
                // Старый fallback для экспортёров, записывающих имя в STRUCT.
                if diffuse_name.is_none() {
                    diffuse_name = texture_name_from_struct(child_payload);
                }
            }
            ID_EXTENSION => {
                let mut extension = Reader::new(child_payload);
                collect_names_from_extension(&mut extension, &mut extension_names, depth + 1);
            }
            _ => {}
        }
    }

    if let Some(name) = diffuse_name.or_else(|| extension_names.into_iter().next()) {
        out.push(name);
    }
}

/// Собирает diffuse texture names из RenderWare Material → Texture.
/// Имя находится в Texture STRUCT; поддерживаем и нестандартное вложение
/// Texture chunk в Extension, встречающееся у отдельных экспортёров.
fn collect_texture_names(data: &[u8], out: &mut Vec<String>, depth: usize) {
    if depth > 24 {
        return;
    }

    let mut reader = Reader::new(data);
    while reader.remaining() >= 12 {
        let start = reader.pos;
        let Some((id, size, _version)) = reader.chunk_header() else {
            break;
        };
        let Ok(payload_size) = usize::try_from(size) else {
            break;
        };
        let Some(payload) = reader.slice(payload_size) else {
            break;
        };

        if id == ID_TEXTURE {
            collect_texture_chunk(payload, out, depth + 1);
        } else if id == ID_MATLIST
            || id == ID_MATERIAL
            || id == ID_EXTENSION
            || id == ID_CLUMP
            || id == ID_GEOMETRYLIST
            || id == ID_ATOMIC
            || id == ID_GEOMETRY
        {
            collect_texture_names(payload, out, depth + 1);
        }

        if start == reader.pos {
            break;
        }
    }
}

/// Обходит Extension и сохраняет поддержку вложенных Texture chunks.
fn collect_names_from_extension(r: &mut Reader, out: &mut Vec<String>, depth: usize) {
    if depth > 16 {
        return;
    }
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _version)) = r.chunk_header() else {
            break;
        };
        let Ok(payload_size) = usize::try_from(size) else {
            break;
        };
        let Some(payload) = r.slice(payload_size) else {
            break;
        };

        if id == ID_STRING {
            if let Some(name) = decode_texture_string(payload) {
                out.push(name);
            }
        } else if id == ID_TEXTURE {
            collect_texture_chunk(payload, out, depth + 1);
        } else if id == ID_EXTENSION || id == ID_MATERIAL || id == ID_MATLIST {
            let mut nested = Reader::new(payload);
            collect_names_from_extension(&mut nested, out, depth + 1);
        }

        if start == r.pos {
            break;
        }
    }
}

pub fn parse_dff_model(data: &[u8], name: &str) -> Result<DffModel, String> {
    let mut meshes = Vec::new();

    if walk(data, 0, &mut meshes, name) {
        return Err(format!("DFF contains too many geometry chunks: {name}"));
    }

    if meshes.is_empty() {
        return Err(format!("No geometry in DFF: {name}"));
    }

    let mut texture_names = Vec::new();
    collect_texture_names(data, &mut texture_names, 0);

    // Дедупликация без изменения порядка.
    let mut seen = std::collections::HashSet::new();
    texture_names.retain(|texture| seen.insert(texture.to_lowercase()));

    Ok(DffModel {
        meshes,
        texture_names,
    })
}

/// Нормализует имя DFF и запрещает выход за пределы models.
fn normalize_dff_stem(model_name: &str) -> Result<String, String> {
    let name = model_name;
    let lower = name.to_ascii_lowercase();

    let stem = if lower.ends_with(".dff") {
        &name[..name.len() - 4]
    } else {
        name
    };

    let mut components = Path::new(stem).components();

    let is_single_component =
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();

    let reserved_name = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );

    let invalid = name != name.trim()
        || stem.is_empty()
        || stem.len() > 128
        || stem == "."
        || stem == ".."
        || stem.contains('/')
        || stem.contains('\\')
        || stem.contains(':')
        || stem.ends_with('.')
        || stem.ends_with(' ')
        || stem
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | '"' | '|' | '?' | '*'))
        || reserved_name
        || !is_single_component;

    if invalid {
        return Err(format!("Недопустимое имя DFF: {model_name}"));
    }

    Ok(stem.to_ascii_lowercase())
}

/// Публичная проверка имени для командной границы.
pub fn validate_dff_name(model_name: &str) -> Result<(), String> {
    normalize_dff_stem(model_name).map(|_| ())
}

/// Возвращает логический размер верхнего RenderWare DFF-чанка.
fn dff_chunk_length(data: &[u8]) -> Option<usize> {
    if data.len() < 12 {
        return None;
    }

    let id = u32::from_le_bytes(data[0..4].try_into().ok()?);
    if id != ID_CLUMP {
        return None;
    }

    let payload_size = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
    let total_size = 12usize.checked_add(payload_size)?;

    if total_size > data.len() || total_size as u64 > MAX_DFF_SIZE {
        return None;
    }

    Some(total_size)
}

/// Read DFF bytes from IMG by entry name (e.g. "aircon.dff").
pub fn extract_from_img(img_path: &Path, entry_name: &str) -> Result<Vec<u8>, String> {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};

    let stem = normalize_dff_stem(entry_name)?;
    let target_dff = format!("{stem}.dff");

    let metadata = std::fs::symlink_metadata(img_path)
        .map_err(|e| format!("Не удалось проверить IMG: {e}"))?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("IMG должен быть обычным файлом, символические ссылки запрещены".into());
    }

    let file_len = metadata.len();
    if file_len < 8 {
        return Err("Некорректный IMG: слишком маленький заголовок".into());
    }

    let mut file = File::open(img_path).map_err(|e| e.to_string())?;

    let mut header = [0u8; 8];
    file.read_exact(&mut header)
        .map_err(|e| format!("Не удалось прочитать заголовок IMG: {e}"))?;

    let is_ver2 = &header[0..4] == b"VER2";
    let is_ver3 = &header[0..4] == b"VER3";

    if !is_ver2 && !is_ver3 {
        return Err("Неподдерживаемый формат IMG: ожидался VER2 или VER3".into());
    }

    let entry_count = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;

    if entry_count > MAX_IMG_ENTRIES {
        return Err(format!("IMG содержит слишком много записей: {entry_count}"));
    }

    let directory_size = (entry_count as u64)
        .checked_mul(32)
        .ok_or_else(|| "Переполнение размера таблицы IMG".to_string())?;

    let directory_end = 8u64
        .checked_add(directory_size)
        .ok_or_else(|| "Переполнение границ таблицы IMG".to_string())?;

    if directory_end > file_len {
        return Err("Таблица записей IMG выходит за пределы файла".into());
    }

    let mut entry_found = false;

    for _ in 0..entry_count {
        let mut record = [0u8; 32];
        file.read_exact(&mut record)
            .map_err(|e| format!("Не удалось прочитать запись IMG: {e}"))?;

        let offset = u32::from_le_bytes(record[0..4].try_into().unwrap()) as u64;
        // GTA SA VER2: streaming size и archive size — два отдельных WORD в секторах.
        let streaming_size = u16::from_le_bytes(record[4..6].try_into().unwrap());
        let archive_size = u16::from_le_bytes(record[6..8].try_into().unwrap());
        let size = u64::from(if streaming_size != 0 { streaming_size } else { archive_size });

        let name_bytes = &record[8..32];
        let name_end = name_bytes.iter().position(|&b| b == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&name_bytes[..name_end]);

        if !name.eq_ignore_ascii_case(&target_dff) {
            continue;
        }

        entry_found = true;

        // Встречаются варианты IMG с размерами в секторах и байтах.
        let candidates = if is_ver2 {
            [
                (offset * IMG_SECTOR_SIZE, size * IMG_SECTOR_SIZE),
                (offset * IMG_SECTOR_SIZE, size),
                (offset, size),
            ]
        } else {
            [
                (offset, size),
                (offset * IMG_SECTOR_SIZE, size * IMG_SECTOR_SIZE),
                (offset * IMG_SECTOR_SIZE, size),
            ]
        };

        for (byte_offset, byte_size) in candidates {
            if byte_size == 0 || byte_size > MAX_DFF_SIZE {
                continue;
            }

            let Some(byte_end) = byte_offset.checked_add(byte_size) else {
                continue;
            };

            if byte_end > file_len {
                continue;
            }

            let Ok(buffer_size) = usize::try_from(byte_size) else {
                continue;
            };

            if file.seek(SeekFrom::Start(byte_offset)).is_err() {
                continue;
            }

            let mut buffer = vec![0u8; buffer_size];

            if file.read_exact(&mut buffer).is_err() {
                continue;
            }

            if let Some(logical_size) = dff_chunk_length(&buffer) {
                buffer.truncate(logical_size);
                return Ok(buffer);
            }
        }
    }

    if entry_found {
        Err(format!("Некорректные данные DFF в IMG: {entry_name}"))
    } else {
        Err(format!("Запись DFF не найдена в IMG: {entry_name}"))
    }
}

/// Безопасно читает обычный loose DFF-файл с ограничением размера.
fn read_loose_dff(path: &Path) -> Result<Vec<u8>, String> {
    let metadata =
        std::fs::symlink_metadata(path).map_err(|e| format!("Не удалось проверить DFF: {e}"))?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("DFF должен быть обычным файлом, символические ссылки запрещены".into());
    }

    if metadata.len() == 0 || metadata.len() > MAX_DFF_SIZE {
        return Err(format!("Недопустимый размер DFF: {} байт", metadata.len()));
    }

    std::fs::read(path).map_err(|e| format!("Не удалось прочитать DFF: {e}"))
}

/// Собирает IMG-файлы только из безопасной директории models.
fn collect_model_img_files(root: &Path, models: &Path) -> Vec<PathBuf> {
    let mut imgs = Vec::new();

    // Основные архивы GTA SA имеют приоритет.
    for name in ["gta3.img", "gta_int.img", "player.img"] {
        let relative = format!("models/{name}");

        if let Ok(path) = resolve_file_path(root, &relative, false) {
            if !imgs.contains(&path) {
                imgs.push(path);
            }
        }
    }

    let Ok(entries) = std::fs::read_dir(models) else {
        return imgs;
    };

    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }

        let path = entry.path();

        let is_img = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("img"));

        if !is_img {
            continue;
        }

        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };

        let Some(relative) = relative.to_str() else {
            continue;
        };

        if let Ok(safe_path) = resolve_file_path(root, relative, false) {
            if !imgs.contains(&safe_path) {
                imgs.push(safe_path);
            }
        }
    }

    imgs
}

/// Загрузка модели (геометрия + имена текстур) из loose-файла или IMG.
fn load_dff_model_uncached(gta_root: &Path, model_name: &str) -> Result<DffModel, String> {
    let root = canonical_directory(gta_root)?;
    let models = resolve_directory_path(&root, "models", false)?;

    let stem = normalize_dff_stem(model_name)?;
    let relative = format!("models/{stem}.dff");

    // 1. Проверяем loose-файл.
    let loose = resolve_file_path(&root, &relative, true)?;

    if loose.is_file() {
        let data = read_loose_dff(&loose)?;
        return parse_dff_model(&data, model_name);
    }

    // 2. Ищем модель в безопасно разрешённых IMG-архивах.
    let imgs = collect_model_img_files(&root, &models);
    let mut last_err = String::from("DFF не найден ни в одном IMG");

    for img in imgs {
        match extract_from_img(&img, &format!("{stem}.dff")) {
            Ok(data) => match parse_dff_model(&data, model_name) {
                Ok(model) => return Ok(model),
                Err(error) => last_err = error,
            },
            Err(error) => last_err = error,
        }
    }

    Err(last_err)
}


/// Загружает DFF через ограниченный CPU-кеш распарсенной геометрии.
pub fn load_dff_model(gta_root: &Path, model_name: &str) -> Result<DffModel, String> {
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<crate::asset_cache::WeightedLruCache<String, DffModel>>> = OnceLock::new();
    const CACHE_BUDGET: usize = 192 * 1024 * 1024;

    let root = canonical_directory(gta_root)?;
    let stem = normalize_dff_stem(model_name)?;
    let fingerprint = crate::asset_cache::model_sources_fingerprint(&root);
    let key = format!("dff-v{}:{}:{}:{}", DFF_CACHE_SCHEMA_VERSION, root.to_string_lossy().to_ascii_lowercase(), stem, fingerprint);
    // Сначала проверяем память, затем постоянный кеш проекта.
    let cache = CACHE.get_or_init(|| Mutex::new(crate::asset_cache::WeightedLruCache::new(CACHE_BUDGET)));

    if let Ok(mut guard) = cache.lock() {
        if let Some(model) = guard.get(&key) {
            return Ok(model);
        }
    }

    const DISK_BUDGET: u64 = 256 * 1024 * 1024;
    if let Some(bytes) = crate::asset_cache::read_disk_cache("meshs", &key, DISK_BUDGET) {
        use bincode::Options;
        if let Ok(model) = bincode::DefaultOptions::new()
            .with_limit(DISK_BUDGET)
            .deserialize::<DffModel>(&bytes)
        {
            let weight = model.meshes.iter().fold(0usize, |total, mesh| {
                total
                    .saturating_add(mesh.positions.len().saturating_mul(std::mem::size_of::<f32>()))
                    .saturating_add(mesh.normals.len().saturating_mul(std::mem::size_of::<f32>()))
                    .saturating_add(mesh.uvs.len().saturating_mul(std::mem::size_of::<f32>()))
                    .saturating_add(mesh.indices.len().saturating_mul(std::mem::size_of::<u32>()))
                    .saturating_add(mesh.triangle_materials.len().saturating_mul(std::mem::size_of::<u16>()))
                    .saturating_add(mesh.material_texture_names.iter().flatten().map(String::len).sum::<usize>())
            }).saturating_add(model.texture_names.iter().map(String::len).sum::<usize>());
            if let Ok(mut guard) = cache.lock() {
                guard.insert(key.clone(), model.clone(), weight);
            }
            return Ok(model);
        }
    }

    let model = load_dff_model_uncached(&root, &stem)?;
    let weight = model.meshes.iter().fold(0usize, |total, mesh| {
        total
            .saturating_add(mesh.positions.len().saturating_mul(std::mem::size_of::<f32>()))
            .saturating_add(mesh.normals.len().saturating_mul(std::mem::size_of::<f32>()))
            .saturating_add(mesh.uvs.len().saturating_mul(std::mem::size_of::<f32>()))
            .saturating_add(mesh.indices.len().saturating_mul(std::mem::size_of::<u32>()))
            .saturating_add(mesh.triangle_materials.len().saturating_mul(std::mem::size_of::<u16>()))
            .saturating_add(mesh.material_texture_names.iter().flatten().map(String::len).sum::<usize>())
    }).saturating_add(model.texture_names.iter().map(String::len).sum::<usize>());

    if let Ok(mut guard) = cache.lock() {
        guard.insert(key.clone(), model.clone(), weight);
    }

    // Бинарный кеш сохраняет уже разобранную геометрию между запусками редактора.
    if let Ok(bytes) = bincode::DefaultOptions::new()
        .with_limit(256 * 1024 * 1024)
        .serialize(&model)
    {
        crate::asset_cache::write_disk_cache("meshs", &key, &bytes, 256 * 1024 * 1024);
    }

    Ok(model)
}

/// Старая сигнатура: возвращает самую крупную геометрию модели.
pub fn load_dff_mesh(gta_root: &Path, model_name: &str) -> Result<DffMesh, String> {
    load_dff_model(gta_root, model_name)?
        .meshes
        .into_iter()
        .max_by_key(|mesh| mesh.indices.len())
        .ok_or_else(|| format!("No geometry in DFF: {model_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_dff_names() {
        assert!(validate_dff_name("aircon").is_ok());
        assert!(validate_dff_name("aircon.dff").is_ok());
        assert!(validate_dff_name("Aircon.DFF").is_ok());
        assert!(validate_dff_name("vehicle_test").is_ok());
    }

    #[test]
    fn rejects_unsafe_dff_names() {
        let invalid = [
            "",
            ".",
            "..",
            "../outside",
            "../../models/gta3",
            "folder/model",
            r"folder\model",
            r"C:\models\model",
            "model:stream",
            "model.",
            "model ",
            "CON",
            "NUL",
        ];

        for name in invalid {
            assert!(
                validate_dff_name(name).is_err(),
                "Имя должно быть отклонено: {name}"
            );
        }
    }

    #[test]
    fn rejects_invalid_entry_name_before_opening_img() {
        let result = extract_from_img(Path::new("missing.img"), "../outside.dff");

        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Недопустимое имя DFF"));
    }

    #[test]
    fn rejects_unsupported_img_header() {
        use std::io::Write;
        use std::time::{SystemTime, UNIX_EPOCH};

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        let path = std::env::temp_dir().join(format!(
            "samp_engine_invalid_img_{}_{}.img",
            std::process::id(),
            timestamp
        ));

        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(b"BAD!").unwrap();
        file.write_all(&0u32.to_le_bytes()).unwrap();
        drop(file);

        let result = extract_from_img(&path, "aircon.dff");

        std::fs::remove_file(&path).unwrap();

        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Неподдерживаемый формат IMG"));
    }

    fn make_rw_chunk(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut chunk = Vec::new();

        chunk.extend_from_slice(&id.to_le_bytes());
        chunk.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        chunk.extend_from_slice(&0x1803_FFFFu32.to_le_bytes());
        chunk.extend_from_slice(payload);

        chunk
    }

    fn make_rw_string(value: &str) -> Vec<u8> {
        let mut payload = Vec::new();

        payload.extend_from_slice(&(value.len() as u32).to_le_bytes());
        payload.extend_from_slice(value.as_bytes());

        make_rw_chunk(ID_STRING, &payload)
    }

    fn make_test_material(texture_name: &str) -> Vec<u8> {
        // Реальный Texture STRUCT: filterAddressing + 32-byte name + 32-byte mask.
        let mut texture_structure = Vec::with_capacity(68);
        texture_structure.extend_from_slice(&0u32.to_le_bytes());
        let mut texture_name_bytes = [0u8; 32];
        let name_bytes = texture_name.as_bytes();
        let copy_length = name_bytes.len().min(texture_name_bytes.len());
        texture_name_bytes[..copy_length].copy_from_slice(&name_bytes[..copy_length]);
        texture_structure.extend_from_slice(&texture_name_bytes);
        texture_structure.extend_from_slice(&[0u8; 32]);

        let texture_struct = make_rw_chunk(ID_STRUCT, &texture_structure);
        let texture = make_rw_chunk(ID_TEXTURE, &texture_struct);

        let material_structure = make_rw_chunk(ID_STRUCT, &[0; 4]);
        let mut material_payload = material_structure;
        material_payload.extend(texture);

        make_rw_chunk(ID_MATERIAL, &material_payload)
    }

    fn make_test_material_with_rw_strings(diffuse_name: &str, mask_name: &str) -> Vec<u8> {
        // Формат GTA SA: STRUCT с filter flags, затем raw ID_STRING для diffuse и mask.
        let texture_structure = make_rw_chunk(ID_STRUCT, &[0, 0, 0, 0]);
        let diffuse = make_rw_chunk(ID_STRING, diffuse_name.as_bytes());
        let mask = make_rw_chunk(ID_STRING, mask_name.as_bytes());
        let texture_extension = make_rw_chunk(ID_EXTENSION, &[]);
        let mut texture_payload = texture_structure;
        texture_payload.extend(diffuse);
        texture_payload.extend(mask);
        texture_payload.extend(texture_extension);
        let texture = make_rw_chunk(ID_TEXTURE, &texture_payload);

        let mut material_payload = make_rw_chunk(ID_STRUCT, &[0; 4]);
        material_payload.extend(texture);
        make_rw_chunk(ID_MATERIAL, &material_payload)
    }

    fn make_test_material_list(texture_name: &str) -> Vec<u8> {
        let mut structure = Vec::new();

        structure.extend_from_slice(&1u32.to_le_bytes());
        structure.extend_from_slice(&(-1i32).to_le_bytes());

        let mut payload = make_rw_chunk(ID_STRUCT, &structure);
        payload.extend(make_test_material(texture_name));

        make_rw_chunk(ID_MATLIST, &payload)
    }

    fn make_test_geometry(x_offset: f32, texture_name: &str) -> Vec<u8> {
        let mut structure = Vec::new();

        structure.extend_from_slice(&0x04u16.to_le_bytes());
        structure.push(1);
        structure.push(0);

        structure.extend_from_slice(&1u32.to_le_bytes()); // triangles
        structure.extend_from_slice(&3u32.to_le_bytes()); // vertices
        structure.extend_from_slice(&1u32.to_le_bytes()); // morph targets

        // UV coordinates.
        for value in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            structure.extend_from_slice(&value.to_le_bytes());
        }

        // vertex2, vertex1, material ID, vertex3.
        for value in [1u16, 0, 0, 2] {
            structure.extend_from_slice(&value.to_le_bytes());
        }

        // Bounding sphere.
        for value in [0.0f32, 0.0, 0.0, 1.0] {
            structure.extend_from_slice(&value.to_le_bytes());
        }

        structure.extend_from_slice(&1u32.to_le_bytes()); // Has vertices.
        structure.extend_from_slice(&0u32.to_le_bytes()); // No normals.

        for value in [
            x_offset,
            0.0,
            0.0,
            x_offset + 1.0,
            0.0,
            0.0,
            x_offset,
            1.0,
            0.0,
        ] {
            structure.extend_from_slice(&value.to_le_bytes());
        }

        let mut payload = make_rw_chunk(ID_STRUCT, &structure);
        payload.extend(make_test_material_list(texture_name));

        make_rw_chunk(ID_GEOMETRY, &payload)
    }

    #[test]
    fn parses_geometry_triangle_material_indices() {
        let mut data = Vec::new();

        // Geometry STRUCT header.
        data.extend_from_slice(&0x04u16.to_le_bytes());
        data.push(1); // UV sets
        data.push(0); // Native geometry flags

        data.extend_from_slice(&2u32.to_le_bytes()); // triangles
        data.extend_from_slice(&4u32.to_le_bytes()); // vertices
        data.extend_from_slice(&1u32.to_le_bytes()); // morph targets

        // Four UV coordinates.
        for value in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0] {
            data.extend_from_slice(&value.to_le_bytes());
        }

        // vertex2, vertex1, material ID, vertex3.
        for (v2, v1, material, v3) in [(1u16, 0u16, 0u16, 2u16), (2, 1, 1, 3)] {
            data.extend_from_slice(&v2.to_le_bytes());
            data.extend_from_slice(&v1.to_le_bytes());
            data.extend_from_slice(&material.to_le_bytes());
            data.extend_from_slice(&v3.to_le_bytes());
        }

        // Bounding sphere.
        for value in [0.0f32, 0.0, 0.0, 1.0] {
            data.extend_from_slice(&value.to_le_bytes());
        }

        data.extend_from_slice(&1u32.to_le_bytes()); // Has vertices.
        data.extend_from_slice(&0u32.to_le_bytes()); // No normals.

        for value in [
            0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }

        let parsed = parse_geometry_body(&data).unwrap();

        assert_eq!(parsed.3, vec![0, 1, 2, 1, 2, 3]);
        assert_eq!(parsed.4, vec![0, 1]);
        assert_eq!(parsed.0.len(), 12);
        assert_eq!(parsed.2.len(), 8);
    }

    #[test]
    fn reads_texture_name_from_extended_texture_struct_layout() {
        let mut structure = Vec::new();
        structure.extend_from_slice(&0u32.to_le_bytes());
        structure.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        let mut name = [0u8; 32];
        name[..4].copy_from_slice(b"body");
        structure.extend_from_slice(&name);
        structure.extend_from_slice(&[0u8; 32]);

        assert_eq!(texture_name_from_struct(&structure), Some("body".to_string()));
    }

    #[test]
    fn resolves_texture_nested_inside_material_extension() {
        let texture_structure = {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(&0u32.to_le_bytes());
            let mut name = [0u8; 32];
            name[..7].copy_from_slice(b"admiral");
            bytes.extend_from_slice(&name);
            bytes.extend_from_slice(&[0u8; 32]);
            make_rw_chunk(ID_STRUCT, &bytes)
        };
        let texture = make_rw_chunk(ID_TEXTURE, &texture_structure);
        let extension = make_rw_chunk(ID_EXTENSION, &texture);
        let mut material_payload = make_rw_chunk(ID_STRUCT, &[0; 4]);
        material_payload.extend(extension);
        let material = make_rw_chunk(ID_MATERIAL, &material_payload);

        let mut list_payload = make_rw_chunk(ID_STRUCT, &[1, 0, 0, 0, 255, 255, 255, 255]);
        list_payload.extend(material);
        let material_list = make_rw_chunk(ID_MATLIST, &list_payload);

        assert_eq!(
            parse_material_list(&material_list[12..]),
            vec![Some("admiral".to_string())]
        );
    }

    #[test]
    fn parses_gta_sa_texture_name_from_raw_id_string_and_ignores_mask() {
        // Material List STRUCT: количество материалов, затем индекс нового Material (-1).
        let mut material_indices = Vec::new();
        material_indices.extend_from_slice(&1u32.to_le_bytes());
        material_indices.extend_from_slice(&(-1i32).to_le_bytes());
        let mut payload = make_rw_chunk(ID_STRUCT, &material_indices);
        payload.extend(make_test_material_with_rw_strings("admiral92wheel64", "admiral92wheel64a"));
        let material_list = make_rw_chunk(ID_MATLIST, &payload);

        assert_eq!(
            parse_material_list(&material_list[12..]),
            vec![Some("admiral92wheel64".to_string())]
        );
    }

    #[test]
    fn parses_length_prefixed_and_raw_texture_strings() {
        let mut length_prefixed = Vec::new();
        length_prefixed.extend_from_slice(&4u32.to_le_bytes());
        length_prefixed.extend_from_slice(b"body");
        assert_eq!(decode_texture_string(&length_prefixed).as_deref(), Some("body"));
        assert_eq!(decode_texture_string(b"vehiclelights128\0").as_deref(), Some("vehiclelights128"));
        assert_eq!(decode_texture_string(b"\0"), None);
        assert_eq!(decode_texture_string(&[0xFF, 0xFE]), None);
    }

    #[test]
    fn resolves_referenced_materials_in_material_list() {
        let mut structure_data = Vec::new();

        structure_data.extend_from_slice(&3u32.to_le_bytes());

        for index in [-1i32, 0, -1] {
            structure_data.extend_from_slice(&index.to_le_bytes());
        }

        let mut material_list = make_rw_chunk(ID_STRUCT, &structure_data);

        material_list.extend(make_test_material("body"));
        material_list.extend(make_test_material("window"));

        let materials = parse_material_list(&material_list);

        assert_eq!(
            materials,
            vec![
                Some("body".to_string()),
                Some("body".to_string()),
                Some("window".to_string()),
            ]
        );
    }

    #[test]
    fn parses_all_geometry_chunks_in_dff_model() {
        let mut geometry_list = make_rw_chunk(ID_STRUCT, &2u32.to_le_bytes());

        geometry_list.extend(make_test_geometry(0.0, "body"));
        geometry_list.extend(make_test_geometry(10.0, "window"));

        let geometry_list = make_rw_chunk(ID_GEOMETRYLIST, &geometry_list);
        let data = make_rw_chunk(ID_CLUMP, &geometry_list);

        let model = parse_dff_model(&data, "multi_geometry").unwrap();

        assert_eq!(model.meshes.len(), 2);

        // Проверяем, что порядок Geometry chunks сохранён.
        assert_eq!(model.meshes[0].positions[0], 0.0);
        assert_eq!(model.meshes[1].positions[0], 10.0);

        // Материалы не смешиваются между геометриями.
        assert_eq!(
            model.meshes[0].material_texture_names,
            vec![Some("body".to_string())]
        );

        assert_eq!(
            model.meshes[1].material_texture_names,
            vec![Some("window".to_string())]
        );

        // Общий список текстур содержит материалы обеих геометрий.
        assert_eq!(
            model.texture_names,
            vec!["body".to_string(), "window".to_string()]
        );
    }
}
