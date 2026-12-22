use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::diagnostics::{Diagnostic, SourcePosition, SourceRange};
use crate::inc_parser::{index_include_dirs, parse_inc_file, IncFileInfo, IncIndex};
use crate::jobs::{BackgroundJobKind, BackgroundJobScope};
use crate::pawn::language_services::PawnCompletionItem;
use crate::pawn::lexer::TokenKind;
use crate::pawn::workspace::{
    PawnProjectIndexReport, PawnProjectIndexer, WorkspaceReferenceLocation, WorkspaceSymbol,
};
use crate::{filesystem, resource_include_dir, AppState};

/// Разбирает отдельный Pawn include-файл.
#[tauri::command]
pub fn parse_include_file(path: String, state: State<'_, AppState>) -> Result<IncFileInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state
        .inner()
        .active_project_root()?
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    let path =
        filesystem::resolve_absolute_file_path(&active_root, PathBuf::from(path).as_path(), false)?;

    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("inc"))
    {
        return Err("Ожидается файл с расширением .inc".into());
    }

    parse_inc_file(&path)
}

/// Индексирует Pawn include-директории проекта.
#[tauri::command]
pub fn index_includes(
    dirs: Vec<String>,
    app: AppHandle,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<IncIndex, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    if let Some(session_id) = session_id.as_deref() {
        state.inner().require_project_session(session_id)?;
    }

    let active_root = state.inner().active_project_root()?;
    let mut paths: Vec<PathBuf> = Vec::new();

    for dir in dirs {
        let root = active_root
            .as_ref()
            .ok_or_else(|| "Сначала открой проект".to_string())?;

        let path =
            filesystem::resolve_absolute_directory_path(root, PathBuf::from(dir).as_path(), true)?;

        if path.is_dir() && !paths.contains(&path) {
            paths.push(path);
        }
    }

    // Встроенные include приложения не принадлежат проекту,
    // поэтому добавляем их отдельно.
    if let Some(bundled) = resource_include_dir(&app) {
        paths.insert(0, bundled);
    }

    Ok(index_include_dirs(&paths))
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnCompletionDto {
    pub label: String,
    pub kind: String,
    pub detail: Option<String>,
    pub insert_text: String,
    pub is_external: bool,
}

impl From<PawnCompletionItem> for PawnCompletionDto {
    fn from(item: PawnCompletionItem) -> Self {
        Self {
            label: item.label,
            kind: format!("{:?}", item.kind),
            detail: item.detail,
            insert_text: item.insert_text,
            is_external: item.is_external,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnDefinitionDto {
    pub name: String,
    pub uri: String,
    pub range: SourceRange,
    pub is_external: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnHoverDto {
    pub name: String,
    pub contents: String,
    pub range: SourceRange,
    pub definition: Option<PawnDefinitionDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnReferenceDto {
    pub uri: String,
    pub range: SourceRange,
    pub is_declaration: bool,
    pub is_external: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnWorkspaceParameterDto {
    /// Имя параметра.
    pub name: String,

    /// Тип для построения Blueprint Data Pin.
    pub type_hint: String,

    /// Оригинальный Pawn tag.
    pub tag: Option<String>,

    /// Размерность массива.
    pub dimensions: usize,

    /// Передача параметра по ссылке.
    pub is_ref: bool,

    /// Параметр объявлен как const.
    pub is_const: bool,

    /// Variadic parameter.
    pub is_variadic: bool,

    /// Наличие значения по умолчанию.
    pub has_default: bool,
}

/// Преобразует Pawn type metadata в тип Blueprint Pin.
///
/// Оригинальный tag и размерность отдельно сохраняются в DTO.
/// type_hint используется только для построения графа.
fn pawn_visual_type_hint(tag: Option<&str>, dimensions: usize, is_variadic: bool) -> String {
    if is_variadic {
        return "varargs".to_owned();
    }

    let normalized_tag = tag.unwrap_or_default().to_ascii_lowercase();

    match normalized_tag.as_str() {
        "float" => "float".to_owned(),

        "bool" | "boolean" => "boolean".to_owned(),

        "string" | "text" => "string".to_owned(),

        "vector" | "vector3" => "vector".to_owned(),

        _ if dimensions > 0 => "string".to_owned(),

        _ => "integer".to_owned(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnWorkspaceSymbolDto {
    pub name: String,

    pub uri: String,

    /// Например Pawn(Native), Pawn(Function), Pawn(Forward), Macro.
    pub kind: String,

    pub detail: Option<String>,

    pub range: SourceRange,

    pub selection_range: SourceRange,

    pub is_external: bool,

    /// Оригинальный Pawn tag.
    pub tag: Option<String>,

    /// Размерность массива.
    pub dimensions: usize,

    /// Тип возвращаемого значения для Blueprint.
    pub return_type: String,

    /// Параметры функции / native.
    pub params: Vec<PawnWorkspaceParameterDto>,

    /// Имеет ли символ определение.
    pub is_definition: bool,
}

/// Страница символов из Pawn Include Index.
#[derive(Debug, Clone, Serialize)]
pub struct PawnWorkspaceIncludeSymbolsPageDto {
    /// Символы текущей страницы.
    pub items: Vec<PawnWorkspaceSymbolDto>,

    /// Смещение страницы.
    pub offset: usize,

    /// Размер страницы.
    pub limit: usize,

    /// Общее число найденных символов.
    pub total: usize,

    /// Есть ли следующая страница.
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnSyntaxTokenDto {
    /// Диапазон токена в UTF-16 координатах.
    pub range: SourceRange,

    /// Категория токена для CSS-подсветки.
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PawnDocumentAnalysisDto {
    /// Диагностики текущего документа.
    pub diagnostics: Vec<Diagnostic>,

    /// Токены Lexer для Syntax Highlighting.
    pub syntax_tokens: Vec<PawnSyntaxTokenDto>,
}

/// Преобразует внутренние типы Pawn Lexer в категории Frontend.
fn pawn_syntax_token_kind(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Keyword(_) => "keyword",
        TokenKind::TagName => "tag",
        TokenKind::Identifier => "identifier",
        TokenKind::Directive(_) => "directive",

        TokenKind::IntegerLiteral | TokenKind::FloatLiteral => "number",
        TokenKind::StringLiteral => "string",
        TokenKind::CharacterLiteral => "character",

        TokenKind::LineComment | TokenKind::BlockComment | TokenKind::DocComment => "comment",

        TokenKind::Operator(_) => "operator",
        TokenKind::Punctuation(_) => "punctuation",

        TokenKind::Invalid => "invalid",
        TokenKind::EndOfFile => "plain",
    }
}

fn sync_pawn_document(
    state: &AppState,
    raw_path: &str,
    source: String,
    version: i64,
) -> Result<(Arc<Mutex<PawnProjectIndexer>>, String), String> {
    let active_root = state
        .active_project_root()?
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    let path = filesystem::resolve_absolute_file_path(
        &active_root,
        PathBuf::from(raw_path).as_path(),
        false,
    )?;

    let indexer = state.pawn_workspace_indexer()?;

    let uri = {
        let mut indexer = indexer.lock().map_err(|error| error.to_string())?;

        indexer.sync_open_document(&path, source, version)?
    };

    Ok((indexer, uri))
}

/// Запускает ручную полную проверку и инкрементальное обновление Workspace.
#[tauri::command]
pub fn index_pawn_workspace(state: State<'_, AppState>) -> Result<PawnProjectIndexReport, String> {
    if state.inner().shutdown_request_pending() {
        return Err("Приложение завершает работу: индексация запрещена".to_string());
    }

    let indexer = state.inner().pawn_workspace_indexer()?;

    let mut indexer = indexer.lock().map_err(|error| error.to_string())?;

    indexer.index_project()
}

/// Ставит полную Pawn Workspace индексацию в общий Job System.
#[tauri::command]
pub fn start_pawn_workspace_index(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if state.inner().shutdown_request_pending() {
        return Err("Приложение завершает работу: индексация запрещена".to_string());
    }

    // Снимок активного индексатора создаётся под lifecycle lock.
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    let indexer = state.inner().pawn_workspace_indexer()?;
    let session_id = state
        .inner()
        .project_session_snapshot()?
        .id
        .ok_or_else(|| "Активная Project Session отсутствует".to_string())?;
    let jobs = state.inner().jobs.clone();

    jobs.spawn(
        app,
        BackgroundJobKind::PawnWorkspaceIndex,
        BackgroundJobScope::Project,
        Some(session_id),
        move |context| {
            context.report_progress(
                "indexing",
                "Сканирование Pawn-файлов и обновление Symbol/Reference Index",
                Some(0),
                None,
            );
            context.checkpoint()?;

            let report = {
                let mut indexer = indexer.lock().map_err(|error| error.to_string())?;

                indexer.index_project_with_progress(
                    || context.is_cancelled(),
                    |phase, current, total| {
                        let message = match phase {
                            "reading" => "Чтение Pawn-файлов и проверка fingerprint",
                            _ => "Обновление Semantic, Reference и Dependency Index",
                        };

                        context.report_progress(
                            phase,
                            message,
                            Some(current as u64),
                            Some(total as u64),
                        );
                    },
                )?
            };

            context.checkpoint()?;
            context.report_progress(
                "index_complete",
                "Pawn Workspace индексирован",
                Some(1),
                Some(1),
            );

            serde_json::to_value(report)
                .map_err(|error| format!("Не удалось сериализовать Pawn Index Report: {error}"))
        },
    )
}

/// Возвращает полный результат анализа Pawn-документа.
///
/// Объединяет:
/// - Diagnostics;
/// - Syntax Highlighting tokens.
///
/// Текст документа сначала синхронизируется с Workspace.
/// Поэтому команда анализирует актуальное содержимое редактора,
/// включая несохранённые изменения.
#[tauri::command]
pub fn pawn_document_analysis(
    path: String,
    source: String,
    version: i64,
    state: State<'_, AppState>,
) -> Result<PawnDocumentAnalysisDto, String> {
    let (indexer, uri) = sync_pawn_document(state.inner(), &path, source, version)?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let diagnostics = indexer.diagnostics_at(&uri);

    let syntax_tokens = indexer
        .syntax_tokens_at(&uri)
        .into_iter()
        .filter(|token| !token.is_eof())
        .map(|token| PawnSyntaxTokenDto {
            range: token.range,
            kind: pawn_syntax_token_kind(token.kind).to_string(),
        })
        .collect();

    Ok(PawnDocumentAnalysisDto {
        diagnostics,
        syntax_tokens,
    })
}

/// Автодополнение Pawn с учётом актуального текста редактора.
#[tauri::command]
pub fn pawn_document_completion(
    path: String,
    source: String,
    version: i64,
    line: u32,
    character: u32,
    prefix: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<PawnCompletionDto>, String> {
    let (indexer, uri) = sync_pawn_document(state.inner(), &path, source, version)?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let position = SourcePosition::new(line, character);

    Ok(indexer
        .completions_at(&uri, position, prefix.as_deref())
        .into_iter()
        .map(PawnCompletionDto::from)
        .collect())
}

/// Hover-информация Pawn-символа.
#[tauri::command]
pub fn pawn_document_hover(
    path: String,
    source: String,
    version: i64,
    line: u32,
    character: u32,
    state: State<'_, AppState>,
) -> Result<Option<PawnHoverDto>, String> {
    let (indexer, uri) = sync_pawn_document(state.inner(), &path, source, version)?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let Some(hover) = indexer.hover_at(&uri, SourcePosition::new(line, character)) else {
        return Ok(None);
    };

    Ok(Some(PawnHoverDto {
        name: hover.name,
        contents: hover.contents,
        range: hover.range,
        definition: hover.definition.map(|definition| PawnDefinitionDto {
            name: definition.name,
            uri: definition.uri.clone(),
            range: definition.range,
            is_external: definition.is_external,
        }),
    }))
}

/// Go to Definition по всему Workspace.
#[tauri::command]
pub fn pawn_document_definition(
    path: String,
    source: String,
    version: i64,
    line: u32,
    character: u32,
    state: State<'_, AppState>,
) -> Result<Option<PawnDefinitionDto>, String> {
    let (indexer, uri) = sync_pawn_document(state.inner(), &path, source, version)?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let Some(definition) = indexer.definition_at(&uri, SourcePosition::new(line, character)) else {
        return Ok(None);
    };

    Ok(Some(PawnDefinitionDto {
        name: definition.name,
        is_external: definition.uri != uri,
        uri: definition.uri,
        range: definition.range,
    }))
}

/// Find References по всему Workspace.
#[tauri::command]
pub fn pawn_document_references(
    path: String,
    source: String,
    version: i64,
    line: u32,
    character: u32,
    include_declaration: bool,
    state: State<'_, AppState>,
) -> Result<Vec<PawnReferenceDto>, String> {
    let (indexer, uri) = sync_pawn_document(state.inner(), &path, source, version)?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    Ok(indexer
        .references_at(
            &uri,
            SourcePosition::new(line, character),
            include_declaration,
        )
        .into_iter()
        .map(|reference: WorkspaceReferenceLocation| PawnReferenceDto {
            uri: reference.uri,
            range: reference.range,
            is_declaration: reference.is_declaration,
            is_external: reference.is_external,
        })
        .collect())
}

/// Преобразует внутренний WorkspaceSymbol в DTO Frontend.
fn pawn_workspace_symbol_to_dto(symbol: &WorkspaceSymbol) -> PawnWorkspaceSymbolDto {
    let params = symbol
        .parameters
        .iter()
        .map(|parameter| PawnWorkspaceParameterDto {
            name: parameter.name.clone(),

            type_hint: pawn_visual_type_hint(
                parameter.tag.as_deref(),
                parameter.dimensions,
                parameter.is_variadic,
            ),

            tag: parameter.tag.clone(),

            dimensions: parameter.dimensions,

            is_ref: parameter.is_reference,

            is_const: parameter.is_const,

            is_variadic: parameter.is_variadic,

            has_default: parameter.has_default,
        })
        .collect();

    PawnWorkspaceSymbolDto {
        name: symbol.name.clone(),
        uri: symbol.uri.clone(),
        kind: format!("{:?}", symbol.kind),
        detail: symbol.detail.clone(),
        range: symbol.range,
        selection_range: symbol.selection_range,
        is_external: symbol.is_external,
        tag: symbol.tag.clone(),
        dimensions: symbol.dimensions,

        return_type: pawn_visual_type_hint(symbol.tag.as_deref(), symbol.dimensions, false),

        params,
        is_definition: symbol.is_definition,
    }
}

/// Общий поиск символов Pawn Workspace.
///
/// Сохраняет прежний контракт для IntelliSense и Pawn Editor.
#[tauri::command]
pub fn pawn_workspace_search_symbols(
    query: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<PawnWorkspaceSymbolDto>, String> {
    let indexer = state.inner().pawn_workspace_indexer()?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let limit = limit.unwrap_or(100).clamp(1, 1000);

    Ok(indexer
        .search_symbols(&query, limit)
        .iter()
        .map(pawn_workspace_symbol_to_dto)
        .collect())
}

/// Постраничный поиск всех символов Pawn .inc.
///
/// Включает:
/// - рекурсивные Include;
/// - самостоятельные .inc проекта;
/// - встроенные .inc приложения;
/// - Native, Function, Forward, Variable и Macro.
///
/// limit ограничен 500 элементов на один запрос.
#[tauri::command]
pub fn pawn_workspace_search_include_symbols(
    query: String,
    offset: Option<usize>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<PawnWorkspaceIncludeSymbolsPageDto, String> {
    let indexer = state.inner().pawn_workspace_indexer()?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let offset = offset.unwrap_or(0);

    let limit = limit.unwrap_or(250).clamp(1, 500);

    let (symbols, total) = indexer.search_include_symbols(&query, offset, limit);

    let items = symbols
        .iter()
        .map(pawn_workspace_symbol_to_dto)
        .collect::<Vec<_>>();

    let next_offset = offset.saturating_add(items.len());

    Ok(PawnWorkspaceIncludeSymbolsPageDto {
        items,
        offset,
        limit,
        total,
        has_more: next_offset < total,
    })
}

/// Постраничный поиск вызываемых Pawn-функций из .inc.
///
/// В отличие от общего Include поиска:
/// - Native;
/// - Function;
/// - Forward.
///
/// Фильтрация выполняется в Rust до пагинации.
/// Поэтому Frontend не теряет функции среди первых 250 переменных,
/// макросов и констант.
#[tauri::command]
pub fn pawn_workspace_search_include_callable_symbols(
    query: String,
    offset: Option<usize>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<PawnWorkspaceIncludeSymbolsPageDto, String> {
    let indexer = state.inner().pawn_workspace_indexer()?;

    let indexer = indexer.lock().map_err(|error| error.to_string())?;

    let offset = offset.unwrap_or(0);

    let limit = limit.unwrap_or(250).clamp(1, 500);

    let (symbols, total) = indexer.search_include_callable_symbols(&query, offset, limit);

    let items = symbols
        .iter()
        .map(pawn_workspace_symbol_to_dto)
        .collect::<Vec<_>>();

    let next_offset = offset.saturating_add(items.len());

    Ok(PawnWorkspaceIncludeSymbolsPageDto {
        items,
        offset,
        limit,
        total,
        has_more: next_offset < total,
    })
}

/// Открывает Pawn-документ в текущем Workspace.
///
/// Передаёт текст редактора в Workspace и регистрирует его версию.
/// Повторный вызов с той же версией и тем же текстом безопасен.
#[tauri::command]
pub fn pawn_document_open(
    path: String,
    source: String,
    version: i64,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let (_indexer, uri) = sync_pawn_document(state.inner(), &path, source, version)?;

    Ok(uri)
}

/// Закрывает документ редактора и возвращает его к содержимому на диске.
#[tauri::command]
pub fn pawn_document_close(path: String, state: State<'_, AppState>) -> Result<(), String> {
    let indexer = state.inner().pawn_workspace_indexer()?;

    let mut indexer = indexer.lock().map_err(|error| error.to_string())?;

    indexer.close_open_document(&path)
}


// ============================================================================
// PAWN DEBUGGER API
// ============================================================================

use crate::pawn::debugger::{
    Breakpoint, DebugSessionSnapshot, ExecutionCommand, RuntimeCapabilities, RuntimeKind,
    RuntimeAdapter, UnavailableRuntimeAdapter, WatchExpression,
};

/// Создаёт новую Pawn Debug Session выбранного runtime-типа.
#[tauri::command]
pub async fn pawn_debug_create_session(
    session_id: String,
    runtime: RuntimeKind,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.create_session(session_id, runtime)
}

/// Возвращает snapshot конкретной Debug Session.
#[tauri::command]
pub async fn pawn_debug_get_session(
    session_id: String,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    let debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.snapshot(&session_id)
}

/// Возвращает все Debug Sessions.
#[tauri::command]
pub async fn pawn_debug_list_sessions(
    state: State<'_, AppState>,
) -> Result<Vec<DebugSessionSnapshot>, String> {
    let debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    Ok(debugger.list_sessions())
}

/// Удаляет только завершённую Debug Session.
#[tauri::command]
pub async fn pawn_debug_remove_session(
    session_id: String,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    {
        let mut adapters = state.inner().pawn_runtime_adapters.lock().map_err(|error| error.to_string())?;
        if adapters.is_attached(&session_id) {
            adapters.detach(&session_id)?;
        }
    }
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.remove_session(&session_id)
}

/// Подключает runtime adapter к конкретной Debug Session.
/// При отсутствии реальной VM/bridge фабрика вернёт честную ошибку, не меняя session.
#[tauri::command]
pub async fn pawn_debug_attach_runtime(
    session_id: String,
    state: State<'_, AppState>,
) -> Result<RuntimeCapabilities, String> {
    let snapshot = {
        let debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
        debugger.snapshot(&session_id)?
    };
    let capabilities = {
        let mut adapters = state.inner().pawn_runtime_adapters.lock().map_err(|error| error.to_string())?;
        adapters.attach_available(&session_id, snapshot.runtime)?
    };
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.with_session(&session_id, |session| {
        session.set_adapter_attached(true);
        Ok(())
    })?;
    Ok(capabilities)
}

/// Передаёт команду уже подключённому runtime adapter.
#[tauri::command]
pub async fn pawn_debug_execute(
    session_id: String,
    command: ExecutionCommand,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut adapters = state.inner().pawn_runtime_adapters.lock().map_err(|error| error.to_string())?;
    adapters.execute(&session_id, command)
}

/// Отключает runtime adapter, сохраняя его при ошибке detach для безопасного retry.
#[tauri::command]
pub async fn pawn_debug_detach_runtime(
    session_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    {
        let mut adapters = state.inner().pawn_runtime_adapters.lock().map_err(|error| error.to_string())?;
        adapters.detach(&session_id)?;
    }
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.with_session(&session_id, |session| {
        session.set_adapter_attached(false);
        Ok(())
    })
}

/// Возвращает реальные возможности выбранного runtime adapter.
#[tauri::command]
pub async fn pawn_debug_runtime_capabilities(
    runtime: RuntimeKind,
) -> Result<RuntimeCapabilities, String> {
    let adapter = match runtime {
        RuntimeKind::LocalAmx => UnavailableRuntimeAdapter::local_amx(),
        RuntimeKind::SampServer => UnavailableRuntimeAdapter::samp_server(),
    };
    Ok(adapter.capabilities())
}

/// Добавляет или обновляет breakpoint в Debug Session.
#[tauri::command]
pub async fn pawn_debug_upsert_breakpoint(
    session_id: String,
    breakpoint: Breakpoint,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.with_session(&session_id, |session| {
        session.upsert_breakpoint(breakpoint)?;
        Ok(())
    })?;
    debugger.snapshot(&session_id)
}

/// Удаляет breakpoint по его идентификатору.
#[tauri::command]
pub async fn pawn_debug_remove_breakpoint(
    session_id: String,
    breakpoint_id: String,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.with_session(&session_id, |session| {
        if !session.remove_breakpoint(&breakpoint_id) {
            return Err(format!("Breakpoint {breakpoint_id} не найден"));
        }
        Ok(())
    })?;
    debugger.snapshot(&session_id)
}

/// Добавляет или обновляет Watch Expression.
#[tauri::command]
pub async fn pawn_debug_upsert_watch(
    session_id: String,
    watch: WatchExpression,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.with_session(&session_id, |session| session.upsert_watch(watch))?;
    debugger.snapshot(&session_id)
}

/// Удаляет Watch Expression.
#[tauri::command]
pub async fn pawn_debug_remove_watch(
    session_id: String,
    watch_id: String,
    state: State<'_, AppState>,
) -> Result<DebugSessionSnapshot, String> {
    let mut debugger = state.inner().pawn_debugger.lock().map_err(|error| error.to_string())?;
    debugger.with_session(&session_id, |session| {
        if !session.remove_watch(&watch_id) {
            return Err(format!("Watch {watch_id} не найден"));
        }
        Ok(())
    })?;
    debugger.snapshot(&session_id)
}
