use std::path::PathBuf;
use std::sync::Mutex;

use crate::vulkan::renderer::VkHandle;

pub struct AppState {
    pub renderer: Mutex<Option<VkHandle>>,
    project_root: Mutex<Option<PathBuf>>,
    pub(crate) project_lifecycle: Mutex<()>,
}

impl AppState {
    pub(crate) fn new() -> Self {
        Self {
            renderer: Mutex::new(None),
            project_root: Mutex::new(None),
            project_lifecycle: Mutex::new(()),
        }
    }

    /// Устанавливает активный проект.
    /// Сохраняет только канонический путь существующей директории.
    pub(crate) fn set_active_project_root(&self, root: &str) -> Result<(), String> {
        let canonical = PathBuf::from(root)
            .canonicalize()
            .map_err(|e| format!("Не удалось определить папку проекта: {e}"))?;

        if !canonical.is_dir() {
            return Err("Корень проекта не является папкой".into());
        }

        let mut active = self.project_root.lock().map_err(|e| e.to_string())?;

        *active = Some(canonical);

        Ok(())
    }

    /// Проверяет, что команда обращается именно к активному проекту.
    pub(crate) fn require_active_project_root(
        &self,
        requested_root: &str,
    ) -> Result<PathBuf, String> {
        let requested = PathBuf::from(requested_root)
            .canonicalize()
            .map_err(|e| format!("Некорректный путь проекта: {e}"))?;

        let active = self.project_root.lock().map_err(|e| e.to_string())?;

        let active = active
            .as_ref()
            .ok_or_else(|| "Сначала открой проект".to_string())?;

        if requested != *active {
            return Err("Доступ к другому проекту запрещён".into());
        }

        Ok(active.clone())
    }

    /// Закрывает активный проект.
    pub(crate) fn clear_active_project_root(&self) -> Result<(), String> {
        let mut active = self.project_root.lock().map_err(|e| e.to_string())?;

        *active = None;

        Ok(())
    }

    /// Возвращает корень активного проекта.
    pub(crate) fn active_project_root(&self) -> Result<Option<PathBuf>, String> {
        let active = self.project_root.lock().map_err(|e| e.to_string())?;

        Ok(active.clone())
    }
}
