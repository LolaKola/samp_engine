//! GTA SA asset helpers: scan game folder, list IMG entries, parse IDE.
use serde::Serialize;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct GtaScan {
    pub root: String,
    pub found_gta: bool,
    pub img_files: Vec<String>,
    pub models_dir: bool,
    pub data_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImgEntry {
    pub name: String,
    pub offset: u32,
    pub size: u32,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct IdeObject {
    pub id: i32,
    pub model: String,
    pub txd: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize)]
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

pub fn scan_gta_dir(root: &Path) -> GtaScan {
    let gta_exe = root.join("gta_sa.exe").exists() || root.join("gta-sa.exe").exists();
    let models = root.join("models").is_dir();
    let data = root.join("data").is_dir();
    let mut img_files = vec![];
    for sub in ["models", "data", ""] {
        let dir = if sub.is_empty() {
            root.to_path_buf()
        } else {
            root.join(sub)
        };
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case("img"))
                    == Some(true)
                {
                    img_files.push(p.display().to_string());
                }
            }
        }
    }
    GtaScan {
        root: root.display().to_string(),
        found_gta: gta_exe || models,
        img_files,
        models_dir: models,
        data_dir: data,
    }
}

pub fn list_img_entries(path: &Path) -> Result<Vec<ImgEntry>, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).map_err(|e| e.to_string())?;
    let mut num_buf = [0u8; 4];
    f.read_exact(&mut num_buf).map_err(|e| e.to_string())?;
    let num = u32::from_le_bytes(num_buf) as usize;

    let mut entries = Vec::with_capacity(num.min(50_000));
    for _ in 0..num {
        let mut rec = [0u8; 32];
        if f.read_exact(&mut rec).is_err() {
            break;
        }
        let offset = u32::from_le_bytes(rec[0..4].try_into().unwrap());
        let size = u32::from_le_bytes(rec[4..8].try_into().unwrap());
        let name_bytes = &rec[8..32];
        let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&name_bytes[..end]).to_string();
        if name.is_empty() {
            continue;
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

pub fn parse_all_ide(root: &Path) -> Vec<IdeObject> {
    let mut all = vec![];
    let data = root.join("data");
    let dirs = [data.clone(), root.to_path_buf()];
    for dir in &dirs {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension()
                .and_then(|x| x.to_str())
                .map(|x| x.eq_ignore_ascii_case("ide"))
                == Some(true)
            {
                if let Ok(mut list) = parse_ide_file(&p) {
                    all.append(&mut list);
                }
            }
        }
        // nested maps
        let maps = dir.join("maps");
        if maps.is_dir() {
            if let Ok(rd) = fs::read_dir(maps) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        if let Ok(rd2) = fs::read_dir(p) {
                            for e2 in rd2.flatten() {
                                let p2 = e2.path();
                                if p2
                                    .extension()
                                    .and_then(|x| x.to_str())
                                    .map(|x| x.eq_ignore_ascii_case("ide"))
                                    == Some(true)
                                {
                                    if let Ok(mut list) = parse_ide_file(&p2) {
                                        all.append(&mut list);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    all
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
    let scan = scan_gta_dir(root);
    if !scan.found_gta && scan.img_files.is_empty() {
        return Err(format!("Не похоже на GTA SA: {}", root.display()));
    }
    let img_path = if let Some(rel) = img_rel {
        PathBuf::from(rel)
    } else {
        scan.img_files
            .iter()
            .find(|p| p.to_lowercase().contains("gta3.img"))
            .or_else(|| scan.img_files.first())
            .map(PathBuf::from)
            .ok_or_else(|| "Нет .img файлов".to_string())?
    };
    let entries = list_img_entries(&img_path).unwrap_or_default();
    let ide = parse_all_ide(root);
    let lists = classify_entries(&entries, &ide);
    Ok((scan, entries, lists))
}
