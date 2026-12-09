//! Run samp-server as a child process.
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;

static SERVER: Mutex<Option<Child>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
pub struct ServerStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub binary: Option<String>,
}

fn find_server_binary(root: &Path) -> Option<PathBuf> {
    let names = [
        "samp-server.exe",
        "samp03svr.exe",
        "samp-server",
        "server/samp-server.exe",
        "server/samp03svr.exe",
    ];
    for n in names {
        let p = root.join(n);
        if p.exists() {
            return Some(p);
        }
    }
    // search one level
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains("samp")
                && (n.ends_with(".exe") || !n.contains('.'))
                && n.contains("server")
            {
                return Some(e.path());
            }
        }
    }
    None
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

pub fn start_server(root: &Path, log_path: &Path) -> Result<ServerStatus, String> {
    {
        let st = server_status();
        if st.running {
            return Ok(st);
        }
    }
    let bin = find_server_binary(root).ok_or_else(|| {
        format!(
            "Не найден samp-server.exe в {}\nПоложи бинарник SA-MP сервера в корень проекта.",
            root.display()
        )
    })?;

    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).ok();
    }
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| e.to_string())?;
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;

    let mut child = Command::new(&bin)
        .current_dir(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Не удалось запустить {}: {e}", bin.display()))?;

    // stream stdout/stderr to log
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

pub fn read_server_log(path: &Path, max_bytes: usize) -> Result<String, String> {
    if !path.exists() {
        return Ok(String::new());
    }
    let data = fs::read(path).map_err(|e| e.to_string())?;
    if data.len() <= max_bytes {
        return Ok(String::from_utf8_lossy(&data).to_string());
    }
    Ok(String::from_utf8_lossy(&data[data.len() - max_bytes..]).to_string())
}
