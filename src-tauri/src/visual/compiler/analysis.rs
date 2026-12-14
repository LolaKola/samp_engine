//! Аналитические проходы Rust Visual Compiler.
//!
//! Pass Manager намеренно отделяет анализ IR от его преобразования.
//! На этом этапе выполняются CFG reachability и сбор метрик. IR не
//! мутируется: до появления оптимизаций с доказанной семантикой мы не
//! удаляем пользовательские узлы и не меняем SourceMap.

use std::collections::{HashSet, VecDeque};

use super::ir::{
    IrBlockId, IrControlFlowGraph, IrGraph, IrTerminator, VisualIr,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ControlFlowAnalysis {
    pub reachable_blocks: usize,
    pub unreachable_blocks: Vec<IrBlockId>,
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
        IrTerminator::Return | IrTerminator::Exit => Vec::new(),
    }
}

/// Анализирует достижимость Basic Blocks от всех объявленных CFG entry points.
///
/// Результат является диагностической информацией для будущих оптимизаций.
/// Никакие блоки не удаляются, поскольку SourceMap и backend пока должны
/// сохранять исходную структуру Visual Graph.
pub fn analyze_control_flow(cfg: &IrControlFlowGraph) -> ControlFlowAnalysis {
    let blocks = cfg
        .blocks
        .iter()
        .map(|block| (block.id.clone(), &block.terminator))
        .collect::<std::collections::HashMap<_, _>>();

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
    }
}

/// Выполняет зарегистрированный набор read-only анализов для всего Visual IR.
pub fn run_compiler_passes(ir: &VisualIr) -> CompilerPassReport {
    let mut report = CompilerPassReport::default();

    for graph in &ir.graphs {
        let graph_report = analyze_graph(graph);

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

        report.graphs.push(graph_report);
    }

    report
}

fn analyze_graph(graph: &IrGraph) -> GraphPassReport {
    let control_flow = analyze_control_flow(&graph.control_flow);

    GraphPassReport {
        graph_id: graph.id.clone(),
        operation_count: graph.operations.len(),
        expression_count: graph.expressions.expressions.len(),
        block_count: graph.control_flow.blocks.len(),
        execution_edge_count: graph
            .edges
            .iter()
            .filter(|edge| edge.kind == super::ir::IrEdgeKind::Execution)
            .count(),
        data_edge_count: graph
            .edges
            .iter()
            .filter(|edge| edge.kind == super::ir::IrEdgeKind::Data)
            .count(),
        control_flow,
    }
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
        }
    }

    #[test]
    fn reachability_walks_jump_and_dispatch_edges() {
        let cfg = IrControlFlowGraph {
            entry_blocks: vec![block_id("entry")],
            blocks: vec![
                block(
                    "entry",
                    IrTerminator::Jump {
                        target: target("middle"),
                    },
                ),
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
    }
}
