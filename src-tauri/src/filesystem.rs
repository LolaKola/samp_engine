use std::path::{Component, Path, PathBuf};

/// Возвращает канонический корень существующей директории.
pub fn canonical_directory(root: &Path) -> Result<PathBuf, String> {
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("Не удалось определить корень директории: {e}"))?;

    if !canonical.is_dir() {
        return Err("Корень не является папкой".into());
    }

    Ok(canonical)
}

/// Разрешает относительный путь внутри указанного корня.
///
/// Запрещает:
/// - абсолютные пути;
/// - `.` и `..`;
/// - символические ссылки;
/// - выход за пределы корня.
///
/// При allow_missing_leaf разрешается отсутствующий конечный элемент.
pub fn resolve_relative_path(
    root: &Path,
    relative_path: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    let relative = Path::new(relative_path);

    if relative.as_os_str().is_empty() || relative.is_absolute() {
        return Err("Путь должен быть относительным к корню".into());
    }

    let components: Vec<_> = relative.components().collect();

    if components.is_empty()
        || components
            .iter()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("Путь содержит недопустимые компоненты".into());
    }

    let canonical_root = canonical_directory(root)?;
    let mut current = canonical_root.clone();

    for (index, component) in components.iter().enumerate() {
        let Component::Normal(part) = component else {
            return Err("Недопустимый компонент пути".into());
        };

        current.push(part);

        let is_leaf = index + 1 == components.len();

        match std::fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err("Символические ссылки запрещены".into());
                }

                let resolved = current
                    .canonicalize()
                    .map_err(|e| format!("Не удалось проверить путь: {e}"))?;

                if !resolved.starts_with(&canonical_root) {
                    return Err("Доступ за пределы корня запрещён".into());
                }

                if !is_leaf && !resolved.is_dir() {
                    return Err("Промежуточный элемент пути не является папкой".into());
                }

                current = resolved;
            }

            Err(error)
                if allow_missing_leaf
                    && is_leaf
                    && error.kind() == std::io::ErrorKind::NotFound =>
            {
                break;
            }

            Err(error) => {
                return Err(format!("Не удалось проверить путь: {error}"));
            }
        }
    }

    Ok(current)
}

/// Разрешает файл внутри корня.
pub fn resolve_file_path(
    root: &Path,
    relative_path: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    let path = resolve_relative_path(root, relative_path, allow_missing_leaf)?;

    if path.exists() && !path.is_file() {
        return Err("Указанный путь не является файлом".into());
    }

    Ok(path)
}

/// Разрешает директорию внутри корня.
pub fn resolve_directory_path(
    root: &Path,
    relative_path: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    let path = resolve_relative_path(root, relative_path, allow_missing_leaf)?;

    if path.exists() && !path.is_dir() {
        return Err("Указанный путь не является папкой".into());
    }

    Ok(path)
}

/// Разрешает абсолютный файл внутри корня.
pub fn resolve_absolute_file_path(
    root: &Path,
    requested: &Path,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    let (canonical_root, relative) = absolute_path_to_relative(root, requested)?;

    let relative = relative
        .to_str()
        .ok_or_else(|| "Некорректная кодировка пути".to_string())?;

    resolve_file_path(&canonical_root, relative, allow_missing_leaf)
}

/// Разрешает абсолютную директорию внутри корня.
pub fn resolve_absolute_directory_path(
    root: &Path,
    requested: &Path,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    let (canonical_root, relative) = absolute_path_to_relative(root, requested)?;

    let relative = relative
        .to_str()
        .ok_or_else(|| "Некорректная кодировка пути".to_string())?;

    resolve_directory_path(&canonical_root, relative, allow_missing_leaf)
}

/// Убирает Windows verbatim prefix, возвращаемый canonicalize().
///
/// Например, преобразует \\?\C:\Projects в C:\Projects.
/// Для UNC-путей преобразует \\?\UNC\server\share в \\server\share.
fn normalize_absolute_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let value = path.to_string_lossy();

        if let Some(unc_path) = value.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{unc_path}"));
        }

        if let Some(normal_path) = value.strip_prefix(r"\\?\") {
            if normal_path.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(normal_path);
            }
        }
    }

    path.to_path_buf()
}

#[cfg(windows)]
fn same_path_component(left: Component<'_>, right: Component<'_>) -> bool {
    left.as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
}

#[cfg(not(windows))]
fn same_path_component(left: Component<'_>, right: Component<'_>) -> bool {
    left == right
}

/// Получает относительную часть абсолютного пути без canonicalize(requested).
///
/// Это важно: предварительная канонизация скрывает символические ссылки
/// внутри проекта, если они указывают на другой путь внутри того же корня.
fn absolute_relative_suffix(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    let mut root_components = root.components();
    let mut requested_components = requested.components();

    loop {
        match (root_components.next(), requested_components.next()) {
            (Some(root_component), Some(requested_component))
                if same_path_component(root_component, requested_component) => {}

            (None, Some(first_component)) => {
                let mut relative = PathBuf::new();

                for component in std::iter::once(first_component).chain(requested_components) {
                    match component {
                        Component::Normal(part) => relative.push(part),
                        _ => {
                            return Err("Путь содержит недопустимые компоненты".into());
                        }
                    }
                }

                return Ok(relative);
            }

            (None, None) => {
                return Err("Ожидался путь внутри разрешённой директории".into());
            }

            _ => {
                return Err("Путь находится за пределами разрешённой директории".into());
            }
        }
    }
}

/// Преобразует абсолютный путь в относительный путь внутри корня.
fn absolute_path_to_relative(root: &Path, requested: &Path) -> Result<(PathBuf, PathBuf), String> {
    if !requested.is_absolute() {
        return Err("Ожидается абсолютный путь".into());
    }

    let canonical_root = canonical_directory(root)?;

    let normalized_root = normalize_absolute_path(&canonical_root);
    let normalized_requested = normalize_absolute_path(requested);

    let relative = absolute_relative_suffix(&normalized_root, &normalized_requested)?;

    Ok((canonical_root, relative))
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
            "samp_engine_filesystem_{}_{}",
            std::process::id(),
            timestamp
        ));

        fs::create_dir_all(&root).unwrap();

        // Используем тот же canonical path, который проверяет production resolver.
        fs::canonicalize(&root).expect("Временный filesystem root должен канонизироваться")
    }

    #[test]
    fn resolves_existing_relative_file() {
        let root = temp_root();
        fs::write(root.join("test.inc"), "native Test();").unwrap();

        let resolved = resolve_file_path(&root, "test.inc", false).unwrap();

        assert!(resolved.is_file());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_parent_directory_traversal() {
        let root = temp_root();

        assert!(resolve_relative_path(&root, "../outside.txt", true).is_err());
        assert!(resolve_relative_path(&root, "folder/../../outside.txt", true).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_absolute_relative_paths() {
        let root = temp_root();
        let outside = root.join("outside.txt");

        assert!(resolve_relative_path(&root, &outside.to_string_lossy(), true).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resolves_absolute_path_inside_root() {
        let root = temp_root();
        let include = root.join("include");

        fs::create_dir_all(&include).unwrap();

        let resolved = resolve_absolute_directory_path(&root, &include, false).unwrap();

        assert_eq!(resolved, include.canonicalize().unwrap());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_absolute_path_outside_root() {
        let root = temp_root();
        let outside = std::env::temp_dir().join("outside_samp_engine");

        assert!(resolve_absolute_directory_path(&root, &outside, true).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_absolute_path_through_symlink() {
        let root = temp_root();

        let target = root.join("real_directory");
        let link = root.join("linked_directory");

        fs::create_dir_all(&target).unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();

        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_dir(&target, &link).is_err() {
                fs::remove_dir_all(&root).unwrap();
                return;
            }
        }

        let result = resolve_absolute_directory_path(&root, &link, false);

        assert!(
            result.is_err(),
            "Символическая ссылка должна быть запрещена"
        );

        fs::remove_dir_all(root).unwrap();
    }
}
