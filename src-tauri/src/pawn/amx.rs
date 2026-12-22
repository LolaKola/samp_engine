//! Безопасная оболочка над встроенной CompuPhase AMX VM.
//!
//! VM владеет отдельным AMX instance. Все операции требуют &mut self,
//! поэтому один экземпляр не может исполняться конкурентно из нескольких потоков.

use std::ffi::CString;
use std::ptr::NonNull;

use anyhow::{anyhow, bail, Result};

/// Непрозрачный объект, которым полностью владеет C bridge.
#[repr(C)]
struct AmxHandle {
    _private: [u8; 0],
}

extern "C" {
    fn samp_amx_load(data: *const u8, length: usize, instruction_budget: u64, output: *mut *mut AmxHandle) -> i32;
    fn samp_amx_exec_main(handle: *mut AmxHandle, result: *mut i32) -> i32;
    fn samp_amx_exec_public(
        handle: *mut AmxHandle,
        name: *const std::ffi::c_char,
        name_length: usize,
        result: *mut i32,
    ) -> i32;
    fn samp_amx_debug_break_count(handle: *const AmxHandle, result: *mut u64) -> i32;
    fn samp_amx_destroy(handle: *mut AmxHandle);
}

/// Минимальная длина AMX-заголовка до поля HEA (включительно).
const AMX_HEADER_HEA_END: usize = 24;

/// Лимиты защищают локальную VM от бесконечного исполнения Pawn bytecode.
pub const DEFAULT_AMX_INSTRUCTION_BUDGET: u64 = 5_000_000;
pub const MAX_AMX_INSTRUCTION_BUDGET: u64 = 100_000_000;

/// Проверяет критические поля AMX до передачи буфера в нативную VM.
/// Это не позволяет assert внутри C-кода аварийно завершить весь Rust-процесс.
fn validate_amx_file_header(bytecode: &[u8]) -> Result<()> {
    if bytecode.len() < AMX_HEADER_HEA_END {
        bail!("AMX header обрезан: требуется минимум {AMX_HEADER_HEA_END} байт");
    }

    let declared_size = i32::from_le_bytes(
        bytecode[0..4]
            .try_into()
            .map_err(|_| anyhow!("Не удалось прочитать размер AMX header"))?,
    );
    let initial_heap = i32::from_le_bytes(
        bytecode[20..24]
            .try_into()
            .map_err(|_| anyhow!("Не удалось прочитать HEA из AMX header"))?,
    );

    if declared_size < AMX_HEADER_HEA_END as i32
        || declared_size as usize > bytecode.len()
        || initial_heap < 0
        || initial_heap != declared_size
    {
        bail!(
            "Некорректный AMX header: size={declared_size}, hea={initial_heap}, buffer={} байт",
            bytecode.len()
        );
    }

    Ok(())
}

/// Преобразует точные коды CompuPhase AMX и bridge в понятную диагностику.
fn describe_amx_status(status: i32) -> &'static str {
    match status {
        16 => "AMX_ERR_MEMORY: недостаточно памяти",
        17 => "AMX_ERR_FORMAT: некорректный формат AMX",
        18 => "AMX_ERR_VERSION: версия Pawn bytecode не поддерживается",
        19 => "AMX_ERR_NOTFOUND: не найдена обязательная native-функция",
        20 => "AMX_ERR_INDEX: некорректный индекс точки входа",
        21 => "AMX_ERR_DEBUG: отладочная информация несовместима с VM",
        22 => "AMX_ERR_INIT: AMX уже инициализирован или не инициализирован",
        23 => "AMX_ERR_USERDATA: таблица userdata заполнена",
        -1000 => "AMX bridge: неверные аргументы",
        -1001 => "AMX bridge: повреждённый заголовок bytecode",
        -1002 => "AMX bridge: превышен лимит памяти",
        -1003 => "AMX bridge: некорректное имя public-функции",
        -1004 => "AMX bridge: не удалось зарезервировать userdata slot",
        -1005 => "Pawn execution budget: превышен лимит инструкций",
        _ => "неизвестная ошибка AMX",
    }
}

/// Самостоятельный экземпляр Pawn AMX VM.
pub struct AmxVm {
    handle: NonNull<AmxHandle>,
}

// SAFETY: экземпляр AMX не разделяется между владельцами. Доступ к нему
// возможен только через &mut self, а RuntimeAdapterManager сериализует вызовы.
unsafe impl Send for AmxVm {}

impl AmxVm {
    /// Загружает AMX bytecode с безопасным лимитом числа исполняемых инструкций.
    pub fn load_bytes(bytecode: &[u8]) -> Result<Self> {
        Self::load_bytes_with_budget(bytecode, DEFAULT_AMX_INSTRUCTION_BUDGET)
    }

    /// Загружает VM с заданным лимитом инструкций на один запуск main/public.
    pub fn load_bytes_with_budget(bytecode: &[u8], instruction_budget: u64) -> Result<Self> {
        if bytecode.is_empty() {
            bail!("AMX bytecode пуст");
        }
        validate_amx_file_header(bytecode)?;
        if instruction_budget == 0 || instruction_budget > MAX_AMX_INSTRUCTION_BUDGET {
            bail!("Лимит Pawn-инструкций должен быть в диапазоне 1..={MAX_AMX_INSTRUCTION_BUDGET}");
        }

        let mut handle = std::ptr::null_mut();
        // SAFETY: C bridge читает bytecode в пределах длины и принимает проверенный бюджет.
        let status = unsafe { samp_amx_load(bytecode.as_ptr(), bytecode.len(), instruction_budget, &mut handle) };
        if status != 0 {
            bail!(
                "Не удалось загрузить AMX bytecode: {} (код {status})",
                describe_amx_status(status)
            );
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
            bail!("Ошибка исполнения Pawn main(): {} (код {status})", describe_amx_status(status));
        }
        Ok(result)
    }

    /// Выполняет экспортированную Pawn public-функцию.
    ///
    /// Функция должна быть объявлена в скрипте как public и не должна
    /// одновременно исполняться в другом потоке.
    pub fn execute_public(&mut self, name: &str) -> Result<i32> {
        if name.is_empty() {
            bail!("Имя Pawn public-функции не может быть пустым");
        }
        if name.len() > 255 {
            bail!("Имя Pawn public-функции превышает 255 байт");
        }
        if !name.is_ascii() {
            bail!("Имя Pawn public-функции должно содержать только ASCII");
        }

        let name = CString::new(name)
            .map_err(|_| anyhow!("Имя Pawn public-функции содержит нулевой байт"))?;
        let mut result = 0_i32;

        // SAFETY: CString гарантирует NUL-терминированную строку на время FFI-вызова.
        let status = unsafe {
            samp_amx_exec_public(
                self.handle.as_ptr(),
                name.as_ptr(),
                name.as_bytes().len(),
                &mut result,
            )
        };
        if status != 0 {
            bail!("Ошибка исполнения Pawn public-функции: {} (код {status})", describe_amx_status(status));
        }
        Ok(result)
    }

    /// Возвращает количество отладочных OP_BREAK, обработанных AMX debug hook.
    ///
    /// Это не количество всех Pawn-инструкций: hook вызывается только
    /// на debug break-инструкциях, присутствующих в скомпилированном bytecode.
    pub fn debug_break_count(&self) -> Result<u64> {
        let mut result = 0_u64;
        // SAFETY: чтение счётчика не изменяет состояние VM.
        let status =
            unsafe { samp_amx_debug_break_count(self.handle.as_ptr(), &mut result) };
        if status != 0 {
            bail!("Не удалось прочитать счётчик AMX debug hook: код {status}");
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

    #[test]
    fn rejects_inconsistent_amx_heap_header_without_entering_c_vm() {
        let mut bytecode = vec![0_u8; 64];
        bytecode[0..4].copy_from_slice(&64_i32.to_le_bytes());
        bytecode[20..24].copy_from_slice(&60_i32.to_le_bytes());

        let error = super::validate_amx_file_header(&bytecode)
            .expect_err("HEA и size должны совпадать до запуска C VM");
        assert!(error.to_string().contains("size=64, hea=60"));
    }

    /// Проверяет совместимость встроенной AMX VM с bytecode настоящего Pawn Compiler.
    ///
    /// Тест запускается на Windows, где в репозитории доступен официальный pawncc.exe.
    #[cfg(windows)]
    #[test]
    fn executes_compiler_generated_pawn_fixture() {
        use std::path::PathBuf;
        use std::process::Command;

        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let compiler_dir = manifest_dir.join("resources/pawno");
        let compiler = compiler_dir.join("pawncc.exe");
        let fixture = manifest_dir.join("tests/fixtures/pawn-debugger-main.pwn");
        let output_path = std::env::temp_dir().join(format!(
            "samp-engine-pawn-debugger-{}.amx",
            std::process::id()
        ));

        assert!(compiler.is_file(), "Pawn Compiler отсутствует: {}", compiler.display());
        assert!(fixture.is_file(), "Pawn fixture отсутствует: {}", fixture.display());

        // Компилируем fixture тем же Pawn Compiler, который поставляется с редактором.
        let compiler_output = Command::new(&compiler)
            .current_dir(&compiler_dir)
            .arg("-d3")
            .arg(format!("-o{}", output_path.display()))
            .arg(&fixture)
            .output()
            .expect("Не удалось запустить pawncc.exe");

        assert!(
            compiler_output.status.success(),
            "Pawn Compiler завершился с ошибкой.\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&compiler_output.stdout),
            String::from_utf8_lossy(&compiler_output.stderr)
        );

        let bytecode = std::fs::read(&output_path).unwrap_or_else(|error| {
            panic!("Pawn Compiler не создал {}: {error}", output_path.display())
        });
        let _ = std::fs::remove_file(&output_path);

        // Проверяем фактическую загрузку и исполнение скомпилированного bytecode.
        let mut vm = AmxVm::load_bytes(&bytecode).expect("AMX VM должна принять Pawn bytecode");
        let result = vm.execute_main().expect("Pawn main() должен выполниться");
        assert_eq!(result, 12_345, "Pawn main() вернул неверный cell result");

        // Проверяем отдельную точку входа public и поиск символа в таблице AMX.
        let public_result = vm
            .execute_public("DebuggerProbe")
            .expect("Pawn public DebuggerProbe должен выполниться");
        assert_eq!(public_result, 67_890, "Pawn public вернул неверный cell result");

        // Отсутствующая public-функция должна вернуть ошибку, а не повредить VM.
        assert!(vm.execute_public("MissingDebuggerProbe").is_err());
        assert!(
            vm.debug_break_count().is_ok(),
            "AMX debug hook должен оставаться доступен"
        );

        // Отдельная VM с малым бюджетом должна прервать бесконечный Pawn-цикл.
        let mut budget_vm = AmxVm::load_bytes_with_budget(&bytecode, 1_024)
            .expect("AMX VM должна принять ограниченный execution budget");
        let budget_error = budget_vm
            .execute_public("DebuggerBudgetProbe")
            .expect_err("Бесконечный Pawn-цикл должен завершиться по лимиту инструкций");
        assert!(
            budget_error.to_string().contains("лимит инструкций"),
            "Ожидалась ошибка execution budget, получено: {budget_error}"
        );
    }

}
