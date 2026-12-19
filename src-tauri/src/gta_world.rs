
// GTA San Andreas World Loader.
// Читает конфигурацию игры, IDE-описания и текстовые IPL-размещения.
// GPU-ресурсы здесь не создаются: модуль формирует проверенный CPU snapshot.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

const MAX_CONFIG_BYTES: u64 = 8 * 1024 * 1024;
const MAX_IDE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IPL_BYTES: u64 = 128 * 1024 * 1024;
const MAX_WORLD_INSTANCES: usize = 2_000_000;
const MAX_IDE_MODELS: usize = 200_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldLoadProgress {
    pub stage: String,
    pub message: String,
    pub completed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldConfig {
    pub root: String,
    pub config_files: Vec<String>,
    pub img_archives: Vec<String>,
    pub ide_files: Vec<String>,
    pub ipl_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldModelDefinition {
    pub model_id: i32,
    pub model_name: String,
    pub txd_name: String,
    pub category: String,
    pub draw_distance: f32,
    pub flags: u32,
    pub source_ide: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldInstance {
    pub instance_id: String,
    pub model_id: i32,
    pub model_name: String,
    pub interior: i32,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub lod_index: i32,
    pub lod_target_instance_id: Option<String>,
    pub source_ipl: String,
    pub source_line: usize,
    pub source_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldLoadStats {
    pub config_files: usize,
    pub img_archives: usize,
    pub ide_files: usize,
    pub model_definitions: usize,
    pub ipl_files: usize,
    pub instances: usize,
    pub unresolved_model_ids: usize,
    pub skipped_ipl_files: usize,
    pub resolved_lod_links: usize,
    pub unresolved_lod_links: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GtaWorldSnapshot {
    pub root: String,
    pub config: WorldConfig,
    pub models: Vec<WorldModelDefinition>,
    pub instances: Vec<WorldInstance>,
    pub stats: WorldLoadStats,
}

#[derive(Debug, Clone)]
struct ConfigReferences {
    config_files: Vec<PathBuf>,
    img_archives: Vec<PathBuf>,
    ide_files: Vec<PathBuf>,
    ipl_files: Vec<PathBuf>,
}

impl ConfigReferences {
    fn new() -> Self {
        Self {
            config_files: Vec::new(),
            img_archives: Vec::new(),
            ide_files: Vec::new(),
            ipl_files: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdeSection {
    Objects,
    TimedObjects,
    Cars,
    Peds,
    Other,
    None,
}

impl IdeSection {
    fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "objs" => Self::Objects,
            "tobj" => Self::TimedObjects,
            "cars" => Self::Cars,
            "peds" => Self::Peds,
            "hier" | "weap" | "anim" | "2dfx" | "txdp" => Self::Other,
            _ => Self::None,
        }
    }

    fn category(self) -> &'static str {
        match self {
            Self::Cars => "vehicle",
            Self::Peds => "ped",
            Self::Objects | Self::TimedObjects => "object",
            Self::Other | Self::None => "other",
        }
    }
}

fn clean_config_line(line: &str) -> &str {
    line.split('#')
        .next()
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn safe_relative_path(value: &str) -> Result<PathBuf, String> {
    let normalized = value.trim().replace('\\', "/");

    if normalized.is_empty() {
        return Err("Пустой относительный путь".into());
    }

    let path = Path::new(&normalized);

    if path.is_absolute() {
        return Err(format!("Абсолютный путь запрещён в конфигурации: {value}"));
    }

    let mut result = PathBuf::new();

    for component in path.components() {
        match component {
            Component::Normal(part) => result.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Выход за пределы GTA Root запрещён: {value}"));
            }
        }
    }

    if result.as_os_str().is_empty() {
        return Err(format!("Некорректный путь: {value}"));
    }

    Ok(result)
}

fn resolve_existing_file(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative_path = safe_relative_path(relative)?;
    let candidate = root.join(relative_path);

    let metadata = fs::symlink_metadata(&candidate)
        .map_err(|error| format!("Не найден файл {}: {error}", candidate.display()))?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!(
            "Ожидался обычный файл без symlink: {}",
            candidate.display()
        ));
    }

    let canonical = candidate
        .canonicalize()
        .map_err(|error| format!("Не удалось разрешить путь {}: {error}", candidate.display()))?;

    if !canonical.starts_with(root) {
        return Err(format!(
            "Файл выходит за пределы GTA Root: {}",
            candidate.display()
        ));
    }

    Ok(canonical)
}

fn resolve_config_reference(
    root: &Path,
    config_directory: &Path,
    value: &str,
) -> Result<PathBuf, String> {
    let relative = safe_relative_path(value)?;

    let candidates = [
        config_directory.join(&relative),
        root.join(&relative),
    ];

    for candidate in candidates {
        let Ok(metadata) = fs::symlink_metadata(&candidate) else {
            continue;
        };

        if metadata.file_type().is_symlink() || !metadata.is_file() {
            continue;
        }

        let Ok(canonical) = candidate.canonicalize() else {
            continue;
        };

        if canonical.starts_with(root) {
            return Ok(canonical);
        }
    }

    Err(format!("Не найден ресурс конфигурации GTA: {value}"))
}

fn push_unique_path(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

fn read_limited_text(path: &Path, max_bytes: u64) -> Result<String, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Не удалось проверить {}: {error}", path.display()))?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!("Ожидался обычный файл: {}", path.display()));
    }

    if metadata.len() > max_bytes {
        return Err(format!(
            "Файл {} превышает допустимый размер: {} байт",
            path.display(),
            metadata.len()
        ));
    }

    fs::read_to_string(path)
        .map_err(|error| format!("Не удалось прочитать {}: {error}", path.display()))
}

fn config_candidates(root: &Path) -> Vec<PathBuf> {
    let candidates = [
        root.join("data").join("default.dat"),
        root.join("data").join("gta.dat"),
        root.join("default.dat"),
        root.join("gta.dat"),
    ];

    let mut result = Vec::new();

    for candidate in candidates {
        if let Ok(canonical) = candidate.canonicalize() {
            if canonical.starts_with(root)
                && canonical.is_file()
                && !result.contains(&canonical)
            {
                result.push(canonical);
            }
        }
    }

    result
}

fn parse_config_file(
    root: &Path,
    config_path: &Path,
    references: &mut ConfigReferences,
) -> Result<(), String> {
    let text = read_limited_text(config_path, MAX_CONFIG_BYTES)?;
    let config_directory = config_path.parent().unwrap_or(root);

    push_unique_path(&mut references.config_files, config_path.to_path_buf());

    for (line_index, raw_line) in text.lines().enumerate() {
        let line = clean_config_line(raw_line);

        if line.is_empty() {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(command) = parts.next() else {
            continue;
        };
        let Some(value) = parts.next() else {
            continue;
        };

        let command = command.to_ascii_uppercase();

        let target = match command.as_str() {
            "IMG" | "CDIMAGE" => Some("img"),
            "IDE" => Some("ide"),
            "IPL" => Some("ipl"),
            _ => None,
        };

        let Some(target) = target else {
            continue;
        };

        let resolved = resolve_config_reference(root, config_directory, value)
            .map_err(|error| {
                format!(
                    "{}:{}: {}",
                    config_path.display(),
                    line_index + 1,
                    error
                )
            })?;

        match target {
            "img" => push_unique_path(&mut references.img_archives, resolved),
            "ide" => push_unique_path(&mut references.ide_files, resolved),
            "ipl" => push_unique_path(&mut references.ipl_files, resolved),
            _ => {}
        }
    }

    Ok(())
}

fn parse_ide_text(
    path: &Path,
    text: &str,
    definitions: &mut HashMap<i32, WorldModelDefinition>,
) -> Result<(), String> {
    let mut section = IdeSection::None;

    for (line_index, raw_line) in text.lines().enumerate() {
        let line = clean_config_line(raw_line);
        if line.is_empty() {
            continue;
        }

        let lower = line.to_ascii_lowercase();
        if lower == "end" {
            section = IdeSection::None;
            continue;
        }

        let detected = IdeSection::from_name(&lower);
        if detected != IdeSection::None {
            section = detected;
            continue;
        }
        if section == IdeSection::None || section == IdeSection::Other {
            continue;
        }

        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        if fields.len() < 3 {
            continue;
        }

        let Ok(model_id) = fields[0].parse::<i32>() else {
            continue;
        };
        if model_id < 0 {
            continue;
        }

        let model_name = fields[1].trim_matches('"').to_string();
        let txd_name = fields[2].trim_matches('"').to_string();
        if model_name.is_empty() || txd_name.is_empty() {
            continue;
        }

        let draw_distance = fields
            .get(3)
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(200.0);
        let flags = fields
            .get(4)
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);

        definitions.insert(
            model_id,
            WorldModelDefinition {
                model_id,
                model_name,
                txd_name,
                category: section.category().to_string(),
                draw_distance,
                flags,
                source_ide: path_to_string(path),
            },
        );

        if definitions.len() > MAX_IDE_MODELS {
            return Err(format!(
                "Превышен лимит IDE-моделей ({MAX_IDE_MODELS}) при чтении {}:{}",
                path.display(),
                line_index + 1
            ));
        }
    }

    Ok(())
}

fn parse_ide_file(
    path: &Path,
    definitions: &mut HashMap<i32, WorldModelDefinition>,
) -> Result<(), String> {
    let text = read_limited_text(path, MAX_IDE_BYTES)?;
    parse_ide_text(path, &text, definitions)
}

fn parse_float(value: &str, path: &Path, line: usize, field: &str) -> Result<f32, String> {
    let parsed = value.parse::<f32>().map_err(|error| {
        format!(
            "{}:{}: некорректное поле {}: {error}",
            path.display(),
            line,
            field
        )
    })?;

    if !parsed.is_finite() {
        return Err(format!(
            "{}:{}: поле {} содержит NaN или Infinity",
            path.display(),
            line,
            field
        ));
    }

    Ok(parsed)
}

fn parse_ipl_instance(
    fields: &[&str],
    path: &Path,
    line_number: usize,
    output_index: usize,
    source_index: usize,
) -> Result<WorldInstance, String> {
    if fields.len() < 11 {
        return Err(format!(
            "{}:{}: IPL inst ожидает минимум 11 полей, получено {}",
            path.display(),
            line_number,
            fields.len()
        ));
    }

    let model_id = fields[0].parse::<i32>().map_err(|error| {
        format!(
            "{}:{}: некорректный model ID: {error}",
            path.display(),
            line_number
        )
    })?;

    if model_id < 0 {
        return Err(format!(
            "{}:{}: отрицательный model ID",
            path.display(),
            line_number
        ));
    }

    let model_name = fields[1].trim_matches('"').to_string();

    let interior = fields[2].parse::<i32>().map_err(|error| {
        format!(
            "{}:{}: некорректный interior ID: {error}",
            path.display(),
            line_number
        )
    })?;

    // GTA SA world coordinates: X, Y, Z.
    // Не меняем оси и не нормализуем мировые координаты.
    let position = [
        parse_float(fields[3], path, line_number, "position.x")?,
        parse_float(fields[4], path, line_number, "position.y")?,
        parse_float(fields[5], path, line_number, "position.z")?,
    ];

    // IPL quaternion хранится как rotationX, rotationY, rotationZ, rotationW.
    let rotation = [
        parse_float(fields[6], path, line_number, "rotation.x")?,
        parse_float(fields[7], path, line_number, "rotation.y")?,
        parse_float(fields[8], path, line_number, "rotation.z")?,
        parse_float(fields[9], path, line_number, "rotation.w")?,
    ];

    let quaternion_length = rotation
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();

    if !quaternion_length.is_finite() || quaternion_length < 1.0e-6 {
        return Err(format!(
            "{}:{}: нулевой или некорректный IPL quaternion",
            path.display(),
            line_number
        ));
    }

    let normalized_rotation = [
        rotation[0] / quaternion_length,
        rotation[1] / quaternion_length,
        rotation[2] / quaternion_length,
        rotation[3] / quaternion_length,
    ];

    let lod_index = fields[10].parse::<i32>().map_err(|error| {
        format!(
            "{}:{}: некорректный LOD index: {error}",
            path.display(),
            line_number
        )
    })?;

    Ok(WorldInstance {
        instance_id: format!(
            "{}:{}:{}",
            path.file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("map"),
            line_number,
            output_index
        ),
        model_id,
        model_name,
        interior,
        position,
        rotation: normalized_rotation,
        lod_index,
        lod_target_instance_id: None,
        source_ipl: path_to_string(path),
        source_line: line_number,
        source_index,
    })
}

// Заголовок binary IPL: сигнатура, шесть счётчиков и смещение INST.
// Запись INST занимает 40 байт: 7 x f32 + 3 x i32 (little-endian).
const BINARY_IPL_HEADER_SIZE: usize = 0x4C;
const BINARY_IPL_INSTANCE_SIZE: usize = 40;
const MAX_BINARY_IPL_INSTANCES: usize = 2_000_000;

fn read_i32_le(bytes: &[u8], offset: usize, context: &str) -> Result<i32, String> {
    let end = offset.checked_add(4).ok_or_else(|| format!("{context}: переполнение offset"))?;
    let raw: [u8; 4] = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{context}: заголовок/запись обрезаны на offset {offset}"))?
        .try_into()
        .map_err(|_| format!("{context}: невозможно прочитать i32"))?;
    Ok(i32::from_le_bytes(raw))
}

fn read_f32_le(bytes: &[u8], offset: usize, context: &str) -> Result<f32, String> {
    let end = offset.checked_add(4).ok_or_else(|| format!("{context}: переполнение offset"))?;
    let raw: [u8; 4] = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{context}: запись INST обрезана на offset {offset}"))?
        .try_into()
        .map_err(|_| format!("{context}: невозможно прочитать f32"))?;
    let value = f32::from_le_bytes(raw);
    if !value.is_finite() {
        return Err(format!("{context}: обнаружено NaN или Infinity"));
    }
    Ok(value)
}

fn normalize_ipl_quaternion(
    rotation: [f32; 4],
    context: &str,
) -> Result<[f32; 4], String> {
    let length = rotation.iter().map(|value| value * value).sum::<f32>().sqrt();
    if !length.is_finite() || length < 1.0e-6 {
        return Err(format!("{context}: нулевой или некорректный quaternion"));
    }
    Ok([
        rotation[0] / length,
        rotation[1] / length,
        rotation[2] / length,
        rotation[3] / length,
    ])
}

fn parse_binary_ipl(
    path: &Path,
    bytes: &[u8],
    output: &mut Vec<WorldInstance>,
) -> Result<(), String> {
    let context = path.display().to_string();

    if bytes.len() < BINARY_IPL_HEADER_SIZE {
        return Err(format!("{context}: binary IPL header короче {BINARY_IPL_HEADER_SIZE} байт"));
    }
    if bytes.get(0..4) != Some(&b"bnry"[..]) {
        return Err(format!("{context}: отсутствует сигнатура bnry"));
    }

    // В binary IPL счётчик INST находится сразу после сигнатуры,
    // смещение INST — в седьмом 32-битном поле заголовка.
    let instance_count = read_i32_le(bytes, 4, &context)?;
    let instances_offset = read_i32_le(bytes, 28, &context)?;

    if instance_count < 0 {
        return Err(format!("{context}: отрицательное количество INST"));
    }
    let instance_count = usize::try_from(instance_count)
        .map_err(|_| format!("{context}: некорректное количество INST"))?;
    if instance_count > MAX_BINARY_IPL_INSTANCES {
        return Err(format!(
            "{context}: количество INST {instance_count} превышает лимит {MAX_BINARY_IPL_INSTANCES}"
        ));
    }
    if output.len().saturating_add(instance_count) > MAX_WORLD_INSTANCES {
        return Err(format!("Превышен общий лимит мировых объектов ({MAX_WORLD_INSTANCES})"));
    }

    let instances_offset = usize::try_from(instances_offset)
        .map_err(|_| format!("{context}: отрицательное смещение INST"))?;
    if instances_offset < BINARY_IPL_HEADER_SIZE {
        return Err(format!("{context}: смещение INST указывает внутрь заголовка"));
    }

    let records_bytes = instance_count
        .checked_mul(BINARY_IPL_INSTANCE_SIZE)
        .ok_or_else(|| format!("{context}: переполнение размера INST"))?;
    let records_end = instances_offset
        .checked_add(records_bytes)
        .ok_or_else(|| format!("{context}: переполнение конца INST"))?;
    if records_end > bytes.len() {
        return Err(format!(
            "{context}: INST выходит за границы файла (offset={instances_offset}, count={instance_count}, file={})",
            bytes.len()
        ));
    }

    // Декодируем во временный буфер: при ошибке файл не оставит частично добавленные объекты.
    let mut decoded = Vec::with_capacity(instance_count);

    for record_index in 0..instance_count {
        let record_offset = instances_offset
            .checked_add(record_index * BINARY_IPL_INSTANCE_SIZE)
            .ok_or_else(|| format!("{context}: переполнение offset записи"))?;
        let record_context = format!("{context}:INST[{}]", record_index);

        let position = [
            read_f32_le(bytes, record_offset, &record_context)?,
            read_f32_le(bytes, record_offset + 4, &record_context)?,
            read_f32_le(bytes, record_offset + 8, &record_context)?,
        ];
        let raw_rotation = [
            read_f32_le(bytes, record_offset + 12, &record_context)?,
            read_f32_le(bytes, record_offset + 16, &record_context)?,
            read_f32_le(bytes, record_offset + 20, &record_context)?,
            read_f32_le(bytes, record_offset + 24, &record_context)?,
        ];
        let rotation = normalize_ipl_quaternion(raw_rotation, &record_context)?;
        let model_id = read_i32_le(bytes, record_offset + 28, &record_context)?;
        let interior = read_i32_le(bytes, record_offset + 32, &record_context)?;
        let lod_index = read_i32_le(bytes, record_offset + 36, &record_context)?;

        if model_id < 0 {
            return Err(format!("{record_context}: отрицательный model ID {model_id}"));
        }

        // Имя в binary IPL отсутствует: после чтения IDE оно будет восстановлено по model ID.
        decoded.push(WorldInstance {
            instance_id: format!(
                "{}:binary:{}",
                path.file_name().and_then(|value| value.to_str()).unwrap_or("map"),
                record_index
            ),
            model_id,
            model_name: "dummy".to_string(),
            interior,
            position,
            rotation,
            lod_index,
            lod_target_instance_id: None,
            source_ipl: path_to_string(path),
            source_line: record_index + 1,
            source_index: record_index,
        });
    }

    output.extend(decoded);
    Ok(())
}

fn parse_text_ipl_bytes(
    path: &Path,
    bytes: &[u8],
    output: &mut Vec<WorldInstance>,
) -> Result<(), String> {
    if bytes.len() as u64 > MAX_IPL_BYTES {
        return Err(format!(
            "IPL {} превышает лимит {} байт",
            path.display(),
            MAX_IPL_BYTES
        ));
    }

    // Binary IPL распознаётся по сигнатуре и разбирается без UTF-8 конвертации.
    if bytes.starts_with(b"bnry") {
        return parse_binary_ipl(path, bytes, output);
    }

    let text = std::str::from_utf8(bytes)
        .map_err(|error| format!("Некорректный UTF-8 IPL {}: {error}", path.display()))?;
    let mut in_instances = false;
    let mut source_instance_index = 0usize;

    for (line_index, raw_line) in text.lines().enumerate() {
        let line_number = line_index + 1;
        let line = clean_config_line(raw_line);
        if line.is_empty() {
            continue;
        }

        let lower = line.to_ascii_lowercase();
        if lower == "inst" {
            in_instances = true;
            continue;
        }
        if lower == "end" {
            in_instances = false;
            continue;
        }
        if !in_instances {
            continue;
        }
        if output.len() >= MAX_WORLD_INSTANCES {
            return Err(format!(
                "Превышен лимит мировых объектов ({MAX_WORLD_INSTANCES})"
            ));
        }

        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        let source_index = source_instance_index;
        source_instance_index = source_instance_index.saturating_add(1);
        match parse_ipl_instance(&fields, path, line_number, output.len(), source_index) {
            Ok(instance) => output.push(instance),
            Err(error) => {
                eprintln!("[gta-world] пропущена запись: {error}");
            }
        }
    }

    Ok(())
}

fn parse_text_ipl(
    path: &Path,
    output: &mut Vec<WorldInstance>,
) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Не удалось проверить IPL {}: {error}", path.display()))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!("IPL не является обычным файлом: {}", path.display()));
    }
    if metadata.len() > MAX_IPL_BYTES {
        return Err(format!(
            "IPL {} превышает лимит {} байт",
            path.display(),
            MAX_IPL_BYTES
        ));
    }

    let bytes = fs::read(path)
        .map_err(|error| format!("Не удалось прочитать IPL {}: {error}", path.display()))?;
    parse_text_ipl_bytes(path, &bytes, output)
}


// IMG V2 использует 2048-байтовые сектора и 32-байтовые directory entries.
// Читаем только IDE/IPL, не распаковывая DFF/TXD и не копируя архив целиком.
const IMG_SECTOR_SIZE: u64 = 2048;
const IMG_HEADER_SIZE: u64 = 8;
const IMG_ENTRY_SIZE: u64 = 32;
const MAX_IMG_DIRECTORY_ENTRIES: usize = 100_000;
const MAX_ARCHIVE_ENTRY_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone)]
struct ImgWorldEntry {
    name: String,
    offset_bytes: u64,
    size_bytes: u64,
}

fn read_img_world_directory(path: &Path) -> Result<Vec<ImgWorldEntry>, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Не удалось проверить IMG {}: {error}", path.display()))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!("IMG должен быть обычным файлом: {}", path.display()));
    }

    let mut file = File::open(path)
        .map_err(|error| format!("Не удалось открыть IMG {}: {error}", path.display()))?;
    let opened = file.metadata().map_err(|error| error.to_string())?;
    if opened.len() != metadata.len() {
        return Err(format!("IMG изменился во время открытия: {}", path.display()));
    }

    let mut header = [0u8; 8];
    file.read_exact(&mut header)
        .map_err(|error| format!("Не удалось прочитать IMG header {}: {error}", path.display()))?;
    if &header[0..4] != b"VER2" {
        return Err(format!(
            "Неподдерживаемый IMG {}: ожидается VER2",
            path.display()
        ));
    }

    let count = u32::from_le_bytes(
        header[4..8]
            .try_into()
            .map_err(|_| "Некорректный IMG entry count".to_string())?,
    ) as usize;
    if count > MAX_IMG_DIRECTORY_ENTRIES {
        return Err(format!("IMG {} содержит слишком много записей: {count}", path.display()));
    }

    let directory_bytes = (count as u64)
        .checked_mul(IMG_ENTRY_SIZE)
        .ok_or_else(|| "Переполнение размера IMG directory".to_string())?;
    let data_start = IMG_HEADER_SIZE
        .checked_add(directory_bytes)
        .ok_or_else(|| "Переполнение IMG directory end".to_string())?;
    if data_start > metadata.len() {
        return Err(format!("IMG directory выходит за границы: {}", path.display()));
    }

    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let mut record = [0u8; 32];
        file.read_exact(&mut record)
            .map_err(|error| format!("Повреждённая IMG directory {}: {error}", path.display()))?;

        let sector_offset = u32::from_le_bytes(record[0..4].try_into().map_err(|_| "IMG offset".to_string())?);
        // В GTA SA поле +4 — streaming size, +6 — archive size; оба выражены в секторах.
        let streaming_sectors = u16::from_le_bytes(record[4..6].try_into().map_err(|_| "IMG size".to_string())?);
        let archive_sectors = u16::from_le_bytes(record[6..8].try_into().map_err(|_| "IMG archive size".to_string())?);
        let sectors = if streaming_sectors != 0 {
            streaming_sectors
        } else {
            archive_sectors
        };
        if sectors == 0 {
            continue;
        }

        let name_bytes = &record[8..32];
        let name_end = name_bytes.iter().position(|byte| *byte == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&name_bytes[..name_end]).trim().to_string();
        if name.is_empty() {
            continue;
        }

        let offset_bytes = u64::from(sector_offset)
            .checked_mul(IMG_SECTOR_SIZE)
            .ok_or_else(|| format!("Переполнение IMG offset для {name}"))?;
        let size_bytes = u64::from(sectors)
            .checked_mul(IMG_SECTOR_SIZE)
            .ok_or_else(|| format!("Переполнение IMG size для {name}"))?;
        let end = offset_bytes
            .checked_add(size_bytes)
            .ok_or_else(|| format!("Переполнение IMG range для {name}"))?;

        if offset_bytes < data_start || end > metadata.len() || size_bytes > MAX_ARCHIVE_ENTRY_BYTES {
            return Err(format!(
                "Запись {} выходит за границы IMG {} (offset={}, size={})",
                name, path.display(), offset_bytes, size_bytes
            ));
        }

        entries.push(ImgWorldEntry {
            name,
            offset_bytes,
            size_bytes,
        });
    }

    Ok(entries)
}

fn read_img_world_entry(path: &Path, entry: &ImgWorldEntry) -> Result<Vec<u8>, String> {
    if entry.size_bytes == 0 || entry.size_bytes > MAX_ARCHIVE_ENTRY_BYTES {
        return Err(format!("Недопустимый размер IMG entry {}", entry.name));
    }

    let mut file = File::open(path)
        .map_err(|error| format!("Не удалось открыть IMG {}: {error}", path.display()))?;
    file.seek(SeekFrom::Start(entry.offset_bytes))
        .map_err(|error| format!("Не удалось перейти к {} в IMG: {error}", entry.name))?;

    let size = usize::try_from(entry.size_bytes)
        .map_err(|_| format!("Размер {} не помещается в память", entry.name))?;
    let mut bytes = vec![0u8; size];
    file.read_exact(&mut bytes)
        .map_err(|error| format!("Не удалось прочитать {} из IMG: {error}", entry.name))?;
    Ok(bytes)
}

fn discover_world_img_archives(root: &Path, references: &mut ConfigReferences) {
    // GTA SA загружает эти три архива даже без явных IMG строк в gta.dat.
    for relative in [
        "models/gta3.img",
        "models/gta_int.img",
        "models/player.img",
    ] {
        if let Ok(path) = resolve_config_reference(root, root, relative) {
            push_unique_path(&mut references.img_archives, path);
        }
    }
}

fn load_archived_world_definitions(
    archives: &[PathBuf],
    definitions: &mut HashMap<i32, WorldModelDefinition>,
) -> usize {
    let mut loaded = 0usize;
    for archive in archives {
        let entries = match read_img_world_directory(archive) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("[gta-world] IMG IDE index skipped: {error}");
                continue;
            }
        };

        for entry in entries.iter().filter(|entry| entry.name.to_ascii_lowercase().ends_with(".ide")) {
            let bytes = match read_img_world_entry(archive, entry) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("[gta-world] IDE entry skipped: {error}");
                    continue;
                }
            };
            let text = match std::str::from_utf8(&bytes) {
                Ok(text) => text.trim_end_matches('\0'),
                Err(error) => {
                    eprintln!("[gta-world] IDE {} is not UTF-8: {error}", entry.name);
                    continue;
                }
            };
            let source = PathBuf::from(format!("{}::{}", path_to_string(archive), entry.name));
            if let Err(error) = parse_ide_text(&source, text, definitions) {
                eprintln!("[gta-world] archived IDE skipped: {error}");
            } else {
                loaded = loaded.saturating_add(1);
            }
        }
    }
    loaded
}

fn load_archived_world_instances(
    archives: &[PathBuf],
    output: &mut Vec<WorldInstance>,
) -> (usize, usize) {
    let mut loaded = 0usize;
    let mut skipped = 0usize;

    for archive in archives {
        let entries = match read_img_world_directory(archive) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("[gta-world] IMG IPL index skipped: {error}");
                skipped = skipped.saturating_add(1);
                continue;
            }
        };

        for entry in entries.iter().filter(|entry| entry.name.to_ascii_lowercase().ends_with(".ipl")) {
            if output.len() >= MAX_WORLD_INSTANCES {
                eprintln!("[gta-world] reached global instance limit");
                return (loaded, skipped.saturating_add(1));
            }
            let bytes = match read_img_world_entry(archive, entry) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("[gta-world] IPL entry skipped: {error}");
                    skipped = skipped.saturating_add(1);
                    continue;
                }
            };
            let source = PathBuf::from(format!("{}::{}", path_to_string(archive), entry.name));
            match parse_text_ipl_bytes(&source, &bytes, output) {
                Ok(()) => loaded = loaded.saturating_add(1),
                Err(error) => {
                    eprintln!("[gta-world] archived IPL skipped: {error}");
                    skipped = skipped.saturating_add(1);
                }
            }
        }
    }

    (loaded, skipped)
}

/// Связывает LOD index с индексом экземпляра внутри того же IPL-файла.
fn resolve_lod_links(instances: &mut [WorldInstance]) -> (usize, usize) {
    let lookup = instances
        .iter()
        .map(|instance| {
            (
                (instance.source_ipl.clone(), instance.source_index),
                instance.instance_id.clone(),
            )
        })
        .collect::<HashMap<_, _>>();

    let mut resolved = 0usize;
    let mut unresolved = 0usize;

    for instance in instances.iter_mut() {
        if instance.lod_index < 0 {
            continue;
        }

        let target_index = match usize::try_from(instance.lod_index) {
            Ok(index) => index,
            Err(_) => {
                unresolved = unresolved.saturating_add(1);
                continue;
            }
        };

        let key = (instance.source_ipl.clone(), target_index);
        match lookup.get(&key) {
            Some(target_id) if target_id != &instance.instance_id => {
                instance.lod_target_instance_id = Some(target_id.clone());
                resolved = resolved.saturating_add(1);
            }
            _ => {
                unresolved = unresolved.saturating_add(1);
            }
        }
    }

    (resolved, unresolved)
}

fn canonical_root(root: &Path) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(root)
        .map_err(|error| format!("Не удалось проверить GTA Root: {error}"))?;

    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("GTA Root должен быть обычной директорией без symlink".into());
    }

    root.canonicalize()
        .map_err(|error| format!("Не удалось канонизировать GTA Root: {error}"))
}

pub fn load_world(root_path: &Path) -> Result<GtaWorldSnapshot, String> {
    let root = canonical_root(root_path)?;
    let config_paths = config_candidates(&root);
    if config_paths.is_empty() {
        return Err(
            "Не найдены data/default.dat или data/gta.dat. Проверьте путь к GTA San Andreas."
                .into(),
        );
    }

    let mut references = ConfigReferences::new();
    for config_path in &config_paths {
        parse_config_file(&root, config_path, &mut references)?;
    }

    // Добавляем стандартные игровые IMG и сохраняем порядок архивов из конфигурации.
    discover_world_img_archives(&root, &mut references);
    references.ide_files.sort();
    references.ide_files.dedup();
    references.ipl_files.sort();
    references.ipl_files.dedup();
    references.img_archives.sort();
    references.img_archives.dedup();

    let mut model_definitions = HashMap::<i32, WorldModelDefinition>::new();
    for ide_path in &references.ide_files {
        parse_ide_file(ide_path, &mut model_definitions)?;
    }
    let archived_ide_files =
        load_archived_world_definitions(&references.img_archives, &mut model_definitions);

    let mut instances = Vec::<WorldInstance>::new();
    let mut skipped_ipl_files = 0usize;

    // Текстовые IPL из data/maps имеют приоритет перед архивными размещениями.
    for ipl_path in &references.ipl_files {
        match parse_text_ipl(ipl_path, &mut instances) {
            Ok(()) => {}
            Err(error) => {
                skipped_ipl_files = skipped_ipl_files.saturating_add(1);
                eprintln!("[gta-world] IPL пропущен: {error}");
            }
        }
    }

    let (archived_ipl_files, archived_skipped) =
        load_archived_world_instances(&references.img_archives, &mut instances);
    skipped_ipl_files = skipped_ipl_files.saturating_add(archived_skipped);

    // LOD-ссылки разрешаются после чтения всех размещений каждого IPL.
    let (resolved_lod_links, unresolved_lod_links) = resolve_lod_links(&mut instances);

    // Сопоставляем model ID с IDE-описаниями, включая IDE из IMG.
    let mut unresolved_ids = HashSet::<i32>::new();
    for instance in &mut instances {
        if let Some(definition) = model_definitions.get(&instance.model_id) {
            instance.model_name = definition.model_name.clone();
        } else {
            unresolved_ids.insert(instance.model_id);
        }
    }

    let mut models = model_definitions.into_values().collect::<Vec<_>>();
    models.sort_by_key(|model| model.model_id);
    instances.sort_by(|left, right| {
        left.source_ipl
            .cmp(&right.source_ipl)
            .then(left.source_index.cmp(&right.source_index))
            .then(left.source_line.cmp(&right.source_line))
    });

    let config = WorldConfig {
        root: path_to_string(&root),
        config_files: references.config_files.iter().map(|path| path_to_string(path)).collect(),
        img_archives: references.img_archives.iter().map(|path| path_to_string(path)).collect(),
        ide_files: references.ide_files.iter().map(|path| path_to_string(path)).collect(),
        ipl_files: references.ipl_files.iter().map(|path| path_to_string(path)).collect(),
    };

    let stats = WorldLoadStats {
        config_files: config.config_files.len(),
        img_archives: config.img_archives.len(),
        ide_files: config.ide_files.len().saturating_add(archived_ide_files),
        model_definitions: models.len(),
        ipl_files: config.ipl_files.len().saturating_add(archived_ipl_files),
        instances: instances.len(),
        unresolved_model_ids: unresolved_ids.len(),
        skipped_ipl_files,
        resolved_lod_links,
        unresolved_lod_links,
    };

    eprintln!(
        "[gta-world] loaded: archives={}, archived_ide={}, archived_ipl={}, models={}, instances={}, unresolved={}",
        stats.img_archives,
        archived_ide_files,
        archived_ipl_files,
        stats.model_definitions,
        stats.instances,
        stats.unresolved_model_ids
    );

    Ok(GtaWorldSnapshot {
        root: path_to_string(&root),
        config,
        models,
        instances,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Result<Self, String> {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|error| error.to_string())?
                .as_nanos();

            let path = std::env::temp_dir().join(format!(
                "samp-engine-world-test-{}-{nonce}",
                std::process::id()
            ));

            fs::create_dir_all(path.join("data")) 
                .map_err(|error| error.to_string())?;

            Ok(Self(path))
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_img_v2_directory_and_extracts_entry_without_unpacking_archive() {
        let directory = TestDirectory::new().expect("Тестовая директория создаётся");
        let archive_path = directory.0.join("models.img");

        // Один сектор directory занимает 2048 байт; полезные данные лежат в секторе 1.
        let mut archive = vec![0u8; 4096];
        archive[0..4].copy_from_slice(b"VER2");
        archive[4..8].copy_from_slice(&1u32.to_le_bytes());
        archive[8..12].copy_from_slice(&1u32.to_le_bytes());
        archive[12..14].copy_from_slice(&1u16.to_le_bytes());
        archive[14..16].copy_from_slice(&0u16.to_le_bytes());
        archive[16..24].copy_from_slice(b"test.ipl");
        archive[2048..2059].copy_from_slice(b"inst\nend\n\0\0");

        fs::write(&archive_path, archive).expect("IMG fixture создаётся");

        let entries = read_img_world_directory(&archive_path).expect("IMG directory разбирается");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "test.ipl");
        assert_eq!(entries[0].offset_bytes, 2048);
        assert_eq!(entries[0].size_bytes, 2048);

        let payload = read_img_world_entry(&archive_path, &entries[0])
            .expect("Запись извлекается потоковым чтением");
        assert!(payload.starts_with(b"inst\nend\n"));
    }

    fn test_instance(
        id: &str,
        source_ipl: &str,
        source_index: usize,
        lod_index: i32,
    ) -> WorldInstance {
        WorldInstance {
            instance_id: id.to_string(),
            model_id: 1000,
            model_name: "test_model".to_string(),
            interior: 0,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            lod_index,
            lod_target_instance_id: None,
            source_ipl: source_ipl.to_string(),
            source_line: source_index + 1,
            source_index,
        }
    }

    #[test]
    fn resolves_lod_links_only_inside_the_same_ipl_file() {
        let mut instances = vec![
            test_instance("building", "city.ipl", 0, 1),
            test_instance("building_lod", "city.ipl", 1, -1),
            test_instance("other_ipl", "country.ipl", 1, -1),
            test_instance("broken_link", "country.ipl", 0, 9),
        ];

        let (resolved, unresolved) = resolve_lod_links(&mut instances);

        assert_eq!(resolved, 1);
        assert_eq!(unresolved, 1);
        assert_eq!(
            instances[0].lod_target_instance_id.as_deref(),
            Some("building_lod")
        );
        assert_eq!(instances[3].lod_target_instance_id, None);
    }

    #[test]
    fn rejects_parent_directory_traversal() {
        assert!(safe_relative_path("../outside.img").is_err());
        assert!(safe_relative_path("data/../../outside.img").is_err());
    }

    #[test]
    fn accepts_safe_relative_windows_path() {
        let path = safe_relative_path("DATA\\MAPS\\LA.IPL")
            .expect("Безопасный относительный путь должен приниматься");

        assert_eq!(path, PathBuf::from("DATA/MAPS/LA.IPL"));
    }

    #[test]
    fn parses_ide_object_definition() {
        let directory = TestDirectory::new().expect("Тестовая директория создаётся");
        let ide_path = directory.0.join("data").join("test.ide");

        fs::write(
            &ide_path,
            "objs\n1000, test_model, test_txd, 250.0, 0\nend\n",
        )
        .expect("IDE создаётся");

        let mut definitions = HashMap::new();
        parse_ide_file(&ide_path, &mut definitions).expect("IDE разбирается");

        let model = definitions.get(&1000).expect("Модель должна быть найдена");

        assert_eq!(model.model_name, "test_model");
        assert_eq!(model.txd_name, "test_txd");
        assert_eq!(model.draw_distance, 250.0);
    }

    #[test]
    fn parses_ipl_position_and_normalizes_quaternion() {
        let directory = TestDirectory::new().expect("Тестовая директория создаётся");
        let ipl_path = directory.0.join("data").join("test.ipl");

        fs::write(
            &ipl_path,
            "inst\n1000, test_model, 0, 10.0, 20.0, 30.0, 0.0, 0.0, 0.0, 2.0, -1\nend\n",
        )
        .expect("IPL создаётся");

        let mut instances = Vec::new();
        parse_text_ipl(&ipl_path, &mut instances).expect("IPL разбирается");

        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].position, [10.0, 20.0, 30.0]);
        assert_eq!(instances[0].rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(instances[0].lod_index, -1);
    }

    #[test]
    fn decodes_binary_ipl_instances_from_little_endian_records() {
        let directory = TestDirectory::new().expect("Тестовая директория создаётся");
        let ipl_path = directory.0.join("data").join("binary.ipl");

        // Формируем полный заголовок bnry (0x4C байт) и одну запись INST.
        let mut bytes = vec![0u8; 0x4C + 40];
        bytes[0..4].copy_from_slice(b"bnry");
        bytes[4..8].copy_from_slice(&1i32.to_le_bytes());
        bytes[28..32].copy_from_slice(&(0x4Ci32).to_le_bytes());

        let values = [10.0f32, 20.0, 30.0, 0.0, 0.0, 0.0, 2.0];
        for (index, value) in values.iter().enumerate() {
            let offset = 0x4C + index * 4;
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[0x4C + 28..0x4C + 32].copy_from_slice(&1000i32.to_le_bytes());
        bytes[0x4C + 32..0x4C + 36].copy_from_slice(&0i32.to_le_bytes());
        bytes[0x4C + 36..0x4C + 40].copy_from_slice(&(-1i32).to_le_bytes());

        let mut instances = Vec::new();
        parse_binary_ipl(&ipl_path, &bytes, &mut instances).expect("Binary IPL разбирается");

        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].model_id, 1000);
        assert_eq!(instances[0].position, [10.0, 20.0, 30.0]);
        assert_eq!(instances[0].rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(instances[0].lod_index, -1);
        assert_eq!(instances[0].source_line, 1);
    }

    #[test]
    fn rejects_binary_ipl_with_out_of_bounds_instance_table() {
        let directory = TestDirectory::new().expect("Тестовая директория создаётся");
        let ipl_path = directory.0.join("data").join("broken.ipl");
        let mut bytes = vec![0u8; 0x4C];
        bytes[0..4].copy_from_slice(b"bnry");
        bytes[4..8].copy_from_slice(&1i32.to_le_bytes());
        bytes[28..32].copy_from_slice(&(0x4Ci32).to_le_bytes());

        let mut instances = Vec::new();
        assert!(parse_binary_ipl(&ipl_path, &bytes, &mut instances).is_err());
        assert!(instances.is_empty());
    }

    #[test]
    fn loads_world_from_game_configuration() {
        let directory = TestDirectory::new().expect("Тестовая директория создаётся");
        let root = &directory.0;

        fs::write(
            root.join("data").join("default.dat"),
            "IDE data/maps/test.ide\nIPL data/maps/test.ipl\n",
        )
        .expect("Конфигурация создаётся");

        fs::create_dir_all(root.join("data").join("maps"))
            .expect("Каталог карт создаётся");

        fs::write(
            root.join("data").join("maps").join("test.ide"),
            "objs\n1000, test_model, test_txd, 300.0, 0\nend\n",
        )
        .expect("IDE создаётся");

        fs::write(
            root.join("data").join("maps").join("test.ipl"),
            "inst\n1000, unused_name, 0, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, -1\nend\n",
        )
        .expect("IPL создаётся");

        let snapshot = load_world(root).expect("Мир должен загрузиться");

        assert_eq!(snapshot.stats.model_definitions, 1);
        assert_eq!(snapshot.stats.instances, 1);
        assert_eq!(snapshot.instances[0].model_name, "test_model");
        assert_eq!(snapshot.instances[0].position, [1.0, 2.0, 3.0]);
    }
}
