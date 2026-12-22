//! Безопасная оболочка над встроенной CompuPhase AMX VM.
//!
//! VM владеет отдельным AMX instance. Все операции требуют &mut self,
//! поэтому один экземпляр не может исполняться конкурентно из нескольких потоков.

use std::ptr::NonNull;

use anyhow::{anyhow, Result};

/// Непрозрачный объект, которым полностью владеет C bridge.
#[repr(C)]
struct AmxHandle {
    _private: [u8; 0],
}

extern "C" {
    fn samp_amx_load(data: *const u8, length: usize, output: *mut *mut AmxHandle) -> i32;
    fn samp_amx_exec_main(handle: *mut AmxHandle, result: *mut i32) -> i32;
    fn samp_amx_destroy(handle: *mut AmxHandle);
}

/// Самостоятельный экземпляр Pawn AMX VM.
pub struct AmxVm {
    handle: NonNull<AmxHandle>,
}

// SAFETY: экземпляр AMX не разделяется между владельцами. Доступ к нему
// возможен только через &mut self, а RuntimeAdapterManager сериализует вызовы.
unsafe impl Send for AmxVm {}

impl AmxVm {
    /// Загружает AMX bytecode из памяти с проверкой заголовка и лимита VM.
    pub fn load_bytes(bytecode: &[u8]) -> Result<Self> {
        if bytecode.is_empty() {
            return Err(anyhow!("AMX bytecode пуст"));
        }
        let mut handle = std::ptr::null_mut();
        // SAFETY: C bridge читает только bytecode длиной bytecode.len().
        let status = unsafe { samp_amx_load(bytecode.as_ptr(), bytecode.len(), &mut handle) };
        if status != 0 {
            return Err(anyhow!("Не удалось загрузить AMX bytecode: код {status}"));
        }
        let handle = NonNull::new(handle)
            .ok_or_else(|| anyhow!("AMX bridge вернул пустой handle без ошибки"))?;
        Ok(Self { handle })
    }

    /// Выполняет Pawn main() и возвращает фактический cell result.
    pub fn execute_main(&mut self) -> Result<i32> {
        let mut result = 0_i32;
        // SAFETY: handle принадлежит self, а &mut self исключает параллельный вызов.
        let status = unsafe { samp_amx_exec_main(self.handle.as_ptr(), &mut result) };
        if status != 0 {
            return Err(anyhow!("Ошибка исполнения Pawn AMX: код {status}"));
        }
        Ok(result)
    }
}

impl Drop for AmxVm {
    fn drop(&mut self) {
        // SAFETY: handle создан samp_amx_load и освобождается ровно один раз.
        unsafe { samp_amx_destroy(self.handle.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::AmxVm;

    #[test]
    fn rejects_empty_bytecode() {
        assert!(AmxVm::load_bytes(&[]).is_err());
    }

    #[test]
    fn rejects_invalid_bytecode_without_allocating_vm() {
        assert!(AmxVm::load_bytes(b"not-an-amx-program").is_err());
    }
}
