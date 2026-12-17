use std::collections::{BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::visual::compiler::ir::OperationId;

/// Ограничиваем историю трассировки для защиты памяти при долгих сессиях.
pub const MAX_DEBUG_TRACE_EVENTS: usize = 20_000;

/// Точка останова хранит исходные Graph и Node ID, а не адрес Pawn-кода.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintBreakpoint {
    pub graph_id: String,
    pub node_id: String,
    #[serde(default = "breakpoint_enabled_by_default")]
    pub enabled: bool,
}

fn breakpoint_enabled_by_default() -> bool {
    true
}

impl BlueprintBreakpoint {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.graph_id.trim().is_empty() || self.graph_id.len() > 128 {
            return Err("Invalid breakpoint graph_id");
        }
        if self.node_id.trim().is_empty() || self.node_id.len() > 128 {
            return Err("Invalid breakpoint node_id");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugTraceKind {
    SessionStarted,
    NodeEntered,
    NodeCompleted,
    BreakpointHit,
    StepPaused,
    RuntimeError,
    SessionStopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugTraceEvent {
    pub sequence: u64,
    pub kind: DebugTraceKind,
    pub operation: Option<OperationId>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugSessionStatus {
    Ready,
    Running,
    Paused,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintBreakpointKey {
    pub graph_id: String,
    pub node_id: String,
}

/// Контекст отладочной сессии, связанный с идентификаторами Visual IR.
///
/// Runtime VM будет вызывать record_operation перед/после выполнения IR-операций.
/// Это сохраняет SourceMap identity и не привязывает debugger к Pawn line numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintDebugSession {
    pub id: String,
    pub status: DebugSessionStatus,
    pub breakpoints: BTreeSet<BlueprintBreakpointKey>,
    pub trace: VecDeque<DebugTraceEvent>,
    pub next_sequence: u64,
    pub pause_on_next_operation: bool,
    /// Операция, на которой сессия остановилась из-за breakpoint.
    #[serde(default)]
    pub paused_operation: Option<BlueprintBreakpointKey>,
    /// Однократный пропуск breakpoint после Resume / Step.
    #[serde(default)]
    pub skip_breakpoint_once: Option<BlueprintBreakpointKey>,
}

impl BlueprintDebugSession {
    pub fn new(id: impl Into<String>) -> Result<Self, &'static str> {
        let id = id.into();
        if id.trim().is_empty() || id.len() > 128 {
            return Err("Invalid debugger session id");
        }

        Ok(Self {
            id,
            status: DebugSessionStatus::Ready,
            breakpoints: BTreeSet::new(),
            trace: VecDeque::new(),
            next_sequence: 1,
            pause_on_next_operation: false,
            paused_operation: None,
            skip_breakpoint_once: None,
        })
    }

    pub fn set_breakpoint(&mut self, breakpoint: BlueprintBreakpoint) -> Result<(), &'static str> {
        breakpoint.validate()?;
        let key = BlueprintBreakpointKey {
            graph_id: breakpoint.graph_id,
            node_id: breakpoint.node_id,
        };

        if breakpoint.enabled {
            self.breakpoints.insert(key);
        } else {
            self.breakpoints.remove(&key);
        }
        Ok(())
    }

    pub fn has_breakpoint(&self, graph_id: &str, node_id: &str) -> bool {
        self.breakpoints.contains(&BlueprintBreakpointKey {
            graph_id: graph_id.to_owned(),
            node_id: node_id.to_owned(),
        })
    }

    pub fn start(&mut self) -> Result<(), &'static str> {
        if self.status != DebugSessionStatus::Ready {
            return Err("Debugger session can only start from Ready");
        }
        self.status = DebugSessionStatus::Running;
        self.push_event(DebugTraceKind::SessionStarted, None, None);
        Ok(())
    }

    pub fn pause(&mut self, message: Option<String>) -> Result<(), &'static str> {
        if self.status != DebugSessionStatus::Running {
            return Err("Only a running debugger session can pause");
        }
        self.status = DebugSessionStatus::Paused;
        self.push_event(DebugTraceKind::StepPaused, None, message);
        Ok(())
    }

    pub fn resume(&mut self) -> Result<(), &'static str> {
        if self.status != DebugSessionStatus::Paused {
            return Err("Only a paused debugger session can resume");
        }
        self.pause_on_next_operation = false;
        self.skip_breakpoint_once = self.paused_operation.take();
        self.status = DebugSessionStatus::Running;
        Ok(())
    }

    pub fn step_once(&mut self) -> Result<(), &'static str> {
        if self.status != DebugSessionStatus::Paused {
            return Err("Single-step requires a paused debugger session");
        }
        self.pause_on_next_operation = true;
        self.skip_breakpoint_once = self.paused_operation.take();
        self.status = DebugSessionStatus::Running;
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), &'static str> {
        if matches!(self.status, DebugSessionStatus::Stopped | DebugSessionStatus::Failed) {
            return Err("Debugger session is already finished");
        }
        self.status = DebugSessionStatus::Stopped;
        self.push_event(DebugTraceKind::SessionStopped, None, None);
        Ok(())
    }

    /// Регистрирует операцию IR и сообщает Runtime VM, нужно ли остановиться.
    pub fn record_operation(
        &mut self,
        operation: OperationId,
        completed: bool,
    ) -> Result<bool, &'static str> {
        if self.status != DebugSessionStatus::Running {
            return Err("Cannot record an operation while debugger is not running");
        }

        let key = BlueprintBreakpointKey {
            graph_id: operation.graph_id.clone(),
            node_id: operation.node_id.clone(),
        };
        // После Resume/Step пропускаем ровно одно повторное посещение той же ноды.
        let skip_current_breakpoint = self.skip_breakpoint_once.as_ref() == Some(&key);
        // Пропуск действует на всю операцию: вход и завершение, а не на один callback.
        if skip_current_breakpoint && completed {
            self.skip_breakpoint_once = None;
        }
        let hit_breakpoint = !completed && !skip_current_breakpoint && self.breakpoints.contains(&key);
        // Single-step останавливается после завершения операции, а не до её исполнения.
        let step_pause = self.pause_on_next_operation && completed;
        let kind = if hit_breakpoint {
            DebugTraceKind::BreakpointHit
        } else if step_pause {
            DebugTraceKind::StepPaused
        } else if completed {
            DebugTraceKind::NodeCompleted
        } else {
            DebugTraceKind::NodeEntered
        };

        self.push_event(kind, Some(operation), None);

        if hit_breakpoint || step_pause {
            self.pause_on_next_operation = false;
            self.paused_operation = Some(key);
            self.status = DebugSessionStatus::Paused;
        }

        Ok(hit_breakpoint || step_pause)
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.status = DebugSessionStatus::Failed;
        self.push_event(DebugTraceKind::RuntimeError, None, Some(message.into()));
    }

    fn push_event(
        &mut self,
        kind: DebugTraceKind,
        operation: Option<OperationId>,
        message: Option<String>,
    ) {
        let event = DebugTraceEvent {
            sequence: self.next_sequence,
            kind,
            operation,
            message,
        };
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.trace.push_back(event);

        while self.trace.len() > MAX_DEBUG_TRACE_EVENTS {
            self.trace.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BlueprintBreakpoint, BlueprintDebugSession, DebugSessionStatus, DebugTraceKind,
        MAX_DEBUG_TRACE_EVENTS,
    };
    use crate::visual::compiler::ir::OperationId;

    fn operation(graph_id: &str, node_id: &str) -> OperationId {
        OperationId {
            graph_id: graph_id.to_owned(),
            node_id: node_id.to_owned(),
            ordinal: 0,
        }
    }

    #[test]
    fn breakpoint_pauses_on_matching_graph_and_node() {
        let mut session = BlueprintDebugSession::new("debug-1").expect("valid session");
        session
            .set_breakpoint(BlueprintBreakpoint {
                graph_id: "eventGraph".into(),
                node_id: "node_add".into(),
                enabled: true,
            })
            .expect("valid breakpoint");
        session.start().expect("start session");

        assert!(session
            .record_operation(operation("eventGraph", "node_add"), false)
            .expect("record operation"));
        assert_eq!(session.status, DebugSessionStatus::Paused);
        assert_eq!(
            session.trace.back().map(|event| &event.kind),
            Some(&DebugTraceKind::BreakpointHit)
        );
    }

    #[test]
    fn resume_skips_the_breakpointed_operation_once() {
        let mut session = BlueprintDebugSession::new("debug-resume-breakpoint").expect("valid session");
        session.set_breakpoint(BlueprintBreakpoint {
            graph_id: "eventGraph".into(),
            node_id: "node_pause".into(),
            enabled: true,
        }).expect("valid breakpoint");
        session.start().expect("start session");
        assert!(session.record_operation(operation("eventGraph", "node_pause"), false).expect("hit breakpoint"));
        session.resume().expect("resume session");
        assert!(!session.record_operation(operation("eventGraph", "node_pause"), false).expect("skip same breakpoint"));
        assert!(!session.record_operation(operation("eventGraph", "node_pause"), true).expect("complete operation"));
        assert!(session.record_operation(operation("eventGraph", "node_pause"), false).expect("hit on next visit"));
    }

    #[test]
    fn disabled_breakpoint_does_not_pause() {
        let mut session = BlueprintDebugSession::new("debug-2").expect("valid session");
        session
            .set_breakpoint(BlueprintBreakpoint {
                graph_id: "eventGraph".into(),
                node_id: "node_add".into(),
                enabled: false,
            })
            .expect("valid breakpoint");
        session.start().expect("start session");

        assert!(!session
            .record_operation(operation("eventGraph", "node_add"), false)
            .expect("record operation"));
        assert_eq!(session.status, DebugSessionStatus::Running);
    }

    #[test]
    fn single_step_pauses_after_one_operation() {
        let mut session = BlueprintDebugSession::new("debug-3").expect("valid session");
        session.start().expect("start session");
        session.pause(None).expect("pause session");
        session.step_once().expect("arm single step");

        assert!(session
            .record_operation(operation("eventGraph", "node_first"), true)
            .expect("record operation"));
        assert_eq!(session.status, DebugSessionStatus::Paused);
    }

    #[test]
    fn state_transitions_are_checked() {
        let mut session = BlueprintDebugSession::new("debug-4").expect("valid session");
        assert!(session.resume().is_err());
        session.start().expect("start session");
        session.pause(Some("Manual pause".into())).expect("pause session");
        session.resume().expect("resume session");
        session.stop().expect("stop session");
        assert_eq!(session.status, DebugSessionStatus::Stopped);
        assert!(session.resume().is_err());
    }

    #[test]
    fn trace_history_is_bounded() {
        let mut session = BlueprintDebugSession::new("debug-5").expect("valid session");
        session.start().expect("start session");
        for index in 0..(MAX_DEBUG_TRACE_EVENTS + 5) {
            let node_id = format!("node_{index}");
            session
                .record_operation(operation("eventGraph", &node_id), true)
                .expect("record operation");
        }
        assert_eq!(session.trace.len(), MAX_DEBUG_TRACE_EVENTS);
        assert_eq!(session.trace.front().map(|event| event.sequence), Some(7));
    }

    #[test]
    fn invalid_breakpoint_identity_is_rejected() {
        let mut session = BlueprintDebugSession::new("debug-6").expect("valid session");
        assert!(session
            .set_breakpoint(BlueprintBreakpoint {
                graph_id: String::new(),
                node_id: "node".into(),
                enabled: true,
            })
            .is_err());
    }
}
