//! Run samp-server as a child process.
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

static SERVER: Mutex<Option<Child>> = Mutex::new(None);
static SERVER_METRICS: Mutex<Option<(u32, System)>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
pub struct ServerStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub binary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ServerMetrics {
    pub cpu_percent: f32,
    pub memory_mb: f64,
}

const MAX_SERVER_LOG_BYTES: usize = 1_000_000;

fn canonical_project_root(root: &Path) -> Result<PathBuf, String> {
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("Не удалось определить корень проекта: {e}"))?;

    if !canonical.is_dir() {
        return Err("Корень проекта не является папкой".into());
    }

    Ok(canonical)
}

fn checked_server_binary(root: &Path, relative: &Path) -> Result<Option<PathBuf>, String> {
    let components: Vec<_> = relative.components().collect();

    if components.is_empty()
        || components
            .iter()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err("Некорректный путь к бинарнику сервера".into());
    }

    let mut current = root.to_path_buf();

    for (index, component) in components.iter().enumerate() {
        let std::path::Component::Normal(name) = component else {
            return Err("Некорректный компонент пути сервера".into());
        };

        current.push(name);

        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(error) => {
                return Err(format!("Не удалось проверить бинарник сервера: {error}"));
            }
        };

        if metadata.file_type().is_symlink() {
            return Err(format!(
                "Символические ссылки в пути к серверу запрещены: {}",
                current.display()
            ));
        }

        let is_leaf = index + 1 == components.len();

        if is_leaf && !metadata.is_file() {
            return Ok(None);
        }

        if !is_leaf && !metadata.is_dir() {
            return Ok(None);
        }
    }

    let canonical = current
        .canonicalize()
        .map_err(|e| format!("Не удалось проверить бинарник сервера: {e}"))?;

    if !canonical.starts_with(root) {
        return Err("Бинарник сервера находится за пределами проекта".into());
    }

    Ok(Some(canonical))
}

fn find_server_binary(root: &Path) -> Result<PathBuf, String> {
    let root = canonical_project_root(root)?;

    let names = [
        "samp-server.exe",
        "samp03svr.exe",
        "samp-server",
        "server/samp-server.exe",
        "server/samp03svr.exe",
    ];

    for name in names {
        if let Some(binary) = checked_server_binary(&root, Path::new(name))? {
            return Ok(binary);
        }
    }

    // Дополнительный поиск только среди обычных файлов в корне проекта.
    let entries = fs::read_dir(&root).map_err(|e| e.to_string())?;

    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;

        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }

        let name = entry.file_name();
        let lower_name = name.to_string_lossy().to_lowercase();

        if lower_name.contains("samp")
            && (lower_name.ends_with(".exe") || !lower_name.contains('.'))
            && lower_name.contains("server")
        {
            if let Some(binary) = checked_server_binary(&root, Path::new(&name))? {
                return Ok(binary);
            }
        }
    }

    Err(format!(
        "Не найден безопасный бинарник SA-MP сервера в {}",
        root.display()
    ))
}

fn server_log_path(root: &Path, create: bool) -> Result<Option<PathBuf>, String> {
    let root = canonical_project_root(root)?;
    let logs_dir = root.join("logs");

    let logs_metadata = match fs::symlink_metadata(&logs_dir) {
        Ok(metadata) => metadata,
        Err(error) if create && error.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(&logs_dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("Не удалось создать logs: {error}")),
            }

            fs::symlink_metadata(&logs_dir)
                .map_err(|e| format!("Не удалось проверить logs: {e}"))?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => return Err(format!("Не удалось проверить logs: {error}")),
    };

    if logs_metadata.file_type().is_symlink() {
        return Err("Папка logs не может быть символической ссылкой".into());
    }

    if !logs_metadata.is_dir() {
        return Err("logs не является папкой".into());
    }

    let canonical_logs = logs_dir
        .canonicalize()
        .map_err(|e| format!("Не удалось проверить папку logs: {e}"))?;

    if !canonical_logs.starts_with(&root) {
        return Err("Папка logs находится за пределами проекта".into());
    }

    let log_path = canonical_logs.join("server.log");

    match fs::symlink_metadata(&log_path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err("server.log не может быть символической ссылкой".into());
            }

            if !metadata.is_file() {
                return Err("server.log не является обычным файлом".into());
            }

            let canonical_log = log_path
                .canonicalize()
                .map_err(|e| format!("Не удалось проверить server.log: {e}"))?;

            if !canonical_log.starts_with(&root) {
                return Err("server.log находится за пределами проекта".into());
            }

            Ok(Some(canonical_log))
        }
        Err(error) if create && error.kind() == std::io::ErrorKind::NotFound => Ok(Some(log_path)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Не удалось проверить server.log: {error}")),
    }
}

pub fn server_status() -> ServerStatus {
    let mut g = SERVER.lock().unwrap();
    if let Some(child) = g.as_mut() {
        match child.try_wait() {
            Ok(Some(_)) => {
                *g = None;
                ServerStatus {
                    running: false,
                    pid: None,
                    binary: None,
                }
            }
            Ok(None) => ServerStatus {
                running: true,
                pid: Some(child.id()),
                binary: None,
            },
            Err(_) => {
                *g = None;
                ServerStatus {
                    running: false,
                    pid: None,
                    binary: None,
                }
            }
        }
    } else {
        ServerStatus {
            running: false,
            pid: None,
            binary: None,
        }
    }
}

pub fn server_metrics() -> ServerMetrics {
    let Some(pid) = server_status().pid else {
        if let Ok(mut metrics) = SERVER_METRICS.lock() {
            *metrics = None;
        }

        return ServerMetrics::default();
    };

    let Ok(mut metrics) = SERVER_METRICS.lock() else {
        return ServerMetrics::default();
    };

    // Для нового PID начинаем измерения заново.
    if metrics.as_ref().map(|(tracked_pid, _)| *tracked_pid) != Some(pid) {
        *metrics = Some((pid, System::new()));
    }

    let Some((_, system)) = metrics.as_mut() else {
        return ServerMetrics::default();
    };

    let process_pid = Pid::from_u32(pid);

    // Обновляем только нужный процесс и только нужные показатели.
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[process_pid]),
        false,
        ProcessRefreshKind::nothing().with_cpu().with_memory(),
    );

    let Some(process) = system.process(process_pid) else {
        return ServerMetrics::default();
    };

    // sysinfo считает загрузку всех ядер суммарно.
    // Нормализуем значение относительно количества логических CPU.
    let cpu_count = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1) as f32;

    ServerMetrics {
        cpu_percent: (process.cpu_usage() / cpu_count).clamp(0.0, 100.0),
        memory_mb: process.memory() as f64 / (1024.0 * 1024.0),
    }
}

pub fn start_server(root: &Path) -> Result<ServerStatus, String> {
    {
        let status = server_status();

        if status.running {
            return Ok(status);
        }
    }

    let root = canonical_project_root(root)?;
    let bin = find_server_binary(&root)?;

    let log_path = server_log_path(&root, true)?
        .ok_or_else(|| "Не удалось подготовить server.log".to_string())?;

    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("Не удалось открыть server.log: {e}"))?;

    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;

    let mut child = Command::new(&bin)
        .current_dir(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Не удалось запустить {}: {e}", bin.display()))?;

    if let Some(out) = child.stdout.take() {
        let mut log = log_file;

        thread::spawn(move || {
            let reader = BufReader::new(out);

            for line in reader.lines().flatten() {
                let _ = writeln!(log, "{line}");
            }
        });
    }

    if let Some(err) = child.stderr.take() {
        let mut log = log_err;

        thread::spawn(move || {
            let reader = BufReader::new(err);

            for line in reader.lines().flatten() {
                let _ = writeln!(log, "[err] {line}");
            }
        });
    }

    let pid = child.id();
    *SERVER.lock().unwrap() = Some(child);

    Ok(ServerStatus {
        running: true,
        pid: Some(pid),
        binary: Some(bin.display().to_string()),
    })
}

pub fn stop_server() -> Result<ServerStatus, String> {
    let mut g = SERVER.lock().unwrap();
    if let Some(mut child) = g.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok(ServerStatus {
        running: false,
        pid: None,
        binary: None,
    })
}

pub fn read_server_log(root: &Path, max_bytes: usize) -> Result<String, String> {
    let Some(path) = server_log_path(root, false)? else {
        return Ok(String::new());
    };

    let mut file =
        fs::File::open(&path).map_err(|e| format!("Не удалось прочитать server.log: {e}"))?;

    let metadata = file.metadata().map_err(|e| e.to_string())?;

    if !metadata.is_file() {
        return Err("server.log не является обычным файлом".into());
    }

    let max_bytes = max_bytes.min(MAX_SERVER_LOG_BYTES);

    if max_bytes == 0 {
        return Ok(String::new());
    }

    let start = metadata.len().saturating_sub(max_bytes as u64);

    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;

    let mut data = Vec::with_capacity((metadata.len() - start) as usize);

    file.take(max_bytes as u64)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;

    Ok(String::from_utf8_lossy(&data).to_string())
}
