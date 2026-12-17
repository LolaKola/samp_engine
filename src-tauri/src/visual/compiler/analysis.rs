//! Аналитические проходы Rust Visual Compiler.
//!
//! Pass Manager отделяет read-only анализ IR от будущих преобразований.
//! На этом этапе выполняются CFG reachability, проверка ссылочной целостности
//! Basic Blocks и сбор метрик. Исходный IR и SourceMap не мутируются.

use std::collections::{HashMap, HashSet, VecDeque};

use super::ir::{
    IrBlockId, IrControlFlowGraph, IrEdgeKind, IrGraph, IrTerminator, VisualIr,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ControlFlowAnalysis {
    pub reachable_blocks: usize,
    pub unreachable_blocks: Vec<IrBlockId>,
    pub diagnostics: Vec<IrAnalysisDiagnostic>,
}

/// Диагностика структурной ошибки или подозрительной ссылки в Visual IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrAnalysisDiagnostic {
    pub code: &'static str,
    pub graph_id: String,
    pub node_id: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GraphPassReport {
    pub graph_id: String,
    pub operation_count: usize,
    pub expression_count: usize,
    pub block_count: usize,
    pub execution_edge_count: usize,
    pub data_edge_count: usize,
    pub control_flow: ControlFlowAnalysis,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompilerPassReport {
    pub graphs: Vec<GraphPassReport>,
    pub diagnostics: Vec<IrAnalysisDiagnostic>,
    pub pass_executions: Vec<CompilerPassExecution>,
    pub total_operations: usize,
    pub total_expressions: usize,
    pub total_blocks: usize,
    pub total_unreachable_blocks: usize,
}

/// Возвращает все CFG successor блоки для терминальной инструкции.
fn successors(terminator: &IrTerminator) -> Vec<&IrBlockId> {
    match terminator {
        IrTerminator::Jump { target } => vec![&target.block_id],
        IrTerminator::Branch {
            then_target,
            else_target,
            ..
        } => then_target
            .iter()
            .chain(else_target.iter())
            .map(|target| &target.block_id)
            .collect(),
        IrTerminator::Sequence { targets } | IrTerminator::Dispatch { targets } => {
            targets.iter().map(|target| &target.block_id).collect()
        }
        IrTerminator::ForEach { body_target, completed_target }
        | IrTerminator::ForLoop { body_target, completed_target }
        | IrTerminator::ForEachWithBreak { body_target, completed_target } => body_target
            .iter()
            .chain(completed_target.iter())
            .map(|target| &target.block_id)
            .collect(),
        // Break/Continue используют динамический loop stack в backend.
        // Их CFG-переход не хранится непосредственно в Terminator.
        IrTerminator::LoopBreak | IrTerminator::LoopContinue => Vec::new(),
        IrTerminator::Return | IrTerminator::Exit => Vec::new(),
    }
}

/// Проверяет ссылки CFG и одновременно строит индекс Basic Blocks.
///
/// Дубликаты не перезаписываются молча: первый блок остаётся индексным
/// представителем, а повторное объявление попадает в diagnostics.
fn index_and_validate_blocks(
    cfg: &IrControlFlowGraph,
) -> (
    HashMap<IrBlockId, &super::ir::IrTerminator>,
    Vec<IrAnalysisDiagnostic>,
) {
    let mut blocks = HashMap::with_capacity(cfg.blocks.len());
    let mut diagnostics = Vec::new();

    for block in &cfg.blocks {
        if blocks.contains_key(&block.id) {
            diagnostics.push(IrAnalysisDiagnostic {
                code: "VISUAL_IR_DUPLICATE_BLOCK",
                graph_id: block.id.graph_id.clone(),
                node_id: block.id.node_id.clone(),
                message: format!(
                    "Basic Block '{}' объявлен более одного раза.",
                    block.id.node_id
                ),
            });
        } else {
            blocks.insert(block.id.clone(), &block.terminator);
        }
    }

    let mut entries = HashSet::new();
    for entry in &cfg.entry_blocks {
        if !entries.insert(entry.clone()) {
            diagnostics.push(IrAnalysisDiagnostic {
                code: "VISUAL_IR_DUPLICATE_ENTRY",
                graph_id: entry.graph_id.clone(),
                node_id: entry.node_id.clone(),
                message: format!(
                    "Basic Block '{}' повторно указан как Entry.",
                    entry.node_id
                ),
            });
        } else if !blocks.contains_key(entry) {
            diagnostics.push(IrAnalysisDiagnostic {
                code: "VISUAL_IR_MISSING_ENTRY",
                graph_id: entry.graph_id.clone(),
                node_id: entry.node_id.clone(),
                message: format!(
                    "Entry ссылается на отсутствующий Basic Block '{}'.",
                    entry.node_id
                ),
            });
        }
    }

    for block in &cfg.blocks {
        for target in successors(&block.terminator) {
            if !blocks.contains_key(target) {
                diagnostics.push(IrAnalysisDiagnostic {
                    code: "VISUAL_IR_MISSING_SUCCESSOR",
                    graph_id: block.id.graph_id.clone(),
                    node_id: block.id.node_id.clone(),
                    message: format!(
                        "Переход из '{}' ссылается на отсутствующий Basic Block '{}'.",
                        block.id.node_id, target.node_id
                    ),
                });
            }
        }
    }

    (blocks, diagnostics)
}

/// Анализирует достижимость Basic Blocks от объявленных CFG entry points.
///
/// Ошибочные ссылки фиксируются в diagnostics и не приводят к panic.
/// Анализ не удаляет блоки и не меняет SourceMap.
pub fn analyze_control_flow(cfg: &IrControlFlowGraph) -> ControlFlowAnalysis {
    let (blocks, diagnostics) = index_and_validate_blocks(cfg);
    let mut reachable = HashSet::<IrBlockId>::new();
    let mut pending = VecDeque::<IrBlockId>::new();

    for entry in &cfg.entry_blocks {
        if blocks.contains_key(entry) && reachable.insert(entry.clone()) {
            pending.push_back(entry.clone());
        }
    }

    while let Some(block_id) = pending.pop_front() {
        let Some(terminator) = blocks.get(&block_id) else {
            continue;
        };

        for target in successors(terminator) {
            if blocks.contains_key(target) && reachable.insert(target.clone()) {
                pending.push_back(target.clone());
            }
        }
    }

    let mut unreachable_blocks = cfg
        .blocks
        .iter()
        .filter(|block| !reachable.contains(&block.id))
        .map(|block| block.id.clone())
        .collect::<Vec<_>>();
    unreachable_blocks.sort();

    ControlFlowAnalysis {
        reachable_blocks: reachable.len(),
        unreachable_blocks,
        diagnostics,
    }
}

/// Сводка выполнения одного зарегистрированного Compiler Pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompilerPassExecution {
    pub name: String,
    pub graphs_processed: usize,
    pub diagnostics_count: usize,
    pub unreachable_blocks: usize,
    pub optimized_expressions: usize,
    pub simplified_branches: usize,
    /// Количество Basic Blocks, удалённых безопасным CFG DCE.
    pub eliminated_blocks: usize,
    /// Количество удалённых Execution Edges после упрощения CFG.
    pub removed_execution_edges: usize,
}

/// Результат одного прохода над отдельным графом.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct GraphPassContribution {
    operation_count: usize,
    expression_count: usize,
    block_count: usize,
    execution_edge_count: usize,
    data_edge_count: usize,
    control_flow: ControlFlowAnalysis,
}

/// Контракт зарегистрированного прохода компилятора.
/// Pass получает неизменяемый IR и не может менять SourceMap.
trait CompilerPass: Send + Sync {
    fn name(&self) -> &'static str;
    fn run(&self, graph: &IrGraph) -> GraphPassContribution;
}

/// CFG Pass: достижимость, отсутствующие ссылки и повторные Entry/Blocks.
struct ControlFlowPass;

impl CompilerPass for ControlFlowPass {
    fn name(&self) -> &'static str {
        "control-flow-analysis"
    }

    fn run(&self, graph: &IrGraph) -> GraphPassContribution {
        GraphPassContribution {
            control_flow: analyze_control_flow(&graph.control_flow),
            ..GraphPassContribution::default()
        }
    }
}

/// Metrics Pass: собирает размеры IR и разделяет Exec/Data рёбра.
struct IrMetricsPass;

impl CompilerPass for IrMetricsPass {
    fn name(&self) -> &'static str {
        "ir-metrics"
    }

    fn run(&self, graph: &IrGraph) -> GraphPassContribution {
        GraphPassContribution {
            operation_count: graph.operations.len(),
            expression_count: graph.expressions.expressions.len(),
            block_count: graph.control_flow.blocks.len(),
            execution_edge_count: graph
                .edges
                .iter()
                .filter(|edge| edge.kind == IrEdgeKind::Execution)
                .count(),
            data_edge_count: graph
                .edges
                .iter()
                .filter(|edge| edge.kind == IrEdgeKind::Data)
                .count(),
            ..GraphPassContribution::default()
        }
    }
}

/// Реестр проходов Visual Compiler.
/// Порядок регистрации является детерминированным контрактом компилятора.
pub struct CompilerPassManager {
    passes: Vec<Box<dyn CompilerPass>>,
}

impl Default for CompilerPassManager {
    fn default() -> Self {
        Self {
            passes: vec![Box::new(ControlFlowPass), Box::new(IrMetricsPass)],
        }
    }
}

impl CompilerPassManager {
    /// Выполняет зарегистрированные проходы и объединяет их отчёты.
    pub fn run(&self, ir: &VisualIr) -> CompilerPassReport {
        let mut report = CompilerPassReport::default();

        for pass in &self.passes {
            let mut execution = CompilerPassExecution {
                name: pass.name().to_string(),
                ..CompilerPassExecution::default()
            };

            for graph in &ir.graphs {
                let contribution = pass.run(graph);
                execution.graphs_processed =
                    execution.graphs_processed.saturating_add(1);
                execution.diagnostics_count = execution
                    .diagnostics_count
                    .saturating_add(contribution.control_flow.diagnostics.len());
                execution.unreachable_blocks = execution
                    .unreachable_blocks
                    .saturating_add(contribution.control_flow.unreachable_blocks.len());

                let graph_report = if let Some(existing) =
                    report.graphs.iter_mut().find(|item| item.graph_id == graph.id)
                {
                    existing
                } else {
                    report.graphs.push(GraphPassReport {
                        graph_id: graph.id.clone(),
                        ..GraphPassReport::default()
                    });
                    let Some(existing) = report.graphs.last_mut() else {
                        continue;
                    };
                    existing
                };

                graph_report.operation_count = graph_report
                    .operation_count
                    .saturating_add(contribution.operation_count);
                graph_report.expression_count = graph_report
                    .expression_count
                    .saturating_add(contribution.expression_count);
                graph_report.block_count = graph_report
                    .block_count
                    .saturating_add(contribution.block_count);
                graph_report.execution_edge_count = graph_report
                    .execution_edge_count
                    .saturating_add(contribution.execution_edge_count);
                graph_report.data_edge_count = graph_report
                    .data_edge_count
                    .saturating_add(contribution.data_edge_count);
                graph_report.control_flow.reachable_blocks = graph_report
                    .control_flow
                    .reachable_blocks
                    .max(contribution.control_flow.reachable_blocks);
                graph_report
                    .control_flow
                    .unreachable_blocks
                    .extend(contribution.control_flow.unreachable_blocks);
                graph_report
                    .control_flow
                    .diagnostics
                    .extend(contribution.control_flow.diagnostics);
            }

            report.pass_executions.push(execution);
        }

        for graph_report in &mut report.graphs {
            graph_report.control_flow.unreachable_blocks.sort();
            graph_report.control_flow.unreachable_blocks.dedup();
            report.total_operations = report
                .total_operations
                .saturating_add(graph_report.operation_count);
            report.total_expressions = report
                .total_expressions
                .saturating_add(graph_report.expression_count);
            report.total_blocks = report
                .total_blocks
                .saturating_add(graph_report.block_count);
            report.total_unreachable_blocks = report
                .total_unreachable_blocks
                .saturating_add(graph_report.control_flow.unreachable_blocks.len());
            report
                .diagnostics
                .extend(graph_report.control_flow.diagnostics.iter().cloned());
        }

        report
    }
}

/// Совместимая точка входа для production pipeline и существующих клиентов.
pub fn run_compiler_passes(ir: &VisualIr) -> CompilerPassReport {
    CompilerPassManager::default().run(ir)
}

#[cfg(test)]
mod tests {
    use super::analyze_control_flow;
    use crate::visual::compiler::ir::{
        IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph, IrTerminator, OperationId,
    };

    fn block_id(node_id: &str) -> IrBlockId {
        IrBlockId {
            graph_id: "eventGraph".to_string(),
            node_id: node_id.to_string(),
        }
    }

    fn block(node_id: &str, terminator: IrTerminator) -> IrBasicBlock {
        IrBasicBlock {
            id: block_id(node_id),
            operation_id: OperationId {
                graph_id: "eventGraph".to_string(),
                node_id: node_id.to_string(),
                ordinal: 0,
            },
            terminator,
        }
    }

    fn target(node_id: &str) -> IrBlockTarget {
        IrBlockTarget {
            block_id: block_id(node_id),
            source_pin_id: format!("pin_{node_id}"),
            target_pin_id: "in".to_string(),
        }
    }

    #[test]
    fn reachability_walks_jump_and_dispatch_edges() {
        let cfg = IrControlFlowGraph {
            entry_blocks: vec![block_id("entry")],
            blocks: vec![
                block("entry", IrTerminator::Jump { target: target("middle") }),
                block(
                    "middle",
                    IrTerminator::Dispatch {
                        targets: vec![target("left"), target("right")],
                    },
                ),
                block("left", IrTerminator::Exit),
                block("right", IrTerminator::Return),
                block("orphan", IrTerminator::Exit),
            ],
        };

        let analysis = analyze_control_flow(&cfg);
        assert_eq!(analysis.reachable_blocks, 4);
        assert_eq!(analysis.unreachable_blocks, vec![block_id("orphan")]);
        assert!(analysis.diagnostics.is_empty());
    }

    #[test]
    fn branch_reachability_includes_both_possible_paths() {
        let cfg = IrControlFlowGraph {
            entry_blocks: vec![block_id("branch")],
            blocks: vec![
                block(
                    "branch",
                    IrTerminator::Branch {
                        condition: crate::visual::compiler::ir::IrExpressionOperand::Unbound {
                            data_type: crate::visual::compiler::ir::IrType::Boolean,
                        },
                        then_target: Some(target("then")),
                        else_target: Some(target("else")),
                    },
                ),
                block("then", IrTerminator::Return),
                block("else", IrTerminator::Exit),
            ],
        };

        let analysis = analyze_control_flow(&cfg);
        assert_eq!(analysis.reachable_blocks, 3);
        assert!(analysis.unreachable_blocks.is_empty());
        assert!(analysis.diagnostics.is_empty());
    }

    #[test]
    fn missing_entry_does_not_mark_arbitrary_blocks_reachable() {
        let cfg = IrControlFlowGraph {
            entry_blocks: vec![block_id("missing")],
            blocks: vec![block("orphan", IrTerminator::Exit)],
        };

        let analysis = analyze_control_flow(&cfg);
        assert_eq!(analysis.reachable_blocks, 0);
        assert_eq!(analysis.unreachable_blocks, vec![block_id("orphan")]);
        assert_eq!(analysis.diagnostics[0].code, "VISUAL_IR_MISSING_ENTRY");
    }

    #[test]
    fn reports_duplicate_blocks_and_missing_successors_without_panicking() {
        let cfg = IrControlFlowGraph {
            entry_blocks: vec![block_id("entry")],
            blocks: vec![
                block("entry", IrTerminator::Jump { target: target("missing") }),
                block("entry", IrTerminator::Exit),
            ],
        };

        let analysis = analyze_control_flow(&cfg);
        let codes = analysis
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect::<Vec<_>>();

        assert!(codes.contains(&"VISUAL_IR_DUPLICATE_BLOCK"));
        assert!(codes.contains(&"VISUAL_IR_MISSING_SUCCESSOR"));
        assert_eq!(analysis.reachable_blocks, 1);
    }

    #[test]
    fn reports_duplicate_entry_points() {
        let cfg = IrControlFlowGraph {
            entry_blocks: vec![block_id("entry"), block_id("entry")],
            blocks: vec![block("entry", IrTerminator::Return)],
        };

        let analysis = analyze_control_flow(&cfg);
        assert!(analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VISUAL_IR_DUPLICATE_ENTRY"));
    }
}
