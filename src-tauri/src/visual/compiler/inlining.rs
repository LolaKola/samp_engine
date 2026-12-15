//! Анализ кандидатов для безопасного встраивания пользовательских функций.
//!
//! Этот этап намеренно только строит доказуемый план. Изменение CFG и клонирование
//! SourceMap выполняются отдельным проходом после проверки ABI и golden-equivalence.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::cross_graph::CrossGraphOptimizationReport;
use super::ir::{
    IrExpressionKind, IrGraph, IrGraphKind, IrOpcode, IrTerminator, IrType, VisualIr,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionInliningConfig {
    pub max_work_items: usize,
    pub max_inline_operations: usize,
    pub max_call_sites_per_function: usize,
}

impl Default for FunctionInliningConfig {
    fn default() -> Self {
        Self {
            max_work_items: 500_000,
            max_inline_operations: 64,
            max_call_sites_per_function: 256,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningCandidate {
    pub function_id: String,
    pub graph_id: String,
    pub call_sites: usize,
    pub operation_count: usize,
    pub expression_count: usize,
    pub eligible: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningReport {
    pub functions_analyzed: usize,
    pub candidates: usize,
    pub eligible_candidates: usize,
    pub rejected_candidates: usize,
    pub call_sites_analyzed: usize,
    pub work_items: usize,
    pub budget_exhausted: bool,
    pub candidates_detail: Vec<FunctionInliningCandidate>,
}

fn is_scalar(data_type: IrType) -> bool {
    matches!(data_type, IrType::Boolean | IrType::Integer | IrType::Float)
}

fn is_inline_opcode(opcode: &IrOpcode) -> bool {
    matches!(
        opcode,
        IrOpcode::Entry
            | IrOpcode::Return
            | IrOpcode::Arithmetic(_)
            | IrOpcode::Compare(_)
            | IrOpcode::Logic(_)
            | IrOpcode::ToFloat
            | IrOpcode::ToInteger
    )
}

fn has_linear_cfg(graph: &IrGraph, budget: &mut usize) -> Result<(), &'static str> {
    if graph.control_flow.entry_blocks.len() != 1 {
        return Err("CFG должен иметь ровно одну точку входа");
    }
    if graph.control_flow.blocks.is_empty() {
        return Err("CFG не содержит basic blocks");
    }

    let blocks = graph.control_flow.blocks.iter()
        .map(|block| (block.id.clone(), block))
        .collect::<BTreeMap<_, _>>();
    if blocks.len() != graph.control_flow.blocks.len() {
        return Err("CFG содержит повторяющиеся block IDs");
    }

    let mut current = graph.control_flow.entry_blocks[0].clone();
    let mut visited = BTreeSet::new();
    loop {
        *budget = budget.saturating_sub(1);
        if *budget == 0 {
            return Err("исчерпан бюджет анализа CFG");
        }
        if !visited.insert(current.clone()) {
            return Err("CFG содержит цикл");
        }
        let Some(block) = blocks.get(&current) else {
            return Err("CFG ссылается на отсутствующий basic block");
        };
        match &block.terminator {
            IrTerminator::Jump { target } => current = target.block_id.clone(),
            IrTerminator::Return => break,
            IrTerminator::Branch { .. } => return Err("ветвление CFG требует отдельного доказательства"),
            IrTerminator::Sequence { .. } | IrTerminator::Dispatch { .. } => {
                return Err("CFG содержит несколько путей исполнения");
            }
            IrTerminator::Exit => return Err("CFG содержит путь без Return"),
        }
    }

    if visited.len() != blocks.len() {
        return Err("CFG содержит недостижимые blocks");
    }
    Ok(())
}

fn count_call_sites(ir: &VisualIr, function_id: &str, budget: &mut usize) -> Result<usize, ()> {
    let names = ir.functions.iter()
        .map(|function| (function.name.as_str(), function.id.as_str()))
        .collect::<BTreeMap<_, _>>();
    let mut count = 0usize;
    for graph in &ir.graphs {
        for operation in &graph.operations {
            *budget = budget.saturating_sub(1);
            if *budget == 0 { return Err(()); }
            if let IrOpcode::FunctionCall { function_id: target, symbol } = &operation.opcode {
                let resolved = target.as_deref().or_else(|| names.get(symbol.as_str()).copied());
                if resolved == Some(function_id) { count = count.saturating_add(1); }
            }
        }
        for expression in &graph.expressions.expressions {
            *budget = budget.saturating_sub(1);
            if *budget == 0 { return Err(()); }
            if let IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id: target, symbol },
                ..
            } = &expression.kind {
                let resolved = target.as_deref().or_else(|| names.get(symbol.as_str()).copied());
                if resolved == Some(function_id) { count = count.saturating_add(1); }
            }
        }
    }
    Ok(count)
}

fn rejection_reason(
    ir: &VisualIr,
    graph: &IrGraph,
    function_id: &str,
    cross_graph: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
    budget: &mut usize,
) -> Result<(), String> {
    let function = ir.functions.iter().find(|function| function.id == function_id)
        .ok_or_else(|| "Function IR отсутствует".to_string())?;
    if !function.pure {
        return Err("функция не объявлена Pure".to_string());
    }
    if cross_graph.side_effecting_function_ids.iter().any(|id| id == function_id) {
        return Err("обнаружены прямые или транзитивные side effects".to_string());
    }
    if cross_graph.components.iter().any(|component| {
        component.recursive && component.function_ids.iter().any(|id| id == function_id)
    }) {
        return Err("функция входит в рекурсивную SCC".to_string());
    }
    if function.inputs.iter().any(|pin| !is_scalar(pin.data_type))
        || function.outputs.len() != 1
        || !is_scalar(function.outputs[0].data_type)
    {
        return Err("разрешены только scalar inputs и ровно один scalar output".to_string());
    }
    if !function.local_variables.is_empty() {
        return Err("локальные переменные пока не поддерживаются безопасным inlining".to_string());
    }
    if graph.operations.len() > config.max_inline_operations {
        return Err("тело функции превышает лимит inline operations".to_string());
    }
    for operation in &graph.operations {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан общий бюджет inlining analysis".to_string()); }
        if !is_inline_opcode(&operation.opcode) {
            return Err(format!("операция '{}' пока не поддерживается", operation.title));
        }
    }
    for expression in &graph.expressions.expressions {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан общий бюджет inlining analysis".to_string()); }
        match &expression.kind {
            IrExpressionKind::EntryParameter { function_id: owner, .. }
                if owner == function_id => {}
            IrExpressionKind::Constant { opcode, .. } if is_inline_opcode(opcode) => {}
            IrExpressionKind::Operation { opcode, .. } if is_inline_opcode(opcode) => {}
            _ => return Err("Expression IR содержит состояние, вызов или неподдерживаемый opcode".to_string()),
        }
    }
    has_linear_cfg(graph, budget).map_err(str::to_string)
}

/// Строит детерминированный список потенциально встраиваемых функций.
/// Не изменяет IR: пока не реализованы безопасное CFG cloning и SourceMap remapping.
pub fn analyze_function_inlining(
    ir: &VisualIr,
    cross_graph: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
) -> FunctionInliningReport {
    let mut report = FunctionInliningReport {
        functions_analyzed: ir.functions.len(),
        ..FunctionInliningReport::default()
    };
    let mut budget = config.max_work_items;

    for function in &ir.functions {
        if budget == 0 {
            report.budget_exhausted = true;
            break;
        }
        let graph_id = format!("function:{}", function.id);
        let Some(graph) = ir.graphs.iter().find(|graph| {
            graph.id == graph_id
                && matches!(&graph.kind, IrGraphKind::Function { function_id } if function_id == &function.id)
        }) else {
            report.rejected_candidates += 1;
            report.candidates += 1;
            report.candidates_detail.push(FunctionInliningCandidate {
                function_id: function.id.clone(),
                graph_id,
                call_sites: 0,
                operation_count: 0,
                expression_count: 0,
                eligible: false,
                reason: "Function Graph отсутствует или имеет несовпадающий owner".to_string(),
            });
            continue;
        };

        let call_sites = match count_call_sites(ir, &function.id, &mut budget) {
            Ok(count) => count,
            Err(()) => {
                report.budget_exhausted = true;
                break;
            }
        };
        report.call_sites_analyzed = report.call_sites_analyzed.saturating_add(call_sites);

        let reason = if cross_graph.analysis_budget_exhausted
            || cross_graph.conservative_fallback
        {
            Err("межграфовый анализ не дал полного доказательства безопасности".to_string())
        } else if call_sites == 0 {
            Err("нет разрешённых call sites".to_string())
        } else if call_sites > config.max_call_sites_per_function {
            Err("количество call sites превышает лимит".to_string())
        } else {
            rejection_reason(ir, graph, &function.id, cross_graph, config, &mut budget)
        };

        let eligible = reason.is_ok();
        if eligible { report.eligible_candidates += 1; }
        else { report.rejected_candidates += 1; }
        report.candidates += 1;
        report.work_items = config.max_work_items.saturating_sub(budget);
        report.candidates_detail.push(FunctionInliningCandidate {
            function_id: function.id.clone(),
            graph_id,
            call_sites,
            operation_count: graph.operations.len(),
            expression_count: graph.expressions.expressions.len(),
            eligible,
            reason: reason.err().unwrap_or_else(|| {
                "Pure scalar linear CFG; no recursion, side effects, locals or unknown operations".to_string()
            }),
        });
    }

    report.work_items = config.max_work_items.saturating_sub(budget);
    report.candidates_detail.sort_by(|left, right| left.function_id.cmp(&right.function_id));
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual::compiler::ir::{
        IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph, IrFunction,
        IrPin, IrPinDirection, IrGraph, IrGraphKind, IrType,
    };

    fn fixture() -> (VisualIr, CrossGraphOptimizationReport) {
        let function_id = "fn_add".to_string();
        let graph_id = format!("function:{function_id}");
        let entry = IrBlockId { graph_id: graph_id.clone(), node_id: "entry".to_string() };
        let ret = IrBlockId { graph_id: graph_id.clone(), node_id: "return".to_string() };
        let ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "Inlining test".to_string(),
            globals: Vec::new(),
            functions: vec![IrFunction {
                id: function_id.clone(),
                name: "Add".to_string(),
                pure: true,
                inputs: vec![
                    IrPin { id: "a".to_string(), name: "a".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                    IrPin { id: "b".to_string(), name: "b".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                ],
                outputs: vec![IrPin { id: "result".to_string(), name: "result".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Output }],
                local_variables: Vec::new(),
            }],
            graphs: vec![
                IrGraph {
                    id: graph_id.clone(),
                    kind: IrGraphKind::Function { function_id: function_id.clone() },
                    operations: vec![
                        crate::visual::compiler::ir::IrOperation {
                            id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "entry".to_string(), ordinal: 0 },
                            source_node_id: "entry".to_string(),
                            opcode: IrOpcode::Entry,
                            title: "Entry".to_string(),
                            pins: Vec::new(), data_inputs: Vec::new(),
                            pin_values: Default::default(), variable_id: None, function_id: None,
                        },
                        crate::visual::compiler::ir::IrOperation {
                            id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "return".to_string(), ordinal: 0 },
                            source_node_id: "return".to_string(),
                            opcode: IrOpcode::Return,
                            title: "Return".to_string(),
                            pins: Vec::new(), data_inputs: Vec::new(),
                            pin_values: Default::default(), variable_id: None, function_id: None,
                        },
                    ],
                    edges: Vec::new(),
                    expressions: Default::default(),
                    control_flow: IrControlFlowGraph {
                        entry_blocks: vec![entry.clone()],
                        blocks: vec![
                            IrBasicBlock {
                                id: entry.clone(),
                                operation_id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "entry".to_string(), ordinal: 0 },
                                terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: ret.clone(), source_pin_id: "then".to_string() } },
                            },
                            IrBasicBlock {
                                id: ret.clone(),
                                operation_id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "return".to_string(), ordinal: 0 },
                                terminator: IrTerminator::Return,
                            },
                        ],
                    },
                },
                IrGraph {
                    id: "eventGraph".to_string(),
                    kind: IrGraphKind::Event,
                    operations: vec![crate::visual::compiler::ir::IrOperation {
                        id: crate::visual::compiler::ir::OperationId { graph_id: "eventGraph".to_string(), node_id: "call_add".to_string(), ordinal: 0 },
                        source_node_id: "call_add".to_string(),
                        opcode: IrOpcode::FunctionCall { function_id: Some(function_id.clone()), symbol: "Add".to_string() },
                        title: "Add".to_string(),
                        pins: Vec::new(), data_inputs: Vec::new(),
                        pin_values: Default::default(), variable_id: None, function_id: Some(function_id.clone()),
                    }],
                    edges: Vec::new(), expressions: Default::default(),
                    control_flow: Default::default(),
                },
            ],
        };
        (ir, CrossGraphOptimizationReport::default())
    }

    #[test]
    fn approves_only_pure_scalar_linear_non_recursive_function() {
        let (ir, cross_graph) = fixture();
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.candidates, 1);
        assert_eq!(report.eligible_candidates, 1);
        assert!(report.candidates_detail[0].eligible);
    }

    #[test]
    fn rejects_recursive_function_component() {
        let (ir, mut cross_graph) = fixture();
        cross_graph.components.push(super::super::cross_graph::CrossGraphComponent {
            function_ids: vec!["fn_add".to_string()],
            recursive: true,
        });
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.eligible_candidates, 0);
        assert!(report.candidates_detail[0].reason.contains("рекурсивную SCC"));
    }

    #[test]
    fn rejects_unknown_call_graph_fallback() {
        let (ir, mut cross_graph) = fixture();
        cross_graph.conservative_fallback = true;
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.eligible_candidates, 0);
        assert!(report.candidates_detail[0].reason.contains("полного доказательства"));
    }

    #[test]
    fn stops_when_analysis_budget_is_exhausted() {
        let (ir, cross_graph) = fixture();
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig {
            max_work_items: 1,
            ..FunctionInliningConfig::default()
        });
        assert!(report.budget_exhausted);
        assert_eq!(report.eligible_candidates, 0);
    }
}
