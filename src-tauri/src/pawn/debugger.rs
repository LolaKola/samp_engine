//! Единое ядро Pawn Debugger.
//!
//! Модуль не притворяется runtime-интерпретатором: выполнение Pawn-кода
//! делегируется адаптеру. Здесь находятся жизненный цикл сессии,
//! breakpoints, стек, переменные, watches и общий контракт управления.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

pub const MAX_DEBUG_SESSIONS: usize = 32;
pub const MAX_BREAKPOINTS_PER_SESSION: usize = 4_096;
pub const MAX_WATCHES_PER_SESSION: usize = 256;
pub const MAX_DEBUG_EVENTS: usize = 10_000;
pub const MAX_DEBUG_TEXT_BYTES: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    LocalAmx,
    SampServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Created,
    Starting,
    Running,
    Paused,
    Stopping,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionCommand {
    Continue,
    Pause,
    StepInto,
    StepOver,
    StepOut,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceLocation {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

impl SourceLocation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text("путь исходника", &self.file, 4_096)?;
        if self.line == 0 {
            return Err("Строка breakpoint должна начинаться с 1".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakpoint {
    pub id: String,
    pub location: SourceLocation,
    pub enabled: bool,
    pub condition: Option<String>,
    pub hit_condition: Option<u64>,
    pub hit_count: u64,
    pub log_message: Option<String>,
}

impl Breakpoint {
    pub fn validate(&self) -> Result<(), String> {
        validate_text("идентификатор breakpoint", &self.id, 128)?;
        self.location.validate()?;
        if let Some(condition) = &self.condition {
            validate_text("условие breakpoint", condition, MAX_DEBUG_TEXT_BYTES)?;
        }
        if let Some(message) = &self.log_message {
            validate_text("log message breakpoint", message, MAX_DEBUG_TEXT_BYTES)?;
        }
        if self.hit_condition == Some(0) {
            return Err("Hit condition должен быть больше нуля".into());
        }
        Ok(())
    }

    /// Увеличивает hit count и возвращает true, когда breakpoint должен остановить runtime.
    /// Вычисление condition выполняет runtime-адаптер, потому что только он знает
    /// текущий контекст переменных и семантику Pawn.
    pub fn record_hit(&mut self, condition_matches: bool) -> bool {
        self.hit_count = self.hit_count.saturating_add(1);
        self.enabled
            && condition_matches
            && self.hit_condition.map_or(true, |expected| self.hit_count >= expected)
            && self.log_message.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugVariable {
    pub name: String,
    pub value: String,
    pub type_name: String,
    pub evaluate_name: Option<String>,
    pub variables_reference: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackFrame {
    pub id: u64,
    pub name: String,
    pub location: Option<SourceLocation>,
    pub module: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchExpression {
    pub id: String,
    pub expression: String,
    pub value: Option<String>,
    pub type_name: Option<String>,
    pub error: Option<String>,
}

impl WatchExpression {
    pub fn validate(&self) -> Result<(), String> {
        validate_text("идентификатор watch", &self.id, 128)?;
        validate_text("watch expression", &self.expression, MAX_DEBUG_TEXT_BYTES)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugEventKind {
    SessionCreated,
    SessionStarted,
    SessionPaused,
    SessionResumed,
    BreakpointChanged,
    BreakpointHit,
    StepCompleted,
    RuntimeOutput,
    RuntimeError,
    SessionStopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugEvent {
    pub sequence: u64,
    pub kind: DebugEventKind,
    pub message: Option<String>,
    pub location: Option<SourceLocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeCapabilities {
    pub can_launch: bool,
    pub can_attach: bool,
    pub can_pause: bool,
    pub can_step: bool,
    pub supports_breakpoints: bool,
    pub supports_conditional_breakpoints: bool,
    pub supports_watch_evaluation: bool,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugSessionSnapshot {
    pub id: String,
    pub runtime: RuntimeKind,
    pub status: SessionStatus,
    pub breakpoints: Vec<Breakpoint>,
    pub stack: Vec<StackFrame>,
    pub variables: Vec<DebugVariable>,
    pub watches: Vec<WatchExpression>,
    pub events: Vec<DebugEvent>,
    pub adapter_attached: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DebugSession {
    id: String,
    runtime: RuntimeKind,
    status: SessionStatus,
    breakpoints: BTreeMap<String, Breakpoint>,
    stack: Vec<StackFrame>,
    variables: Vec<DebugVariable>,
    watches: BTreeMap<String, WatchExpression>,
    events: Vec<DebugEvent>,
    next_sequence: u64,
    adapter_attached: bool,
    last_error: Option<String>,
}

impl DebugSession {
    pub fn new(id: impl Into<String>, runtime: RuntimeKind) -> Result<Self, String> {
        let id = id.into();
        validate_text("идентификатор debug session", &id, 128)?;
        let mut session = Self {
            id,
            runtime,
            status: SessionStatus::Created,
            breakpoints: BTreeMap::new(),
            stack: Vec::new(),
            variables: Vec::new(),
            watches: BTreeMap::new(),
            events: Vec::new(),
            next_sequence: 1,
            adapter_attached: false,
            last_error: None,
        };
        session.push_event(DebugEventKind::SessionCreated, None, None);
        Ok(session)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn runtime(&self) -> RuntimeKind {
        self.runtime
    }

    pub fn status(&self) -> SessionStatus {
        self.status
    }

    pub fn begin_start(&mut self) -> Result<(), String> {
        self.require_status(SessionStatus::Created, "Запуск разрешён только для новой сессии")?;
        self.status = SessionStatus::Starting;
        Ok(())
    }

    pub fn mark_running(&mut self) -> Result<(), String> {
        if self.status != SessionStatus::Starting && self.status != SessionStatus::Paused {
            return Err("Runtime можно перевести в Running только из Starting или Paused".into());
        }
        let was_paused = self.status == SessionStatus::Paused;
        self.status = SessionStatus::Running;
        self.push_event(
            if was_paused { DebugEventKind::SessionResumed } else { DebugEventKind::SessionStarted },
            None,
            None,
        );
        Ok(())
    }

    pub fn mark_paused(&mut self, location: Option<SourceLocation>) -> Result<(), String> {
        self.require_status(SessionStatus::Running, "Пауза разрешена только во время выполнения")?;
        self.status = SessionStatus::Paused;
        self.push_event(DebugEventKind::SessionPaused, None, location);
        Ok(())
    }

    pub fn begin_stop(&mut self) -> Result<(), String> {
        match self.status {
            SessionStatus::Created | SessionStatus::Starting | SessionStatus::Running | SessionStatus::Paused => {
                self.status = SessionStatus::Stopping;
                Ok(())
            }
            SessionStatus::Stopping | SessionStatus::Stopped => Ok(()),
            SessionStatus::Failed => Err("Нельзя штатно остановить завершившуюся ошибкой сессию".into()),
        }
    }

    pub fn mark_stopped(&mut self) -> Result<(), String> {
        if self.status != SessionStatus::Stopping {
            return Err("Сессия должна перейти в Stopping перед завершением".into());
        }
        self.status = SessionStatus::Stopped;
        self.adapter_attached = false;
        self.push_event(DebugEventKind::SessionStopped, None, None);
        Ok(())
    }

    pub fn mark_failed(&mut self, error: impl Into<String>) {
        let error = error.into();
        self.status = SessionStatus::Failed;
        self.adapter_attached = false;
        self.last_error = Some(error.clone());
        self.push_event(DebugEventKind::RuntimeError, Some(error), None);
    }

    pub fn set_adapter_attached(&mut self, attached: bool) {
        self.adapter_attached = attached;
    }

    pub fn upsert_breakpoint(&mut self, breakpoint: Breakpoint) -> Result<(), String> {
        breakpoint.validate()?;
        if !self.breakpoints.contains_key(&breakpoint.id)
            && self.breakpoints.len() >= MAX_BREAKPOINTS_PER_SESSION
        {
            return Err("Достигнут лимит breakpoints для debug session".into());
        }
        let id = breakpoint.id.clone();
        self.breakpoints.insert(id.clone(), breakpoint);
        self.push_event(DebugEventKind::BreakpointChanged, Some(id), None);
        Ok(())
    }

    pub fn remove_breakpoint(&mut self, id: &str) -> bool {
        let removed = self.breakpoints.remove(id).is_some();
        if removed {
            self.push_event(DebugEventKind::BreakpointChanged, Some(id.to_owned()), None);
        }
        removed
    }

    pub fn record_breakpoint_hit(
        &mut self,
        id: &str,
        condition_matches: bool,
    ) -> Result<bool, String> {
        let breakpoint = self.breakpoints.get_mut(id)
            .ok_or_else(|| format!("Breakpoint {id} не найден"))?;
        let should_pause = breakpoint.record_hit(condition_matches);
        if should_pause {
            let location = Some(breakpoint.location.clone());
            self.push_event(DebugEventKind::BreakpointHit, Some(id.to_owned()), location);
        }
        Ok(should_pause)
    }

    pub fn set_stack(&mut self, stack: Vec<StackFrame>) {
        self.stack = stack;
    }

    pub fn set_variables(&mut self, variables: Vec<DebugVariable>) {
        self.variables = variables;
    }

    pub fn upsert_watch(&mut self, watch: WatchExpression) -> Result<(), String> {
        watch.validate()?;
        if !self.watches.contains_key(&watch.id) && self.watches.len() >= MAX_WATCHES_PER_SESSION {
            return Err("Достигнут лимит watch expressions для debug session".into());
        }
        self.watches.insert(watch.id.clone(), watch);
        Ok(())
    }

    pub fn remove_watch(&mut self, id: &str) -> bool {
        self.watches.remove(id).is_some()
    }

    pub fn update_watch_result(
        &mut self,
        id: &str,
        value: Result<(String, String), String>,
    ) -> Result<(), String> {
        let watch = self.watches.get_mut(id)
            .ok_or_else(|| format!("Watch {id} не найден"))?;
        match value {
            Ok((value, type_name)) => {
                watch.value = Some(value);
                watch.type_name = Some(type_name);
                watch.error = None;
            }
            Err(error) => {
                watch.value = None;
                watch.type_name = None;
                watch.error = Some(error);
            }
        }
        Ok(())
    }

    pub fn snapshot(&self) -> DebugSessionSnapshot {
        DebugSessionSnapshot {
            id: self.id.clone(),
            runtime: self.runtime,
            status: self.status,
            breakpoints: self.breakpoints.values().cloned().collect(),
            stack: self.stack.clone(),
            variables: self.variables.clone(),
            watches: self.watches.values().cloned().collect(),
            events: self.events.clone(),
            adapter_attached: self.adapter_attached,
            last_error: self.last_error.clone(),
        }
    }

    fn require_status(&self, expected: SessionStatus, message: &str) -> Result<(), String> {
        if self.status == expected { Ok(()) } else { Err(message.into()) }
    }

    fn push_event(
        &mut self,
        kind: DebugEventKind,
        message: Option<String>,
        location: Option<SourceLocation>,
    ) {
        let event = DebugEvent { sequence: self.next_sequence, kind, message, location };
        self.next_sequence = self.next_sequence.saturating_add(1);
        if self.events.len() == MAX_DEBUG_EVENTS {
            self.events.remove(0);
        }
        self.events.push(event);
    }
}

#[derive(Debug, Default)]
pub struct DebuggerManager {
    sessions: HashMap<String, DebugSession>,
}

impl DebuggerManager {
    pub fn create_session(
        &mut self,
        id: impl Into<String>,
        runtime: RuntimeKind,
    ) -> Result<DebugSessionSnapshot, String> {
        let id = id.into();
        if self.sessions.contains_key(&id) {
            return Err(format!("Debug session {id} уже существует"));
        }
        if self.sessions.len() >= MAX_DEBUG_SESSIONS {
            return Err("Достигнут лимит активных debug sessions".into());
        }
        let session = DebugSession::new(id.clone(), runtime)?;
        let snapshot = session.snapshot();
        self.sessions.insert(id, session);
        Ok(snapshot)
    }

    pub fn with_session<T>(
        &mut self,
        id: &str,
        operation: impl FnOnce(&mut DebugSession) -> Result<T, String>,
    ) -> Result<T, String> {
        let session = self.sessions.get_mut(id)
            .ok_or_else(|| format!("Debug session {id} не найдена"))?;
        operation(session)
    }

    pub fn snapshot(&self, id: &str) -> Result<DebugSessionSnapshot, String> {
        self.sessions.get(id)
            .map(DebugSession::snapshot)
            .ok_or_else(|| format!("Debug session {id} не найдена"))
    }

    pub fn remove_session(&mut self, id: &str) -> Result<DebugSessionSnapshot, String> {
        let session = self.sessions.remove(id)
            .ok_or_else(|| format!("Debug session {id} не найдена"))?;
        if !matches!(session.status(), SessionStatus::Stopped | SessionStatus::Failed | SessionStatus::Created) {
            self.sessions.insert(id.to_owned(), session);
            return Err("Перед удалением активную сессию необходимо остановить".into());
        }
        Ok(session.snapshot())
    }

    pub fn list_sessions(&self) -> Vec<DebugSessionSnapshot> {
        self.sessions.values().map(DebugSession::snapshot).collect()
    }
}

/// Контракт runtime-адаптера. Адаптер обязан реализовать реальные операции
/// управления процессом/VM и отдавать фактические runtime snapshots.
pub trait RuntimeAdapter: Send {
    fn kind(&self) -> RuntimeKind;
    fn capabilities(&self) -> RuntimeCapabilities;
    fn attach(&mut self, session_id: &str) -> Result<(), String>;
    fn execute(&mut self, command: ExecutionCommand) -> Result<(), String>;
    fn detach(&mut self) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterAvailability {
    BackendNotIntegrated,
}

/// Явное описание неподдерживаемого runtime вместо фиктивной реализации.
/// Используется до подключения AMX instrumentation или server debug bridge.
#[derive(Debug)]
pub struct UnavailableRuntimeAdapter {
    kind: RuntimeKind,
    availability: AdapterAvailability,
}

impl UnavailableRuntimeAdapter {
    pub fn local_amx() -> Self {
        Self { kind: RuntimeKind::LocalAmx, availability: AdapterAvailability::BackendNotIntegrated }
    }

    pub fn samp_server() -> Self {
        Self { kind: RuntimeKind::SampServer, availability: AdapterAvailability::BackendNotIntegrated }
    }
}

impl RuntimeAdapter for UnavailableRuntimeAdapter {
    fn kind(&self) -> RuntimeKind { self.kind }

    fn capabilities(&self) -> RuntimeCapabilities {
        let description = match (self.kind, self.availability) {
            (RuntimeKind::LocalAmx, AdapterAvailability::BackendNotIntegrated) =>
                "Local AMX execution/debug backend ещё не подключён".to_owned(),
            (RuntimeKind::SampServer, AdapterAvailability::BackendNotIntegrated) =>
                "SA-MP runtime debug bridge ещё не подключён; server.log не предоставляет управление исполнением".to_owned(),
        };
        RuntimeCapabilities {
            can_launch: false,
            can_attach: false,
            can_pause: false,
            can_step: false,
            supports_breakpoints: false,
            supports_conditional_breakpoints: false,
            supports_watch_evaluation: false,
            description,
        }
    }

    fn attach(&mut self, _session_id: &str) -> Result<(), String> {
        Err(self.capabilities().description)
    }

    fn execute(&mut self, _command: ExecutionCommand) -> Result<(), String> {
        Err(self.capabilities().description)
    }

    fn detach(&mut self) -> Result<(), String> {
        Err(self.capabilities().description)
    }
}

fn validate_text(label: &str, value: &str, max_bytes: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{label} не может быть пустым"));
    }
    if value.len() > max_bytes {
        return Err(format!("{label} превышает лимит {max_bytes} байт"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn breakpoint(id: &str) -> Breakpoint {
        Breakpoint {
            id: id.into(),
            location: SourceLocation { file: "gamemode.pwn".into(), line: 12, column: 1 },
            enabled: true,
            condition: None,
            hit_condition: None,
            hit_count: 0,
            log_message: None,
        }
    }

    #[test]
    fn session_lifecycle_rejects_invalid_transitions() {
        let mut session = DebugSession::new("debug-1", RuntimeKind::LocalAmx).expect("valid session");
        assert!(session.mark_paused(None).is_err());
        session.begin_start().expect("start transition");
        session.mark_running().expect("runtime started");
        session.mark_paused(None).expect("pause transition");
        session.mark_running().expect("resume transition");
        session.begin_stop().expect("stop transition");
        session.mark_stopped().expect("stopped");
        assert_eq!(session.status(), SessionStatus::Stopped);
    }

    #[test]
    fn breakpoint_hit_condition_is_counted() {
        let mut session = DebugSession::new("debug-2", RuntimeKind::LocalAmx).expect("valid session");
        let mut item = breakpoint("bp-1");
        item.hit_condition = Some(2);
        session.upsert_breakpoint(item).expect("valid breakpoint");
        assert!(!session.record_breakpoint_hit("bp-1", true).expect("first hit"));
        assert!(session.record_breakpoint_hit("bp-1", true).expect("second hit"));
        assert_eq!(session.snapshot().breakpoints[0].hit_count, 2);
    }

    #[test]
    fn disabled_breakpoint_does_not_pause() {
        let mut session = DebugSession::new("debug-3", RuntimeKind::LocalAmx).expect("valid session");
        let mut item = breakpoint("bp-2");
        item.enabled = false;
        session.upsert_breakpoint(item).expect("valid breakpoint");
        assert!(!session.record_breakpoint_hit("bp-2", true).expect("disabled hit"));
    }

    #[test]
    fn manager_rejects_duplicate_session_ids() {
        let mut manager = DebuggerManager::default();
        manager.create_session("same", RuntimeKind::LocalAmx).expect("created");
        assert!(manager.create_session("same", RuntimeKind::SampServer).is_err());
    }

    #[test]
    fn watch_results_replace_previous_error() {
        let mut session = DebugSession::new("debug-4", RuntimeKind::SampServer).expect("valid session");
        session.upsert_watch(WatchExpression {
            id: "watch-1".into(),
            expression: "playerid".into(),
            value: None,
            type_name: None,
            error: None,
        }).expect("valid watch");
        session.update_watch_result("watch-1", Err("variable not found".into())).expect("update error");
        session.update_watch_result("watch-1", Ok(("42".into(), "integer".into()))).expect("update value");
        let snapshot = session.snapshot();
        assert_eq!(snapshot.watches[0].value.as_deref(), Some("42"));
        assert!(snapshot.watches[0].error.is_none());
    }

    #[test]
    fn unavailable_adapter_reports_missing_runtime_honestly() {
        let mut adapter = UnavailableRuntimeAdapter::samp_server();
        assert!(!adapter.capabilities().can_attach);
        assert!(adapter.capabilities().description.contains("server.log"));
        assert!(adapter.attach("debug-5").is_err());
    }
}
