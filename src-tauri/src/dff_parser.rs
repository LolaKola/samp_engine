use crate::filesystem::{canonical_directory, resolve_directory_path, resolve_file_path};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

const MAX_IMG_ENTRIES: usize = 100_000;
const MAX_DFF_SIZE: u64 = 32 * 1024 * 1024;
const IMG_SECTOR_SIZE: u64 = 2048;

const ID_STRUCT: u32 = 0x01;
#[allow(dead_code)]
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

#[derive(Debug, Clone, Serialize)]
pub struct DffMesh {
    pub name: String,
    pub positions: Vec<f32>, // xyz xyz ...
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>, // uv uv ...
    pub indices: Vec<u32>,
}

/// Модель = геометрия + имена текстур из материалов (для поиска в TXD)
#[derive(Debug, Clone, Serialize)]
pub struct DffModel {
    pub mesh: DffMesh,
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

fn parse_geometry_body(data: &[u8]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>, Vec<u32>)> {
    let mut r = Reader::new(data);
    // Geometry struct often starts with flags, numTris, numVerts, numMorphTargets
    let flags = r.u32()?;
    let num_tris = r.u32()? as usize;
    let num_verts = r.u32()? as usize;
    let _num_morph = r.u32()?;

    if num_verts == 0 || num_verts > 200_000 || num_tris > 400_000 {
        return None;
    }

    let mut positions = Vec::with_capacity(num_verts * 3);
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    // Skip optional sphere / unknown depending on version — try heuristic
    // Many SA DFFs: after header come triangles (uint32 each: 2 idx + 2 idx + 2 idx + 2 flags) then colors then UV then verts

    // SA typical layout after struct header inside geometry:
    // - if not native: color (optional), UV, verts, then morph
    // We'll scan child chunks outside; here parse STRUCT payload carefully.

    // For RW 3.6 (SA): after 16-byte header in struct:
    // triangles: num_tris * 8 bytes (3xu16 indices + u16 flags)
    // if prelit: num_verts * 4
    // tex coords sets...

    let has_verts = true;

    // RW 3.6 (GTA SA) flags:
    // bit 0: normals present
    // bit 1: prelit colors present
    // bit 2: texturing (UVs)
    // bits 16-23: number of UV sets
    let has_normals = (flags & 0x01) != 0;
    let has_prelit = (flags & 0x08) != 0;
    let tex_sets = ((flags >> 16) & 0xFF) as usize;
    let has_tex = tex_sets > 0 || (flags & 0x04) != 0;

    // triangles
    for _ in 0..num_tris {
        let a = r.u16()? as u32;
        let b = r.u16()? as u32;
        let c = r.u16()? as u32;
        let _flags = r.u16()?;
        indices.push(a);
        indices.push(b);
        indices.push(c);
    }

    if has_prelit {
        r.skip(num_verts * 4);
    }

    if has_tex || tex_sets > 0 {
        let sets = if tex_sets > 0 { tex_sets } else { 1 };
        for s in 0..sets {
            for _ in 0..num_verts {
                let u = r.f32()?;
                let v = r.f32()?;
                if s == 0 {
                    uvs.push(u);
                    uvs.push(v);
                }
            }
        }
    }

    // vertices
    if has_verts {
        for _ in 0..num_verts {
            positions.push(r.f32()?);
            positions.push(r.f32()?);
            positions.push(r.f32()?);
        }
    }

    // normals optional after verts
    if has_normals && r.remaining() >= num_verts * 12 {
        for _ in 0..num_verts {
            normals.push(r.f32()?);
            normals.push(r.f32()?);
            normals.push(r.f32()?);
        }
    }

    if positions.len() < 9 || indices.is_empty() {
        return None;
    }
    Some((positions, normals, uvs, indices))
}

fn walk(data: &[u8], depth: usize, out: &mut Vec<DffMesh>, name: &str) {
    if depth > 24 {
        return;
    }
    let mut r = Reader::new(data);
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _ver)) = r.chunk_header() else {
            break;
        };
        let payload_len = size as usize;
        if r.remaining() < payload_len {
            break;
        }
        let payload = &r.data[r.pos..r.pos + payload_len];
        r.pos += payload_len;

        match id {
            ID_CLUMP | ID_GEOMETRYLIST | ID_ATOMIC | ID_FRAMELIST | ID_MATLIST | ID_EXTENSION => {
                walk(payload, depth + 1, out, name);
            }
            ID_GEOMETRY => {
                // geometry contains STRUCT + material list + morph etc.
                let mut gr = Reader::new(payload);
                while gr.remaining() >= 12 {
                    let Some((cid, csize, _)) = gr.chunk_header() else {
                        break;
                    };
                    let plen = csize as usize;
                    if gr.remaining() < plen {
                        break;
                    }
                    let chunk = &gr.data[gr.pos..gr.pos + plen];
                    gr.pos += plen;
                    if cid == ID_STRUCT {
                        if let Some((pos, norm, uv, idx)) = parse_geometry_body(chunk) {
                            out.push(DffMesh {
                                name: name.to_string(),
                                positions: pos,
                                normals: norm,
                                uvs: uv,
                                indices: idx,
                            });
                        }
                    } else if cid == ID_EXTENSION || cid == ID_MATLIST {
                        walk(chunk, depth + 1, out, name);
                    }
                }
            }
            _ => {}
        }
        if start == r.pos {
            break;
        }
    }
}

/// Рекурсивно собираем имена текстур: чанк 0x06 (Texture) → Extension 0x03 → String 0x02
fn collect_texture_names(data: &[u8], out: &mut Vec<String>, depth: usize) {
    if depth > 24 {
        return;
    }
    let mut r = Reader::new(data);
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _ver)) = r.chunk_header() else {
            break;
        };
        let plen = size as usize;
        if r.remaining() < plen {
            break;
        }
        let payload = &r.data[r.pos..r.pos + plen];
        r.pos += plen;
        if id == ID_TEXTURE {
            // Texture STRUCT = 16 байт, затем Extension с именем
            let mut tr = Reader::new(payload);
            if tr.remaining() >= 16 {
                tr.skip(16);
            }
            collect_names_from_extension(&mut tr, out, depth + 1);
        } else if id == ID_MATLIST
            || id == ID_EXTENSION
            || id == ID_CLUMP
            || id == ID_GEOMETRYLIST
            || id == ID_ATOMIC
            || id == ID_GEOMETRY
        {
            collect_texture_names(payload, out, depth + 1);
        }
        if start == r.pos {
            break;
        }
    }
}

/// В Extension ищем чанки 0x02 (String) — это имена текстур/материалов
fn collect_names_from_extension(r: &mut Reader, out: &mut Vec<String>, depth: usize) {
    if depth > 16 {
        return;
    }
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _ver)) = r.chunk_header() else {
            break;
        };
        let plen = size as usize;
        if r.remaining() < plen {
            break;
        }
        let payload = &r.data[r.pos..r.pos + plen];
        r.pos += plen;
        if id == ID_STRING {
            // RW string: u32 len + bytes
            if payload.len() >= 4 {
                let len = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                if len > 0 && len < 64 && payload.len() >= 4 + len {
                    let s = String::from_utf8_lossy(&payload[4..4 + len])
                        .trim()
                        .to_string();
                    if !s.is_empty() {
                        out.push(s);
                    }
                }
            }
        } else if id == ID_EXTENSION {
            let mut sub = Reader::new(payload);
            collect_names_from_extension(&mut sub, out, depth + 1);
        }
        if start == r.pos {
            break;
        }
    }
}

pub fn parse_dff_model(data: &[u8], name: &str) -> Result<DffModel, String> {
    let mut meshes = vec![];
    walk(data, 0, &mut meshes, name);
    meshes.sort_by_key(|m| std::cmp::Reverse(m.indices.len()));
    let mesh = meshes
        .into_iter()
        .next()
        .ok_or_else(|| format!("No geometry in DFF: {name}"))?;
    let mut texture_names = vec![];
    collect_texture_names(data, &mut texture_names, 0);
    // дедупликация
    let mut seen = std::collections::HashSet::new();
    texture_names.retain(|t| seen.insert(t.to_lowercase()));
    Ok(DffModel {
        mesh,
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
        let size = u32::from_le_bytes(record[4..8].try_into().unwrap()) as u64;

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
pub fn load_dff_model(gta_root: &Path, model_name: &str) -> Result<DffModel, String> {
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

/// Старая сигнатура — только геометрия.
pub fn load_dff_mesh(gta_root: &Path, model_name: &str) -> Result<DffMesh, String> {
    Ok(load_dff_model(gta_root, model_name)?.mesh)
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
}
