use super::super::ir::IrType;
use super::backend_diagnostic;
use super::types::{validate_pawn_identifier, PawnType, PAWN_STRING_CAPACITY};
use crate::diagnostics::Diagnostic;

/// Защитный предел статического массива в генерируемом Pawn.
pub const PAWN_ARRAY_MAX_CAPACITY: usize = 4096;

/// Описывает ABI статического Pawn-массива с runtime-счётчиком длины.
///
/// Pawn не предоставляет универсальные динамические массивы. Поэтому
/// Blueprint Array использует статическое хранилище и отдельный count,
/// который ограничивает логическую длину диапазоном 0..=Capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PawnArrayLayout {
    element_type: PawnType,
    capacity: usize,
}

impl PawnArrayLayout {
    /// Создаёт layout с проверкой типа и допустимой ёмкости.
    pub fn new(element_type: IrType, capacity: usize) -> Result<Self, Diagnostic> {
        let element_type = PawnType::from_ir(element_type).ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_INVALID_ARRAY_ELEMENT_TYPE",
                "Blueprint Array не может хранить Exec",
            )
        })?;

        if capacity == 0 || capacity > PAWN_ARRAY_MAX_CAPACITY {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_ARRAY_CAPACITY",
                format!(
                    "Capacity массива должна находиться в диапазоне 1..={}",
                    PAWN_ARRAY_MAX_CAPACITY
                ),
            ));
        }

        Ok(Self {
            element_type,
            capacity,
        })
    }

    /// Возвращает максимальное число элементов.
    pub fn capacity(self) -> usize {
        self.capacity
    }

    /// Возвращает число Pawn cells, занимаемых одним составным элементом.
    fn component_count(self) -> Option<usize> {
        match self.element_type {
            PawnType::Vector3 | PawnType::Rotator => Some(3),
            PawnType::Vector2 => Some(2),
            PawnType::Transform => Some(9),
            PawnType::Cell | PawnType::Boolean | PawnType::Float | PawnType::String => None,
        }
    }

    /// Добавляет вычисленное составное значение покомпонентно.
    pub fn emit_add_from_value(
        self,
        name: &str,
        value_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "составного значения")?;
        let count = self.component_count().ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_COMPOSITE_ADD_TYPE",
                "Add From Value предназначен только для составных элементов",
            )
        })?;
        let destination = format!("{}[{}_count]", name, name);
        let copy = component_copy_loop(&destination, value_expression, count);
        Ok(format!(
            "if ({}_count < {}) {{\n    {}\n    {}_count++;\n}}",
            name, self.capacity, copy, name
        ))
    }

    /// Записывает вычисленное составное значение в существующий элемент.
    pub fn emit_set_from_value(
        self,
        name: &str,
        index_expression: &str,
        value_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса записи")?;
        validate_expression(value_expression, "составного значения")?;
        let count = self.component_count().ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_COMPOSITE_SET_TYPE",
                "Set From Value предназначен только для составных элементов",
            )
        })?;
        let destination = format!("{}[{}]", name, index_expression);
        let copy = component_copy_loop(&destination, value_expression, count);
        Ok(format!(
            "if ({}) {{\n    {}\n}}",
            self.emit_valid_index_guard(name, index_expression)?,
            copy
        ))
    }

    /// Генерирует Pawn declaration для статического массива.
    pub fn emit_declaration(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;

        let prefix = self.element_type.tag_prefix();
        let declaration = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("new {}{}[{}];", prefix, name, self.capacity)
            }
            PawnType::String => format!(
                "new {}[{}][{}];",
                name, self.capacity, PAWN_STRING_CAPACITY
            ),
            PawnType::Vector3 | PawnType::Rotator => {
                format!("new Float:{}[{}][3];", name, self.capacity)
            }
            PawnType::Vector2 => format!("new Float:{}[{}][2];", name, self.capacity),
            PawnType::Transform => format!("new Float:{}[{}][9];", name, self.capacity),
        };

        Ok(declaration)
    }

    /// Генерирует отдельный счётчик фактически добавленных элементов.
    pub fn emit_count_declaration(self, name: &str) -> Result<String, Diagnostic> {
        self.emit_count_declaration_with_value(name, 0)
    }

    /// Инициализирует runtime count числом реально заданных элементов.
    pub fn emit_count_declaration_with_value(self, name: &str, count: usize) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        if count > self.capacity {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_DEFAULT_CAPACITY_OVERFLOW",
                format!("Начальная длина {} превышает Capacity {}", count, self.capacity),
            ));
        }
        Ok(format!("new {}_count = {};", name, count))
    }

    /// Генерирует проверку индекса по физической ёмкости массива.
    pub fn emit_index_guard(self, index_expression: &str) -> Result<String, Diagnostic> {
        validate_expression(index_expression, "индекса массива")?;
        Ok(format!(
            "(({}) >= 0 && ({}) < {})",
            index_expression, index_expression, self.capacity
        ))
    }

    /// Генерирует проверку индекса по логической длине массива.
    pub fn emit_valid_index_guard(
        self,
        name: &str,
        index_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса массива")?;
        Ok(format!(
            "(({}) >= 0 && ({}) < {}_count)",
            index_expression, index_expression, name
        ))
    }

    /// Генерирует выражение доступа к элементу массива.
    pub fn emit_element_access(
        self,
        name: &str,
        index_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса массива")?;
        Ok(format!("{}[{}]", name, index_expression))
    }

    /// Генерирует Pawn-код очистки логической длины без лишней перезаписи памяти.
    pub fn emit_clear(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("{}_count = 0;", name))
    }

    /// Генерирует копирование одного элемента между двумя массивами.
    ///
    /// Составные Pawn-массивы нельзя присваивать целиком: копируются все
    /// компоненты, а String копируется через format с ограниченным буфером.
    pub fn emit_copy_element(
        self,
        destination: &str,
        destination_index: &str,
        source: &str,
        source_index: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(source)?;
        validate_expression(destination_index, "индекса назначения")?;
        validate_expression(source_index, "индекса источника")?;

        let destination_element = format!("{}[{}]", destination, destination_index);
        let source_element = format!("{}[{}]", source, source_index);

        match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => Ok(format!(
                "{} = {};",
                destination_element, source_element
            )),
            PawnType::String => Ok(format!(
                "format({}, {}, \"%s\", {});",
                destination_element, PAWN_STRING_CAPACITY, source_element
            )),
            PawnType::Vector3 | PawnType::Rotator => {
                Ok(component_copy_loop(&destination_element, &source_element, 3))
            }
            PawnType::Vector2 => {
                Ok(component_copy_loop(&destination_element, &source_element, 2))
            }
            PawnType::Transform => {
                Ok(component_copy_loop(&destination_element, &source_element, 9))
            }
        }
    }

    /// Копирует один элемент, используя отдельное имя временного индекса aggregate.
    /// Это важно для Swap: Pawn не должен повторно объявлять один и тот же символ.
    fn emit_copy_element_with_component(
        self,
        destination: &str,
        destination_index: &str,
        source: &str,
        source_index: &str,
        component_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(source)?;
        validate_expression(destination_index, "индекса назначения")?;
        validate_expression(source_index, "индекса источника")?;
        validate_pawn_identifier(component_variable)?;
        let destination_element = format!("{}[{}]", destination, destination_index);
        let source_element = format!("{}[{}]", source, source_index);
        match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => Ok(format!("{} = {};", destination_element, source_element)),
            PawnType::String => Ok(format!("format({}, {}, \"%s\", {});", destination_element, PAWN_STRING_CAPACITY, source_element)),
            PawnType::Vector3 | PawnType::Rotator | PawnType::Vector2 | PawnType::Transform => {
                let count = self.component_count().ok_or_else(|| backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_COMPOSITE_COPY_TYPE",
                    "Не удалось определить число компонентов aggregate",
                ))?;
                Ok(component_copy_loop_with_variable(&destination_element, &source_element, count, component_variable))
            }
        }
    }

    /// Генерирует добавление scalar/string-значения с проверкой Capacity.
    ///
    /// Для Vector/Rotator/Transform используется emit_add_from_array, чтобы
    /// не терять компоненты составного значения при копировании.
    pub fn emit_add_value(
        self,
        name: &str,
        value_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "добавляемого значения")?;

        let destination = format!("{}[{}_count]", name, name);
        let write = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("{} = {};", destination, value_expression)
            }
            PawnType::String => format!(
                "format({}, {}, \"%s\", {});",
                destination, PAWN_STRING_CAPACITY, value_expression
            ),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_COMPOSITE_ADD_REQUIRES_SOURCE",
                    "Для добавления Vector, Rotator или Transform требуется источник-массив",
                ));
            }
        };

        Ok(format!(
            "if ({}_count < {}) {{\n    {}\n    {}_count++;\n}}",
            name, self.capacity, write, name
        ))
    }

    /// Добавляет элемент из другого массива с покомпонентным копированием.
    pub fn emit_add_from_array(
        self,
        destination: &str,
        source: &str,
        source_index: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(source)?;
        validate_expression(source_index, "индекса источника")?;

        let copy = self.emit_copy_element(
            destination,
            &format!("{}_count", destination),
            source,
            source_index,
        )?;

        Ok(format!(
            "if ({}_count < {}) {{\n    {}\n    {}_count++;\n}}",
            destination, self.capacity, copy, destination
        ))
    }

    /// Генерирует Add Unique для поддерживаемых scalar/string типов.
    ///
    /// Составные значения требуют специализированного сравнения по компонентам
    /// и намеренно отклоняются, чтобы не создавать ложную семантику равенства.
    pub fn emit_add_unique(
        self,
        name: &str,
        value_expression: &str,
        loop_variable: &str,
        found_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "добавляемого значения")?;
        validate_pawn_identifier(loop_variable)?;
        validate_pawn_identifier(found_variable)?;
        if loop_variable == name || found_variable == name || loop_variable == found_variable {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Имена массива и временных переменных Add Unique должны различаться",
            ));
        }

        let comparison = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("{}[{}] == ({})", name, loop_variable, value_expression)
            }
            PawnType::String => format!(
                "strcmp({}[{}], {}, true) == 0",
                name, loop_variable, value_expression
            ),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_UNIQUE_COMPOSITE_UNSUPPORTED",
                    "Add Unique для составных элементов пока не поддерживается",
                ));
            }
        };

        let add = self.emit_add_value(name, value_expression)?;
        Ok(format!(
            "new bool:{found} = false;\nfor (new {index} = 0; {index} < {name}_count; {index}++) {{\n    if ({comparison}) {{\n        {found} = true;\n        break;\n    }}\n}}\nif (!{found}) {{\n    {add}\n}}",
            found = found_variable,
            index = loop_variable,
            name = name,
            comparison = comparison,
            add = add.replace('\n', "\n    ")
        ))
    }

    /// Генерирует удаление по индексу со сдвигом оставшихся элементов.
    pub fn emit_remove_at(
        self,
        name: &str,
        index_expression: &str,
        loop_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса удаления")?;
        validate_pawn_identifier(loop_variable)?;
        if loop_variable == name {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_LOOP_VARIABLE_COLLISION",
                "Имя временной переменной не должно совпадать с именем массива",
            ));
        }

        let copy = self.emit_copy_element(
            name,
            loop_variable,
            name,
            &format!("{} + 1", loop_variable),
        )?;

        Ok(format!(
            "if (({index}) >= 0 && ({index}) < {name}_count) {{\n    for (new {loop_var} = ({index}); {loop_var} < {name}_count - 1; {loop_var}++) {{\n        {copy}\n    }}\n    {name}_count--;\n}}",
            index = index_expression,
            name = name,
            loop_var = loop_variable,
            copy = copy
        ))
    }

    /// Вставляет значение в логическую позицию, сдвигая хвост вправо.
    /// При заполненной ёмкости операция безопасно ничего не меняет.
    pub fn emit_insert_value(
        self,
        name: &str,
        index_expression: &str,
        value_expression: &str,
        loop_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса вставки")?;
        validate_expression(value_expression, "вставляемого значения")?;
        validate_pawn_identifier(loop_variable)?;
        if loop_variable == name {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Временный индекс Insert не должен совпадать с именем массива",
            ));
        }
        let write = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("{}[{}] = {};", name, index_expression, value_expression)
            }
            PawnType::String => format!(
                "format({}[{}], {}, \"%s\", {});",
                name, index_expression, PAWN_STRING_CAPACITY, value_expression
            ),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_COMPOSITE_INSERT_REQUIRES_SOURCE",
                    "Для Insert составного элемента требуется отдельный aggregate source",
                ));
            }
        };
        let shift = self.emit_copy_element(
            name,
            loop_variable,
            name,
            &format!("{} - 1", loop_variable),
        )?;
        Ok(format!(
            "if (({index}) >= 0 && ({index}) <= {name}_count && {name}_count < {capacity}) {{\n    for (new {loop_var} = {name}_count; {loop_var} > ({index}); {loop_var}--) {{\n        {shift}\n    }}\n    {write}\n    {name}_count++;\n}}",
            index = index_expression,
            name = name,
            capacity = self.capacity,
            loop_var = loop_variable,
            shift = shift,
            write = write
        ))
    }

    /// Вставляет scalar, String или aggregate в логическую позицию.
    /// Для aggregate копируются все Pawn cells, а не только первый компонент.
    pub fn emit_insert_from_value(
        self,
        name: &str,
        index_expression: &str,
        value_expression: &str,
        loop_variable: &str,
    ) -> Result<String, Diagnostic> {
        if self.component_count().is_none() {
            return self.emit_insert_value(name, index_expression, value_expression, loop_variable);
        }
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса вставки")?;
        validate_expression(value_expression, "вставляемого aggregate")?;
        validate_pawn_identifier(loop_variable)?;
        if loop_variable == name {
            return Err(backend_diagnostic("VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION", "Временный индекс Insert не должен совпадать с именем массива"));
        }
        let shift = self.emit_copy_element(name, loop_variable, name, &format!("{} - 1", loop_variable))?;
        let destination = format!("{}[{}]", name, index_expression);
        let count = self.component_count().ok_or_else(|| backend_diagnostic("VISUAL_BACKEND_ARRAY_COMPOSITE_INSERT_TYPE", "Не удалось определить размер aggregate"))?;
        let write = component_copy_loop(&destination, value_expression, count);
        Ok(format!(
            "if (({index}) >= 0 && ({index}) <= {name}_count && {name}_count < {capacity}) {{\n    for (new {loop_var} = {name}_count; {loop_var} > ({index}); {loop_var}--) {{\n        {shift}\n    }}\n    {write}\n    {name}_count++;\n}}",
            index = index_expression, name = name, capacity = self.capacity,
            loop_var = loop_variable, shift = shift, write = write
        ))
    }

    /// Возвращает индекс первого совпадения или -1.
    /// Сравнение учитывает scalar, String и каждый компонент aggregate.
    pub fn emit_find_index(
        self,
        name: &str,
        value_expression: &str,
        index_variable: &str,
        scan_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "значения Find Index")?;
        validate_pawn_identifier(index_variable)?;
        validate_pawn_identifier(scan_variable)?;
        if [index_variable, scan_variable].contains(&name) || index_variable == scan_variable {
            return Err(backend_diagnostic("VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION", "Временные имена Find Index должны быть уникальными"));
        }
        let comparison = self.element_comparison(name, scan_variable, value_expression)?;
        Ok(format!(
            "new {index} = -1;\nfor (new {scan} = 0; {scan} < {name}_count; {scan}++) {{\n    if ({comparison}) {{\n        {index} = {scan};\n        break;\n    }}\n}}",
            index = index_variable, scan = scan_variable, name = name, comparison = comparison
        ))
    }

    /// Меняет местами два существующих элемента с полной поддержкой ABI типа.
    pub fn emit_swap(
        self,
        name: &str,
        first_index: &str,
        second_index: &str,
        temporary: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(first_index, "первого индекса Swap")?;
        validate_expression(second_index, "второго индекса Swap")?;
        validate_pawn_identifier(temporary)?;
        if temporary == name {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Временный массив Swap не должен совпадать с исходным массивом",
            ));
        }
        let storage = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("new {temporary}[1];")
            }
            PawnType::String => format!("new {temporary}[1][{}];", PAWN_STRING_CAPACITY),
            PawnType::Vector3 | PawnType::Rotator => format!("new Float:{temporary}[1][3];"),
            PawnType::Vector2 => format!("new Float:{temporary}[1][2];"),
            PawnType::Transform => format!("new Float:{temporary}[1][9];"),
        };
        let save = self.emit_copy_element_with_component(
            temporary, "0", name, first_index, "__array_swap_save_component"
        )?;
        let move_second = self.emit_copy_element_with_component(
            name, first_index, name, second_index, "__array_swap_move_component"
        )?;
        let restore = self.emit_copy_element_with_component(
            name, second_index, temporary, "0", "__array_swap_restore_component"
        )?;
        let (save, restore) = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => (
                format!("{}[0] = {}[{}];", temporary, name, first_index),
                format!("{}[{}] = {}[0];", name, second_index, temporary),
            ),
            _ => (save, restore),
        };
        Ok(format!(
            "{storage}\nif (({a}) >= 0 && ({a}) < {name}_count && ({b}) >= 0 && ({b}) < {name}_count && ({a}) != ({b})) {{\n    {save}\n    {move_second}\n    {restore}\n}}",
            storage = storage,
            a = first_index,
            b = second_index,
            name = name,
            save = save,
            move_second = move_second,
            restore = restore
        ))
    }

    /// Разворачивает логическую часть массива на месте.
    pub fn emit_reverse(
        self,
        name: &str,
        left_index: &str,
        right_index: &str,
        temporary: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_pawn_identifier(left_index)?;
        validate_pawn_identifier(right_index)?;
        validate_pawn_identifier(temporary)?;
        if [left_index, right_index, temporary].contains(&name) {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Временные переменные Reverse не должны совпадать с именем массива",
            ));
        }
        let swap = self.emit_swap(name, left_index, right_index, temporary)?;
        // Внутренний Swap уже содержит проверку обоих индексов и корректно
        // копирует scalar, String и составные элементы.
        Ok(format!(
            "for (new {left} = 0, {right} = {name}_count - 1; {left} < {right}; {left}++, {right}--) {{\n    {swap}\n}}",
            left = left_index,
            right = right_index,
            name = name,
            swap = swap.replace('\n', "\n    ")
        ))
    }

    /// Удаляет первое совпадение; сравнение агрегатов выполняется по всем cells.
    pub fn emit_remove_value(
        self,
        name: &str,
        value_expression: &str,
        index_variable: &str,
        found_variable: &str,
        shift_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "значения Remove Item")?;
        for identifier in [index_variable, found_variable, shift_variable] {
            validate_pawn_identifier(identifier)?;
        }
        if [index_variable, found_variable, shift_variable].contains(&name)
            || index_variable == found_variable
            || index_variable == shift_variable
            || found_variable == shift_variable
        {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Временные имена Remove Item должны быть уникальными",
            ));
        }
        let comparison = self.element_comparison(name, shift_variable, value_expression)?;
        let shift = self.emit_copy_element(
            name,
            index_variable,
            name,
            &format!("{} + 1", index_variable),
        )?;
        Ok(format!(
            "new bool:{found} = false;\nnew {index} = -1;\nfor (new {scan} = 0; {scan} < {name}_count; {scan}++) {{\n    if ({comparison}) {{\n        {found} = true;\n        {index} = {scan};\n        break;\n    }}\n}}\nif ({found}) {{\n    for ({shift_var} = {index}; {shift_var} < {name}_count - 1; {shift_var}++) {{\n        {shift}\n    }}\n    {name}_count--;\n}}",
            found = found_variable,
            index = index_variable,
            scan = shift_variable,
            name = name,
            comparison = comparison,
            shift_var = index_variable,
            shift = shift
        ))
    }

    /// Перемешивает элементы алгоритмом Fisher–Yates без выхода за границы.
    pub fn emit_shuffle(
        self,
        name: &str,
        index_variable: &str,
        swap_variable: &str,
        temporary: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        for identifier in [index_variable, swap_variable, temporary] {
            validate_pawn_identifier(identifier)?;
        }
        if [index_variable, swap_variable, temporary].contains(&name)
            || index_variable == swap_variable
            || index_variable == temporary
            || swap_variable == temporary
        {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Временные имена Shuffle должны быть уникальными",
            ));
        }
        let swap = self.emit_swap(name, index_variable, swap_variable, temporary)?;
        Ok(format!(
            "for (new {index} = {name}_count - 1; {index} > 0; {index}--) {{\n    new {other} = random({index} + 1);\n    {swap}\n}}",
            index = index_variable,
            name = name,
            other = swap_variable,
            swap = swap.replace('\n', "\n    ")
        ))
    }

    /// Строит сравнение элемента массива с выражением нужного ABI.
    fn element_comparison(
        self,
        name: &str,
        index_expression: &str,
        value_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса сравнения")?;
        validate_expression(value_expression, "сравниваемого значения")?;
        match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                Ok(format!("{}[{}] == ({})", name, index_expression, value_expression))
            }
            PawnType::String => Ok(format!(
                "strcmp({}[{}], {}, true) == 0",
                name, index_expression, value_expression
            )),
            PawnType::Vector3 | PawnType::Rotator | PawnType::Vector2 | PawnType::Transform => {
                let count = self.component_count().ok_or_else(|| {
                    backend_diagnostic(
                        "VISUAL_BACKEND_ARRAY_COMPOSITE_COMPARE_TYPE",
                        "Не удалось определить число компонентов агрегата",
                    )
                })?;
                let comparisons = (0..count)
                    .map(|component| format!(
                        "{}[{}][{}] == {}[{}]",
                        name, index_expression, component, value_expression, component
                    ))
                    .collect::<Vec<_>>();
                Ok(format!("({})", comparisons.join(" && ")))
            }
        }
    }

    /// Составной Add Unique с точным покомпонентным сравнением и копированием.
    pub fn emit_add_unique_value(
        self,
        name: &str,
        value_expression: &str,
        loop_variable: &str,
        found_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "значения Add Unique")?;
        validate_pawn_identifier(loop_variable)?;
        validate_pawn_identifier(found_variable)?;
        if [loop_variable, found_variable].contains(&name) || loop_variable == found_variable {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Временные имена Add Unique должны быть уникальными",
            ));
        }
        let comparison = self.element_comparison(name, loop_variable, value_expression)?;
        let append = match self.element_type {
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                self.emit_add_from_value(name, value_expression)?
            }
            _ => self.emit_add_value(name, value_expression)?,
        };
        Ok(format!(
            "new bool:{found} = false;\nfor (new {index} = 0; {index} < {name}_count; {index}++) {{\n    if ({comparison}) {{\n        {found} = true;\n        break;\n    }}\n}}\nif (!{found}) {{\n    {append}\n}}",
            found = found_variable,
            index = loop_variable,
            name = name,
            comparison = comparison,
            append = append.replace('\n', "\n    ")
        ))
    }

    /// Возвращает выражение фактической длины массива.
    pub fn emit_length_expression(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("{}_count", name))
    }

    /// Генерирует безопасную проверку логического индекса.
    pub fn emit_is_valid_index(self, name: &str, index_expression: &str) -> Result<String, Diagnostic> {
        self.emit_valid_index_guard(name, index_expression)
    }

    /// Генерирует Set для scalar и String с проверкой логической длины.
    pub fn emit_set_value(
        self,
        name: &str,
        index_expression: &str,
        value_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса записи")?;
        validate_expression(value_expression, "записываемого значения")?;

        let destination = format!("{}[{}]", name, index_expression);
        let write = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("{} = {};", destination, value_expression)
            }
            PawnType::String => format!(
                "format({}, {}, \"%s\", {});",
                destination, PAWN_STRING_CAPACITY, value_expression
            ),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_COMPOSITE_SET_REQUIRES_SOURCE",
                    "Для записи составного значения используйте emit_set_from_value",
                ));
            }
        };

        Ok(format!(
            "if ({}) {{\n    {}\n}}",
            self.emit_valid_index_guard(name, index_expression)?,
            write
        ))
    }

    /// Генерирует Get в scalar/String destination с проверкой логической длины.
    /// Стандартный helper использует общее имя компонента для обратной совместимости.
    pub fn emit_get_value(
        self,
        name: &str,
        index_expression: &str,
        destination: &str,
    ) -> Result<String, Diagnostic> {
        self.emit_get_value_with_component(name, index_expression, destination, "__array_component")
    }

    /// Генерирует Get с уникальным именем component iterator для составных значений.
    /// Это позволяет безопасно использовать несколько For Each / Get в одной Pawn-функции.
    pub fn emit_get_value_with_component(
        self,
        name: &str,
        index_expression: &str,
        destination: &str,
        component_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(component_variable)?;
        validate_expression(index_expression, "индекса чтения")?;

        let source = format!("{}[{}]", name, index_expression);
        let read = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => format!("{} = {};", destination, source),
            PawnType::String => format!("format({}, {}, \"%s\", {});", destination, PAWN_STRING_CAPACITY, source),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                let count = self.component_count().ok_or_else(|| backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_COMPOSITE_GET_TYPE",
                    "Не удалось определить размер составного элемента",
                ))?;
                component_copy_loop_with_variable(destination, &source, count, component_variable)
            }
        };

        Ok(format!(
            "if ({}) {{\n    {}\n}}",
            self.emit_valid_index_guard(name, index_expression)?,
            read
        ))
    }

    /// Копирует элемент из другого массива в заданный индекс, включая составные типы.
    pub fn emit_set_from_array(
        self,
        destination: &str,
        destination_index: &str,
        source: &str,
        source_index: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(source)?;
        validate_expression(destination_index, "индекса назначения")?;
        validate_expression(source_index, "индекса источника")?;

        let copy = self.emit_copy_element(
            destination,
            destination_index,
            source,
            source_index,
        )?;

        Ok(format!(
            "if ((({dst_index}) >= 0 && ({dst_index}) < {dst}_count) && (({src_index}) >= 0 && ({src_index}) < {src}_count)) {{\n    {copy}\n}}",
            dst_index = destination_index,
            dst = destination,
            src_index = source_index,
            src = source,
            copy = copy
        ))
    }

    /// Генерирует Contains для scalar и String.
    pub fn emit_contains(
        self,
        name: &str,
        value_expression: &str,
        loop_variable: &str,
        result_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "значения поиска")?;
        validate_pawn_identifier(loop_variable)?;
        validate_pawn_identifier(result_variable)?;

        if loop_variable == name || result_variable == name || loop_variable == result_variable {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Имена массива, результата и временного индекса должны различаться",
            ));
        }

        // Используем единый comparator: scalar, String и aggregate сравниваются
        // по своему Pawn ABI, включая каждый компонент Vector/Rotator/Transform.
        let comparison = self.element_comparison(name, loop_variable, value_expression)?;

        Ok(format!(
            "new bool:{result} = false;\nfor (new {index} = 0; {index} < {name}_count; {index}++) {{\n    if ({comparison}) {{\n        {result} = true;\n        break;\n    }}\n}}",
            result = result_variable,
            index = loop_variable,
            name = name,
            comparison = comparison
        ))
    }

    /// Выбирает случайный индекс; пустой массив не приводит к random(0).
    pub fn emit_random_index(
        self,
        name: &str,
        destination: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_pawn_identifier(destination)?;
        if name == destination {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_TEMPORARY_COLLISION",
                "Переменная случайного индекса не должна совпадать с именем массива",
            ));
        }

        Ok(format!(
            "if ({}_count > 0) {{\n    {} = random({}_count);\n}}",
            name, destination, name
        ))
    }

}

fn validate_expression(expression: &str, description: &str) -> Result<(), Diagnostic> {
    if expression.trim().is_empty() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_ARRAY_EXPRESSION",
            format!("Пустое выражение {}", description),
        ));
    }
    Ok(())
}

fn component_copy_loop(destination: &str, source: &str, component_count: usize) -> String {
    component_copy_loop_with_variable(destination, source, component_count, "__array_component")
}

fn component_copy_loop_with_variable(destination: &str, source: &str, component_count: usize, component_variable: &str) -> String {
    format!(
        "for (new {component} = 0; {component} < {count}; {component}++) {{\n    {destination}[{component}] = {source}[{component}];\n}}",
        component = component_variable,
        count = component_count,
        destination = destination,
        source = source
    )
}

#[cfg(test)]
mod tests {
    use super::{PawnArrayLayout, PAWN_ARRAY_MAX_CAPACITY};
    use crate::visual::compiler::ir::IrType;

    #[test]
    fn emits_scalar_and_composite_static_array_storage() {
        let cases = [
            (IrType::Integer, "new values[32];"),
            (IrType::Boolean, "new bool:values[32];"),
            (IrType::Float, "new Float:values[32];"),
            (IrType::String, "new values[32][144];"),
            (IrType::Vector3, "new Float:values[32][3];"),
            (IrType::Vector2, "new Float:values[32][2];"),
            (IrType::Rotator, "new Float:values[32][3];"),
            (IrType::Transform, "new Float:values[32][9];"),
        ];

        for (element_type, expected) in cases {
            let layout = PawnArrayLayout::new(element_type, 32).unwrap();
            assert_eq!(layout.emit_declaration("values").unwrap(), expected);
            assert_eq!(
                layout.emit_count_declaration("values").unwrap(),
                "new values_count = 0;"
            );
        }
    }

    #[test]
    fn validates_array_capacity_and_element_type() {
        assert!(PawnArrayLayout::new(IrType::Integer, 0).is_err());
        assert!(PawnArrayLayout::new(IrType::Integer, PAWN_ARRAY_MAX_CAPACITY + 1).is_err());
        assert!(PawnArrayLayout::new(IrType::Execution, 8).is_err());
        assert!(PawnArrayLayout::new(IrType::Integer, PAWN_ARRAY_MAX_CAPACITY).is_ok());
    }

    #[test]
    fn emits_bounds_guards_and_element_access() {
        let layout = PawnArrayLayout::new(IrType::Float, 64).unwrap();
        assert_eq!(
            layout.emit_index_guard("index").unwrap(),
            "((index) >= 0 && (index) < 64)"
        );
        assert_eq!(
            layout.emit_valid_index_guard("values", "index").unwrap(),
            "((index) >= 0 && (index) < values_count)"
        );
        assert_eq!(
            layout.emit_element_access("values", "index").unwrap(),
            "values[index]"
        );
        assert!(layout.emit_element_access("bad-name", "index").is_err());
        assert!(layout.emit_index_guard(" ").is_err());
    }

    #[test]
    fn emits_scalar_add_and_clear_with_capacity_guards() {
        let layout = PawnArrayLayout::new(IrType::Integer, 8).unwrap();
        assert_eq!(
            layout.emit_add_value("values", "health").unwrap(),
            "if (values_count < 8) {\n    values[values_count] = health;\n    values_count++;\n}"
        );
        assert_eq!(layout.emit_clear("values").unwrap(), "values_count = 0;");
    }

    #[test]
    fn copies_composite_values_component_by_component() {
        let vector = PawnArrayLayout::new(IrType::Vector3, 16).unwrap();
        let generated = vector
            .emit_copy_element("positions", "target", "source", "origin")
            .unwrap();
        assert!(generated.contains("positions[target][__array_component]"));
        assert!(generated.contains("source[origin][__array_component]"));
        assert!(generated.contains("__array_component < 3"));

        let transform = PawnArrayLayout::new(IrType::Transform, 16).unwrap();
        assert!(transform
            .emit_copy_element("transforms", "0", "source", "1")
            .unwrap()
            .contains("__array_component < 9"));
    }

    #[test]
    fn emits_bounded_add_unique_and_remove_operations() {
        let layout = PawnArrayLayout::new(IrType::Integer, 16).unwrap();
        let add_unique = layout.emit_add_unique("values", "candidate", "array_index", "array_found").unwrap();
        assert!(add_unique.contains("new bool:array_found = false;"));
        assert!(add_unique.contains("values[array_index] == (candidate)"));
        assert!(add_unique.contains("values_count < 16"));

        let remove = layout.emit_remove_at("values", "remove_index", "shift_index").unwrap();
        assert!(remove.contains("if ((remove_index) >= 0 && (remove_index) < values_count)"));
        assert!(remove.contains("shift_index < values_count - 1"));
        assert!(remove.contains("values[shift_index] = values[shift_index + 1]"));
        assert!(remove.contains("values_count--;"));
    }

    #[test]
    fn emits_array_get_set_length_contains_and_random_index() {
        let layout = PawnArrayLayout::new(IrType::Integer, 12).unwrap();

        assert_eq!(layout.emit_length_expression("items").unwrap(), "items_count");
        assert_eq!(
            layout.emit_is_valid_index("items", "index").unwrap(),
            "((index) >= 0 && (index) < items_count)"
        );
        assert_eq!(
            layout.emit_set_value("items", "index", "health").unwrap(),
            "if (((index) >= 0 && (index) < items_count)) {\n    items[index] = health;\n}"
        );
        assert_eq!(
            layout.emit_get_value("items", "index", "health").unwrap(),
            "if (((index) >= 0 && (index) < items_count)) {\n    health = items[index];\n}"
        );

        let contains = layout
            .emit_contains("items", "candidate", "search_index", "found")
            .unwrap();
        assert!(contains.contains("new bool:found = false;"));
        assert!(contains.contains("items[search_index] == (candidate)"));
        assert!(contains.contains("search_index < items_count"));

        let random = layout.emit_random_index("items", "random_index").unwrap();
        assert!(random.contains("if (items_count > 0)"));
        assert!(random.contains("random_index = random(items_count);"));

        // Aggregate Contains сравнивает каждый компонент, а не только первый cell.
        for (element_type, component_count) in [
            (IrType::Vector2, 2),
            (IrType::Vector3, 3),
            (IrType::Rotator, 3),
            (IrType::Transform, 9),
        ] {
            let aggregate = PawnArrayLayout::new(element_type, 12).unwrap();
            let generated = aggregate
                .emit_contains("items", "candidate", "scan_index", "found")
                .unwrap();
            assert!(generated.contains("items[scan_index][0] == candidate[0]"));
            assert!(generated.contains(&format!("items[scan_index][{}] == candidate[{}]", component_count - 1, component_count - 1)));
            assert!(generated.contains("new bool:found = false;"));
        }
    }

    #[test]
    fn emits_string_and_composite_array_mutation_with_explicit_abi() {
        let strings = PawnArrayLayout::new(IrType::String, 8).unwrap();
        let set_string = strings.emit_set_value("names", "index", "candidate").unwrap();
        assert!(set_string.contains("format(names[index], 144, \"%s\", candidate);"));

        let vector = PawnArrayLayout::new(IrType::Vector3, 8).unwrap();
        assert!(vector.emit_set_value("positions", "index", "candidate").is_err());

        let get = vector.emit_get_value("positions", "index", "position").unwrap();
        assert!(get.contains("position[__array_component]"));
        assert!(get.contains("positions[index][__array_component]"));
        assert!(get.contains("(index) < positions_count"));

        let add = vector.emit_add_from_value("positions", "candidate").unwrap();
        assert!(add.contains("positions[positions_count][__array_component]"));
        assert!(add.contains("candidate[__array_component]"));
        assert!(add.contains("positions_count < 8"));
        assert!(add.contains("positions_count++;"));

        let set = vector.emit_set_from_value("positions", "index", "candidate").unwrap();
        assert!(set.contains("positions[index][__array_component]"));
        assert!(set.contains("candidate[__array_component]"));
        assert!(set.contains("(index) < positions_count"));

        let copy = vector
            .emit_set_from_array("positions", "target", "source", "source_index")
            .unwrap();
        assert!(copy.contains("(target) < positions_count"));
        assert!(copy.contains("(source_index) < source_count"));
        assert!(copy.contains("positions[target][__array_component]"));
    }

    #[test]
    fn emits_composite_get_with_caller_reserved_component_name() {
        let vector = PawnArrayLayout::new(IrType::Vector3, 8).unwrap();
        let generated = vector.emit_get_value_with_component(
            "positions", "index", "position", "unique_component"
        ).unwrap();
        assert!(generated.contains("new unique_component"));
        assert!(generated.contains("position[unique_component]"));
        assert!(!generated.contains("new __array_component"));
    }

    #[test]
    fn emits_composite_insert_and_find_index_for_all_array_layouts() {
        let vector = PawnArrayLayout::new(IrType::Vector3, 8).unwrap();
        let insert = vector.emit_insert_from_value("positions", "index", "candidate", "shift").unwrap();
        assert!(insert.contains("positions[index][__array_component]"));
        assert!(insert.contains("candidate[__array_component]"));
        assert!(insert.contains("positions_count++"));
        let transform = PawnArrayLayout::new(IrType::Transform, 8).unwrap();
        assert!(transform.emit_insert_from_value("transforms", "index", "candidate", "shift").unwrap().contains("__array_component < 9"));
        for element_type in [IrType::Integer, IrType::Boolean, IrType::Float, IrType::String, IrType::Vector3, IrType::Vector2, IrType::Rotator, IrType::Transform] {
            let layout = PawnArrayLayout::new(element_type, 8).unwrap();
            let generated = layout.emit_find_index("items", "candidate", "found_index", "scan_index").unwrap();
            assert!(generated.contains("new found_index = -1;"));
            assert!(generated.contains("scan_index < items_count"));
        }
        let composite_swap = vector.emit_swap("positions", "left", "right", "swap_tmp").unwrap();
        assert!(composite_swap.contains("__array_swap_save_component"));
        assert!(composite_swap.contains("__array_swap_move_component"));
        assert!(composite_swap.contains("__array_swap_restore_component"));
    }

    #[test]
    fn emits_insert_swap_reverse_remove_and_shuffle_for_supported_layouts() {
        let scalar = PawnArrayLayout::new(IrType::Integer, 16).unwrap();
        let insert = scalar.emit_insert_value("items", "at", "candidate", "shift").unwrap();
        assert!(insert.contains("(at) <= items_count"));
        assert!(insert.contains("items_count < 16"));
        assert!(insert.contains("items[at] = candidate;"));

        let swap = scalar.emit_swap("items", "left", "right", "swap_tmp").unwrap();
        assert!(swap.contains("items[left] = items[right];"));
        assert!(swap.contains("items[right] = swap_tmp[0];"));

        let reverse = scalar.emit_reverse("items", "left", "right", "swap_tmp").unwrap();
        assert!(reverse.contains("left < right"));
        assert!(reverse.contains("items_count - 1"));

        let remove = scalar
            .emit_remove_value("items", "candidate", "found_index", "found", "scan")
            .unwrap();
        assert!(remove.contains("items[scan] == (candidate)"));
        assert!(remove.contains("items_count--;"));

        let shuffle = scalar
            .emit_shuffle("items", "shuffle_index", "other_index", "swap_tmp")
            .unwrap();
        assert!(shuffle.contains("random(shuffle_index + 1)"));

        let vector = PawnArrayLayout::new(IrType::Vector3, 16).unwrap();
        let unique = vector
            .emit_add_unique_value("positions", "candidate", "scan_index", "already_exists")
            .unwrap();
        assert!(unique.contains("positions[scan_index][0] == candidate[0]"));
        assert!(unique.contains("positions[scan_index][2] == candidate[2]"));

        let vector_remove = vector
            .emit_remove_value("positions", "candidate", "found_index", "found", "scan")
            .unwrap();
        assert!(vector_remove.contains("positions[scan][1] == candidate[1]"));
    }

    #[test]
    fn rejects_array_algorithm_temporary_collisions() {
        let layout = PawnArrayLayout::new(IrType::Integer, 8).unwrap();
        assert!(layout.emit_insert_value("items", "index", "value", "items").is_err());
        assert!(layout.emit_swap("items", "left", "right", "items").is_err());
        assert!(layout.emit_remove_value("items", "value", "same", "same", "shift").is_err());
        assert!(layout.emit_shuffle("items", "index", "index", "temporary").is_err());
    }

    #[test]
    fn rejects_array_temporary_identifier_collisions() {
        let layout = PawnArrayLayout::new(IrType::Integer, 8).unwrap();
        assert!(layout.emit_contains("items", "value", "items", "found").is_err());
        assert!(layout.emit_contains("items", "value", "index", "index").is_err());
        assert!(layout.emit_random_index("items", "items").is_err());
    }

    #[test]
    fn rejects_unique_for_composite_types_and_invalid_expressions() {
        let vector = PawnArrayLayout::new(IrType::Vector3, 16).unwrap();
        assert!(vector.emit_add_unique("values", "candidate", "index", "found").is_err());
        assert!(vector.emit_add_value("values", "candidate").is_err());

        let scalar = PawnArrayLayout::new(IrType::Integer, 16).unwrap();
        assert!(scalar.emit_add_value("values", " ").is_err());
        assert!(scalar.emit_remove_at("values", "index", "values").is_err());
    }
}
