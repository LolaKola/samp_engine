//! Run samp-server as a child process.
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

struct ManagedServer {
    child: Child,
    binary: PathBuf,
    log_threads: Vec<JoinHandle<()>>,
}

static SERVER: Mutex<Option<ManagedServer>> = Mutex::new(None);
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

fn stopped_status() -> ServerStatus {
    ServerStatus {
        running: false,
        pid: None,
        binary: None,
    }
}

fn running_status(server: &ManagedServer) -> ServerStatus {
    ServerStatus {
        running: true,
        pid: Some(server.child.id()),
        binary: Some(server.binary.display().to_string()),
    }
}

/// Дожидается завершения потоков записи stdout/stderr.
fn finish_server(server: ManagedServer) {
    for handle in server.log_threads {
        let _ = handle.join();
    }
}

fn reset_server_metrics() {
    if let Ok(mut metrics) = SERVER_METRICS.lock() {
        *metrics = None;
    }
}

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
    crate::project::migrate_legacy_project_logs(&root)?;
    let metadata_dir = root.join(".samp_engine");
    let metadata = fs::symlink_metadata(&metadata_dir)
        .map_err(|error| format!("Не удалось проверить .samp_engine: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("Каталог .samp_engine должен быть обычной папкой".into());
    }
    let logs_dir = metadata_dir.join("logs");

    let logs_metadata = match fs::symlink_metadata(&logs_dir) {
        Ok(metadata) => metadata,
        Err(error) if create && error.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(&logs_dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("Не удалось создать .samp_engine/logs: {error}")),
            }

            fs::symlink_metadata(&logs_dir)
                .map_err(|e| format!("Не удалось проверить .samp_engine/logs: {e}"))?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => return Err(format!("Не удалось проверить logs: {error}")),
    };

    if logs_metadata.file_type().is_symlink() {
        return Err("Папка .samp_engine/logs не может быть символической ссылкой".into());
    }

    if !logs_metadata.is_dir() {
        return Err(".samp_engine/logs не является папкой".into());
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
    let Ok(mut server) = SERVER.lock() else {
        // При отравленной блокировке считаем состояние неизвестным,
        // но не объявляем сервер остановленным.
        return ServerStatus {
            running: true,
            pid: None,
            binary: None,
        };
    };

    let process_state = match server.as_mut() {
        Some(managed) => managed.child.try_wait(),
        None => return stopped_status(),
    };

    match process_state {
        Ok(Some(_)) => {
            let finished = server.take();

            drop(server);

            if let Some(finished) = finished {
                finish_server(finished);
            }

            reset_server_metrics();

            stopped_status()
        }

        Ok(None) | Err(_) => server
            .as_ref()
            .map(running_status)
            .unwrap_or_else(stopped_status),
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
    // Блокировка удерживается до регистрации нового процесса.
    // Это не позволяет двум параллельным запросам создать два сервера.
    let mut server_guard = SERVER
        .lock()
        .map_err(|e| format!("Не удалось получить блокировку сервера: {e}"))?;

    let existing_state = server_guard.as_mut().map(|managed| {
        (
            managed.child.try_wait(),
            managed.child.id(),
            managed.binary.display().to_string(),
        )
    });

    if let Some((state, pid, binary)) = existing_state {
        match state {
            Ok(None) => {
                return Ok(ServerStatus {
                    running: true,
                    pid: Some(pid),
                    binary: Some(binary),
                });
            }

            Ok(Some(_)) => {
                if let Some(finished) = server_guard.take() {
                    finish_server(finished);
                }

                reset_server_metrics();
            }

            Err(error) => {
                return Err(format!(
                    "Не удалось проверить существующий SA-MP сервер: {error}"
                ));
            }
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

    let log_err = log_file
        .try_clone()
        .map_err(|e| format!("Не удалось подготовить stderr log: {e}"))?;

    let mut child = Command::new(&bin)
        .current_dir(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Не удалось запустить {}: {e}", bin.display()))?;

    let mut log_threads = Vec::with_capacity(2);

    if let Some(out) = child.stdout.take() {
        let mut log = log_file;

        let handle = thread::spawn(move || {
            let reader = BufReader::new(out);

            for line in reader.lines().flatten() {
                let _ = writeln!(log, "{line}");
            }
        });

        log_threads.push(handle);
    }

    if let Some(err) = child.stderr.take() {
        let mut log = log_err;

        let handle = thread::spawn(move || {
            let reader = BufReader::new(err);

            for line in reader.lines().flatten() {
                let _ = writeln!(log, "[err] {line}");
            }
        });

        log_threads.push(handle);
    }

    let pid = child.id();

    *server_guard = Some(ManagedServer {
        child,
        binary: bin.clone(),
        log_threads,
    });

    Ok(ServerStatus {
        running: true,
        pid: Some(pid),
        binary: Some(bin.display().to_string()),
    })
}

pub fn stop_server() -> Result<ServerStatus, String> {
    let mut server_guard = SERVER
        .lock()
        .map_err(|e| format!("Не удалось получить блокировку сервера: {e}"))?;

    let Some(managed) = server_guard.as_mut() else {
        drop(server_guard);
        reset_server_metrics();

        return Ok(stopped_status());
    };

    let pid = managed.child.id();

    match managed.child.try_wait() {
        Ok(Some(_)) => {
            // Процесс уже завершился самостоятельно.
        }

        Ok(None) => {
            if let Err(kill_error) = managed.child.kill() {
                match managed.child.try_wait() {
                    Ok(Some(_)) => {
                        // Процесс успел завершиться самостоятельно.
                    }

                    Ok(None) => {
                        return Err(format!(
                            "Не удалось остановить SA-MP сервер PID {pid}: {kill_error}"
                        ));
                    }

                    Err(wait_error) => {
                        return Err(format!(
                            "Не удалось остановить сервер PID {pid}: {kill_error}. \
                             Не удалось проверить его состояние: {wait_error}"
                        ));
                    }
                }
            }

            managed
                .child
                .wait()
                .map_err(|e| format!("Не удалось дождаться остановки сервера PID {pid}: {e}"))?;
        }

        Err(error) => {
            return Err(format!(
                "Не удалось проверить состояние сервера PID {pid}: {error}"
            ));
        }
    }

    let finished = server_guard.take();

    drop(server_guard);

    if let Some(finished) = finished {
        finish_server(finished);
    }

    reset_server_metrics();

    Ok(stopped_status())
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
