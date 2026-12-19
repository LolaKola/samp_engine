//! GTA SA asset helpers: scan game folder, list IMG entries, parse IDE.
use crate::filesystem::{
    canonical_directory, resolve_absolute_file_path, resolve_directory_path, resolve_file_path,
};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_IMG_ENTRIES: usize = 100_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GtaScan {
    pub root: String,
    pub found_gta: bool,
    pub img_files: Vec<String>,
    pub models_dir: bool,
    pub data_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImgEntry {
    pub name: String,
    pub offset: u32,
    pub size: u32,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdeObject {
    pub id: i32,
    pub model: String,
    pub txd: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetLists {
    pub objects: Vec<String>,
    pub vehicles: Vec<String>,
    pub peds: Vec<String>,
    pub other: Vec<String>,
    pub ide_objects: Vec<IdeObject>,
}

fn kind_of(name: &str) -> String {
    let n = name.to_lowercase();
    if n.ends_with(".dff") {
        "dff".into()
    } else if n.ends_with(".txd") {
        "txd".into()
    } else if n.ends_with(".col") {
        "col".into()
    } else if n.ends_with(".ifp") {
        "ifp".into()
    } else {
        "other".into()
    }
}


/// Возвращает индекс IMG из ограниченного кеша, не перечитывая таблицу архива.
pub fn list_img_entries(path: &Path) -> Result<Vec<ImgEntry>, String> {
    use std::sync::{Mutex, OnceLock};
    use std::time::UNIX_EPOCH;

    static CACHE: OnceLock<Mutex<crate::asset_cache::WeightedLruCache<String, Vec<ImgEntry>>>> = OnceLock::new();
    const CACHE_BUDGET: usize = 96 * 1024 * 1024;

    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => metadata,
        _ => return list_img_entries_uncached(path),
    };
    let modified = metadata.modified().ok()
        .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let key = format!("{}:{}:{}:{}", canonical.to_string_lossy().to_ascii_lowercase(), metadata.len(), modified, metadata.file_type().is_file());
    let cache = CACHE.get_or_init(|| Mutex::new(crate::asset_cache::WeightedLruCache::new(CACHE_BUDGET)));

    if let Ok(mut guard) = cache.lock() {
        if let Some(entries) = guard.get(&key) {
            return Ok(entries);
        }
    }

    let entries = list_img_entries_uncached(path)?;
    let weight = entries.iter().fold(0usize, |total, entry| {
        total.saturating_add(std::mem::size_of::<ImgEntry>()).saturating_add(entry.name.len()).saturating_add(entry.kind.len())
    });
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, entries.clone(), weight);
    }
    Ok(entries)
}

pub fn scan_gta_dir(root: &Path) -> Result<GtaScan, String> {
    let root = canonical_directory(root)?;

    let gta_exe = ["gta_sa.exe", "gta-sa.exe"]
        .iter()
        .any(|name| resolve_file_path(&root, name, false).is_ok_and(|path| path.is_file()));

    let models = resolve_directory_path(&root, "models", false).ok();
    let data = resolve_directory_path(&root, "data", false).ok();

    let mut img_files = Vec::new();

    let scan_dirs = [models.as_deref(), data.as_deref(), Some(root.as_path())];

    for dir in scan_dirs.into_iter().flatten() {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };

        for entry in rd.flatten() {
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

            let Ok(relative) = path.strip_prefix(&root) else {
                continue;
            };

            let Some(relative) = relative.to_str() else {
                continue;
            };

            if let Ok(safe_path) = resolve_file_path(&root, relative, false) {
                img_files.push(safe_path.to_string_lossy().into_owned());
            }
        }
    }

    img_files.sort();
    img_files.dedup();

    Ok(GtaScan {
        root: root.to_string_lossy().into_owned(),
        found_gta: gta_exe || models.is_some(),
        img_files,
        models_dir: models.is_some(),
        data_dir: data.is_some(),
    })
}

/// Разрешает IMG-файл только внутри выбранного корня GTA SA.
pub fn resolve_img_path_in_root(root: &Path, requested: &str) -> Result<PathBuf, String> {
    let canonical_root = canonical_directory(root)?;
    let requested_path = Path::new(requested);

    let resolved = if requested_path.is_absolute() {
        resolve_absolute_file_path(&canonical_root, requested_path, false)?
    } else {
        resolve_file_path(&canonical_root, requested, false)?
    };

    let is_img = resolved
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("img"));

    if !is_img {
        return Err("Ожидается IMG-файл".into());
    }

    Ok(resolved)
}

fn list_img_entries_uncached(path: &Path) -> Result<Vec<ImgEntry>, String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|e| format!("Не удалось проверить IMG: {e}"))?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("IMG должен быть обычным файлом".into());
    }

    let file_len = metadata.len();

    if file_len < 8 {
        return Err("Некорректный IMG: слишком маленький заголовок".into());
    }

    let mut file = File::open(path).map_err(|e| format!("Не удалось открыть IMG: {e}"))?;

    let opened_metadata = file
        .metadata()
        .map_err(|e| format!("Не удалось проверить открытый IMG: {e}"))?;

    if !opened_metadata.is_file() || opened_metadata.len() != file_len {
        return Err("IMG изменился во время открытия".into());
    }

    let mut header = [0u8; 8];

    file.read_exact(&mut header)
        .map_err(|e| format!("Не удалось прочитать заголовок IMG: {e}"))?;

    if &header[0..4] != b"VER2" && &header[0..4] != b"VER3" {
        return Err("Неподдерживаемый формат IMG: ожидался VER2 или VER3".into());
    }

    let num = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;

    if num > MAX_IMG_ENTRIES {
        return Err(format!("IMG содержит слишком много записей: {num}"));
    }

    let directory_size = (num as u64)
        .checked_mul(32)
        .ok_or_else(|| "Переполнение размера таблицы IMG".to_string())?;

    let directory_end = 8u64
        .checked_add(directory_size)
        .ok_or_else(|| "Переполнение границ таблицы IMG".to_string())?;

    if directory_end > file_len {
        return Err("Таблица записей IMG выходит за пределы файла".into());
    }

    let mut entries = Vec::with_capacity(num);

    for _ in 0..num {
        let mut rec = [0u8; 32];

        file.read_exact(&mut rec)
            .map_err(|e| format!("Повреждённая таблица IMG: {e}"))?;

        let offset = u32::from_le_bytes(rec[0..4].try_into().unwrap());

        // IMG V2 хранит streaming/archive sizes в двух WORD, оба значения — сектора.
        let streaming_size = u16::from_le_bytes(rec[4..6].try_into().unwrap());
        let archive_size = u16::from_le_bytes(rec[6..8].try_into().unwrap());
        let size = u32::from(if streaming_size != 0 { streaming_size } else { archive_size });

        let name_bytes = &rec[8..32];
        let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(24);

        let name = String::from_utf8_lossy(&name_bytes[..end]).to_string();

        if name.is_empty() {
            continue;
        }

        let offset_bytes = (offset as u64).checked_mul(2048);
        let size_bytes = (size as u64).checked_mul(2048);

        // VER2 преимущественно использует сектора;
        // VER3 сначала проверяем как байтовые смещения.
        let candidates = if &header[0..4] == b"VER2" {
            [
                (offset_bytes, size_bytes),
                (offset_bytes, Some(size as u64)),
                (Some(offset as u64), Some(size as u64)),
            ]
        } else {
            [
                (Some(offset as u64), Some(size as u64)),
                (offset_bytes, size_bytes),
                (offset_bytes, Some(size as u64)),
            ]
        };

        let valid_range = candidates.into_iter().any(|(start, length)| {
            let (Some(start), Some(length)) = (start, length) else {
                return false;
            };

            length > 0
                && start >= directory_end
                && start.checked_add(length).is_some_and(|end| end <= file_len)
        });

        if !valid_range {
            return Err(format!("Запись IMG выходит за границы архива: {name}"));
        }

        entries.push(ImgEntry {
            kind: kind_of(&name),
            name,
            offset,
            size,
        });
    }

    Ok(entries)
}

/// Parse objs / tobj / cars / peds sections from .ide files
pub fn parse_ide_file(path: &Path) -> Result<Vec<IdeObject>, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut out = vec![];
    let mut section = String::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let low = line.to_lowercase();
        if matches!(
            low.as_str(),
            "objs" | "tobj" | "cars" | "peds" | "hier" | "weap" | "anim" | "txdp" | "end"
        ) {
            if low == "end" {
                section.clear();
            } else {
                section = low;
            }
            continue;
        }
        if section.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if parts.len() < 3 {
            continue;
        }
        let id: i32 = parts[0].parse().unwrap_or(-1);
        if id < 0 {
            continue;
        }
        let model = parts[1].to_string();
        let txd = parts[2].to_string();
        let category = match section.as_str() {
            "cars" => "vehicle",
            "peds" => "ped",
            _ => "object",
        }
        .to_string();
        out.push(IdeObject {
            id,
            model,
            txd,
            category,
        });
    }
    Ok(out)
}

fn append_ide_files(root: &Path, dir: &Path, out: &mut Vec<IdeObject>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };

    for entry in rd.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }

        let path = entry.path();

        let is_ide = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ide"));

        if !is_ide {
            continue;
        }

        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };

        let Some(relative) = relative.to_str() else {
            continue;
        };

        let Ok(safe_path) = resolve_file_path(root, relative, false) else {
            continue;
        };

        if let Ok(mut objects) = parse_ide_file(&safe_path) {
            out.append(&mut objects);
        }
    }
}

fn append_map_ide_files(root: &Path, parent: &Path, out: &mut Vec<IdeObject>) {
    let Ok(parent_relative) = parent.strip_prefix(root) else {
        return;
    };

    let maps_relative = parent_relative.join("maps");

    let Some(maps_relative) = maps_relative.to_str() else {
        return;
    };

    let Ok(maps_dir) = resolve_directory_path(root, maps_relative, false) else {
        return;
    };

    let Ok(rd) = fs::read_dir(&maps_dir) else {
        return;
    };

    for entry in rd.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }

        let path = entry.path();

        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };

        let Some(relative) = relative.to_str() else {
            continue;
        };

        let Ok(safe_dir) = resolve_directory_path(root, relative, false) else {
            continue;
        };

        append_ide_files(root, &safe_dir, out);
    }
}

fn parse_all_ide_uncached(root: &Path) -> Vec<IdeObject> {
    let Ok(root) = canonical_directory(root) else {
        return Vec::new();
    };

    let mut all = Vec::new();

    let data = resolve_directory_path(&root, "data", false).ok();

    let dirs = [data.as_deref(), Some(root.as_path())];

    for dir in dirs.into_iter().flatten() {
        append_ide_files(&root, dir, &mut all);
        append_map_ide_files(&root, dir, &mut all);
    }

    all
}

/// Разбирает секции TXDP: дочерний TXD может наследовать общие растры родителя.
fn parse_txd_parent_links_text(text: &str, links: &mut std::collections::HashMap<String, Vec<String>>) {
    let mut in_txdp = false;

    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }

        let section = line.to_ascii_lowercase();
        if matches!(section.as_str(), "objs" | "tobj" | "cars" | "peds" | "hier" | "weap" | "anim" | "txdp" | "end") {
            in_txdp = section == "txdp";
            continue;
        }

        if !in_txdp {
            continue;
        }

        let mut parts = line.split(',').map(str::trim);
        let Some(child) = parts.next().filter(|value| !value.is_empty()) else { continue; };
        let Some(parent) = parts.next().filter(|value| !value.is_empty()) else { continue; };
        if child.eq_ignore_ascii_case(parent) {
            continue;
        }

        let parents = links.entry(child.to_ascii_lowercase()).or_default();
        if !parents.iter().any(|value| value.eq_ignore_ascii_case(parent)) {
            parents.push(parent.to_string());
        }
    }
}

/// Читает TXDP из обычных IDE и map IDE без следования по symlink.
fn append_txd_parent_links_in_dir(dir: &Path, links: &mut std::collections::HashMap<String, Vec<String>>) {
    let Ok(entries) = fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else { continue; };
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        if !path.extension().and_then(|value| value.to_str()).is_some_and(|value| value.eq_ignore_ascii_case("ide")) {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else { continue; };
        parse_txd_parent_links_text(&text, links);
    }
}

/// Возвращает цепочки наследования TXD для поиска общих текстур моделей.
pub fn parse_txd_parent_links(root: &Path) -> std::collections::HashMap<String, Vec<String>> {
    let Ok(root) = canonical_directory(root) else { return std::collections::HashMap::new(); };
    let mut links = std::collections::HashMap::new();
    let data = resolve_directory_path(&root, "data", false).ok();

    for directory in [Some(root.as_path()), data.as_deref()].into_iter().flatten() {
        append_txd_parent_links_in_dir(directory, &mut links);

        let maps = directory.join("maps");
        let Ok(map_entries) = fs::read_dir(maps) else { continue; };
        for entry in map_entries.flatten() {
            let Ok(file_type) = entry.file_type() else { continue; };
            if file_type.is_dir() && !file_type.is_symlink() {
                append_txd_parent_links_in_dir(&entry.path(), &mut links);
            }
        }
    }

    links
}


/// Собирает отпечаток только тех IDE-директорий, которые читает parse_all_ide.
fn append_ide_fingerprint(dir: &Path, records: &mut Vec<(String, u64, u128)>) {
    use std::time::UNIX_EPOCH;

    let Ok(entries) = fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else { continue; };
        if file_type.is_symlink() || !file_type.is_file() { continue; }
        if !path.extension().and_then(|value| value.to_str()).is_some_and(|value| value.eq_ignore_ascii_case("ide")) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else { continue; };
        let modified = metadata.modified().ok()
            .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
            .map(|value| value.as_nanos())
            .unwrap_or_default();
        records.push((path.to_string_lossy().to_ascii_lowercase(), metadata.len(), modified));
    }
}

fn append_maps_ide_fingerprint(parent: &Path, records: &mut Vec<(String, u64, u128)>) {
    let maps = parent.join("maps");
    let Ok(entries) = fs::read_dir(maps) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else { continue; };
        if file_type.is_symlink() || !file_type.is_dir() { continue; }
        append_ide_fingerprint(&path, records);
    }
}

fn ide_sources_fingerprint(root: &Path) -> String {
    use std::hash::{Hash, Hasher};

    let mut records = Vec::new();
    append_ide_fingerprint(root, &mut records);
    let data = root.join("data");
    append_ide_fingerprint(&data, &mut records);
    append_maps_ide_fingerprint(root, &mut records);
    append_maps_ide_fingerprint(&data, &mut records);
    records.sort();

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    records.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}


/// Отпечаток исходников Asset Catalog: IDE, IMG и моделей GTA.
pub fn asset_catalog_fingerprint(root: &Path) -> String {
    use std::hash::{Hash, Hasher};

    let mut records = Vec::<(String, u64, u128)>::new();
    for directory in [root.join("models"), root.join("data"), root.to_path_buf()] {
        let Ok(entries) = fs::read_dir(&directory) else { continue; };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else { continue; };
            if file_type.is_symlink() || !file_type.is_file() { continue; }
            let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default();
            if !extension.eq_ignore_ascii_case("img") { continue; }
            let Ok(metadata) = entry.metadata() else { continue; };
            let modified = metadata.modified().ok()
                .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|value| value.as_nanos()).unwrap_or_default();
            records.push((path.to_string_lossy().to_ascii_lowercase(), metadata.len(), modified));
        }
    }
    records.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    records.hash(&mut hasher);
    ide_sources_fingerprint(root).hash(&mut hasher);
    crate::asset_cache::model_sources_fingerprint(root).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Кеширует IDE-метаданные; изменение любого IDE-файла инвалидирует запись.
pub fn parse_all_ide(root: &Path) -> Vec<IdeObject> {
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<crate::asset_cache::WeightedLruCache<String, Vec<IdeObject>>>> = OnceLock::new();
    const CACHE_BUDGET: usize = 32 * 1024 * 1024;

    let Ok(root) = canonical_directory(root) else { return Vec::new(); };
    let fingerprint = ide_sources_fingerprint(&root);
    let key = format!("{}:{}", root.to_string_lossy().to_ascii_lowercase(), fingerprint);
    let cache = CACHE.get_or_init(|| Mutex::new(crate::asset_cache::WeightedLruCache::new(CACHE_BUDGET)));

    if let Ok(mut guard) = cache.lock() {
        if let Some(objects) = guard.get(&key) {
            return objects;
        }
    }

    let objects = parse_all_ide_uncached(&root);
    let weight = objects.iter().fold(0usize, |total, object| {
        total.saturating_add(std::mem::size_of::<IdeObject>())
            .saturating_add(object.model.len())
            .saturating_add(object.txd.len())
            .saturating_add(object.category.len())
    });
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, objects.clone(), weight);
    }
    objects
}

pub fn classify_entries(entries: &[ImgEntry], ide: &[IdeObject]) -> AssetLists {
    let mut objects = vec![];
    let mut vehicles = vec![];
    let mut peds = vec![];
    let other = vec![];

    if !ide.is_empty() {
        for o in ide {
            let label = format!("{} ({})", o.model, o.id);
            match o.category.as_str() {
                "vehicle" => vehicles.push(label),
                "ped" => peds.push(label),
                _ => objects.push(label),
            }
        }
    } else {
        for e in entries {
            if !e.name.to_lowercase().ends_with(".dff") {
                continue;
            }
            let n = e.name.to_lowercase();
            if n.contains("bike") || n.contains("car") || n.starts_with("vehic") {
                vehicles.push(e.name.clone());
            } else if n.contains("player")
                || n.starts_with("bmy")
                || n.starts_with("wfy")
                || n.starts_with("wm")
            {
                peds.push(e.name.clone());
            } else {
                objects.push(e.name.clone());
            }
        }
    }
    objects.sort();
    vehicles.sort();
    peds.sort();
    AssetLists {
        objects,
        vehicles,
        peds,
        other,
        ide_objects: ide.to_vec(),
    }
}

pub fn scan_and_list(
    root: &Path,
    img_rel: Option<&str>,
) -> Result<(GtaScan, Vec<ImgEntry>, AssetLists), String> {
    let canonical_root = canonical_directory(root)?;
    let scan = scan_gta_dir(&canonical_root)?;

    if !scan.found_gta && scan.img_files.is_empty() {
        return Err(format!("Не похоже на GTA SA: {}", canonical_root.display()));
    }

    let requested_img = if let Some(path) = img_rel {
        path.to_string()
    } else {
        scan.img_files
            .iter()
            .find(|path| path.to_lowercase().contains("gta3.img"))
            .or_else(|| scan.img_files.first())
            .cloned()
            .ok_or_else(|| "Нет .img файлов".to_string())?
    };

    let img_path = resolve_img_path_in_root(&canonical_root, &requested_img)?;

    let entries = list_img_entries(&img_path).unwrap_or_default();
    let ide = parse_all_ide(&canonical_root);
    let lists = classify_entries(&entries, &ide);

    Ok((scan, entries, lists))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        let root = std::env::temp_dir().join(format!(
            "samp_engine_gta_assets_{}_{}",
            std::process::id(),
            timestamp
        ));

        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn rejects_img_entry_outside_archive() {
        let root = temp_root();
        let path = root.join("invalid_entry.img");

        let mut data = b"VER2".to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());

        let mut record = [0u8; 32];

        record[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        record[4..8].copy_from_slice(&1u32.to_le_bytes());
        record[8..17].copy_from_slice(b"model.dff");

        data.extend_from_slice(&record);
        fs::write(&path, data).unwrap();

        assert!(list_img_entries(&path).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accepts_valid_img_entry_inside_archive() {
        let root = temp_root();
        let path = root.join("valid_entry.img");

        let mut data = b"VER2".to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());

        let mut record = [0u8; 32];

        record[0..4].copy_from_slice(&1u32.to_le_bytes());
        record[4..8].copy_from_slice(&1u32.to_le_bytes());
        record[8..17].copy_from_slice(b"model.dff");

        data.extend_from_slice(&record);
        data.resize(4096, 0);

        fs::write(&path, data).unwrap();

        let entries = list_img_entries(&path).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "model.dff");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_img_path_outside_gta_root() {
        let root = temp_root();
        let outside = temp_root();

        fs::create_dir_all(root.join("models")).unwrap();

        let outside_img = outside.join("outside.img");
        fs::write(&outside_img, b"VER2").unwrap();

        let result = resolve_img_path_in_root(&root, &outside_img.to_string_lossy());

        assert!(result.is_err());

        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn rejects_img_path_with_parent_traversal() {
        let root = temp_root();

        fs::create_dir_all(root.join("models")).unwrap();

        assert!(resolve_img_path_in_root(&root, "../outside.img").is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_non_img_file() {
        let root = temp_root();

        fs::create_dir_all(root.join("models")).unwrap();
        fs::write(root.join("models/readme.txt"), "test").unwrap();

        assert!(resolve_img_path_in_root(&root, "models/readme.txt").is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_img_with_unsupported_header() {
        let root = temp_root();
        let path = root.join("invalid.img");

        fs::write(&path, b"NOPE\0\0\0\0").unwrap();

        assert!(list_img_entries(&path).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_img_with_excessive_entry_count() {
        let root = temp_root();
        let path = root.join("oversized.img");

        let mut data = b"VER2".to_vec();

        data.extend_from_slice(&((MAX_IMG_ENTRIES as u32) + 1).to_le_bytes());

        fs::write(&path, data).unwrap();

        assert!(list_img_entries(&path).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_truncated_img_directory() {
        let root = temp_root();
        let path = root.join("truncated.img");

        let mut data = b"VER2".to_vec();

        data.extend_from_slice(&1u32.to_le_bytes());

        fs::write(&path, data).unwrap();

        assert!(list_img_entries(&path).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scan_ignores_symlinked_img_file() {
        let root = temp_root();
        let outside = temp_root();

        let models = root.join("models");
        let outside_img = outside.join("outside.img");
        let linked_img = models.join("linked.img");

        fs::create_dir_all(&models).unwrap();
        fs::write(&outside_img, b"VER2").unwrap();

        #[cfg(unix)]
        let link_result = std::os::unix::fs::symlink(&outside_img, &linked_img);

        #[cfg(windows)]
        let link_result = std::os::windows::fs::symlink_file(&outside_img, &linked_img);

        if link_result.is_err() {
            fs::remove_dir_all(root).unwrap();
            fs::remove_dir_all(outside).unwrap();
            return;
        }

        let scan = scan_gta_dir(&root).unwrap();

        assert!(
            scan.img_files.is_empty(),
            "Символическая ссылка не должна попадать в список IMG"
        );

        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }
}
