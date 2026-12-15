//! Анализ кандидатов для безопасного встраивания пользовательских функций.
//!
//! Этот этап намеренно только строит доказуемый план. Изменение CFG и клонирование
//! SourceMap выполняются отдельным проходом после проверки ABI и golden-equivalence.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::cross_graph::CrossGraphOptimizationReport;
use super::ir::{
    IrBasicBlock, IrBlockId, IrBlockTarget, IrDataInput, IrDataInputSource, IrEdge,
    IrExpression, IrExpressionKind, IrExpressionOperand, IrFunction, IrGraph,
    IrGraphKind, IrOpcode, IrOperation, IrPinDirection, IrTerminator, IrType,
    IrValueId, OperationId, VisualIr,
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
pub struct FunctionInliningIdMapping {
    pub source_id: String,
    pub cloned_id: String,
}

/// Детерминированная карта идентификаторов для будущего CFG/Expression cloning.
///
/// Source IDs остаются исходным source ownership для SourceMap; cloned IDs
/// живут в вызывающем графе и не конфликтуют с уже существующими узлами.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningSitePlan {
    pub call_graph_id: String,
    pub call_node_id: String,
    pub clone_graph_id: String,
    pub clone_namespace: String,
    pub operation_mappings: Vec<FunctionInliningIdMapping>,
    pub block_mappings: Vec<FunctionInliningIdMapping>,
    pub value_mappings: Vec<FunctionInliningIdMapping>,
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
    #[serde(default)]
    pub planned_sites: Vec<FunctionInliningSitePlan>,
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
    if graph.control_flow.entry_blocks[0].graph_id != graph.id {
        return Err("CFG entry принадлежит другому графу");
    }
    let operations = graph.operations.iter()
        .map(|operation| (operation.id.clone(), operation))
        .collect::<BTreeMap<_, _>>();
    if operations.len() != graph.operations.len() {
        return Err("Function Graph содержит повторяющиеся OperationId");
    }
    if blocks.values().any(|block| {
        block.operation_id.graph_id != graph.id
            || operations.get(&block.operation_id).is_none()
    }) {
        return Err("CFG block не связан с уникальной Operation того же графа");
    }
    let expression_ids = graph.expressions.expressions.iter()
        .map(|expression| expression.id.clone())
        .collect::<BTreeSet<_>>();
    if expression_ids.len() != graph.expressions.expressions.len()
        || expression_ids.iter().any(|id| id.graph_id != graph.id)
    {
        return Err("Function Graph содержит повторяющиеся или чужие Expression Value IDs");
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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct InlineCallSite {
    graph_id: String,
    node_id: String,
}

/// Собирает call sites одним проходом по IR.
///
/// Один визуальный узел может присутствовать в Operations и Expression IR
/// одновременно. Пара graph_id + node_id является единственным call site,
/// поэтому оба представления не должны увеличивать счётчик дважды.
fn collect_call_sites(
    ir: &VisualIr,
    budget: &mut usize,
) -> Result<BTreeMap<String, Vec<InlineCallSite>>, ()> {
    let functions = ir.functions.iter()
        .map(|function| (function.id.as_str(), function.id.as_str()))
        .collect::<BTreeMap<_, _>>();
    let mut names = BTreeMap::<&str, Option<&str>>::new();
    for function in &ir.functions {
        names.entry(function.name.as_str())
            .and_modify(|id| *id = None)
            .or_insert(Some(function.id.as_str()));
    }

    let mut sites = BTreeMap::<String, BTreeSet<InlineCallSite>>::new();
    for graph in &ir.graphs {
        for operation in &graph.operations {
            *budget = budget.saturating_sub(1);
            if *budget == 0 { return Err(()); }
            if let IrOpcode::FunctionCall { function_id, symbol } = &operation.opcode {
                let resolved = function_id.as_deref()
                    .filter(|id| functions.contains_key(id))
                    .or_else(|| names.get(symbol.as_str()).copied().flatten());
                if let Some(callee_id) = resolved {
                    sites.entry(callee_id.to_string()).or_default().insert(InlineCallSite {
                        graph_id: graph.id.clone(),
                        node_id: operation.source_node_id.clone(),
                    });
                }
            }
        }

        for expression in &graph.expressions.expressions {
            *budget = budget.saturating_sub(1);
            if *budget == 0 { return Err(()); }
            if let IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id, symbol },
                ..
            } = &expression.kind {
                let resolved = function_id.as_deref()
                    .filter(|id| functions.contains_key(id))
                    .or_else(|| names.get(symbol.as_str()).copied().flatten());
                if let Some(callee_id) = resolved {
                    sites.entry(callee_id.to_string()).or_default().insert(InlineCallSite {
                        graph_id: graph.id.clone(),
                        node_id: expression.id.node_id.clone(),
                    });
                }
            }
        }
    }

    Ok(sites.into_iter()
        .map(|(function_id, call_sites)| (function_id, call_sites.into_iter().collect()))
        .collect())
}

/// Создаёт уникальное пространство ID для клонирования одной функции в call site.
///
/// Все новые имена детерминированы и резервируются в caller graph, поэтому
/// несколько встраиваний одной функции не конфликтуют между собой.
fn build_site_plan(
    callee_graph: &IrGraph,
    caller_graph_id: &str,
    call_site: &InlineCallSite,
    reserved_node_ids: &mut BTreeSet<String>,
    budget: &mut usize,
) -> Result<FunctionInliningSitePlan, ()> {
    let mut namespace_index = 0usize;
    let namespace = loop {
        let candidate = format!(
            "__se_inline_{}_{}_{}",
            encode_id_component(&callee_graph.id),
            encode_id_component(&call_site.node_id),
            namespace_index,
        );
        let collides = callee_graph.operations.iter().enumerate().any(|(index, _)| {
            reserved_node_ids.contains(&format!("{candidate}_op_{index}"))
        }) || callee_graph.control_flow.blocks.iter().enumerate().any(|(index, _)| {
            reserved_node_ids.contains(&format!("{candidate}_block_{index}"))
        }) || callee_graph.expressions.expressions.iter().enumerate().any(|(index, _)| {
            reserved_node_ids.contains(&format!("{candidate}_value_{index}"))
        });

        if !collides { break candidate; }
        namespace_index = namespace_index.saturating_add(1);
        if namespace_index == usize::MAX { return Err(()); }
    };

    let mut operation_mappings = Vec::with_capacity(callee_graph.operations.len());
    for (index, operation) in callee_graph.operations.iter().enumerate() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err(()); }
        let cloned_node_id = format!("{namespace}_op_{index}");
        reserved_node_ids.insert(cloned_node_id.clone());
        operation_mappings.push(FunctionInliningIdMapping {
            source_id: format!(
                "{}::{}#{}",
                operation.id.graph_id, operation.id.node_id, operation.id.ordinal
            ),
            cloned_id: format!("{caller_graph_id}::{cloned_node_id}#{}", operation.id.ordinal),
        });
    }

    let mut block_mappings = Vec::with_capacity(callee_graph.control_flow.blocks.len());
    for (index, block) in callee_graph.control_flow.blocks.iter().enumerate() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err(()); }
        let cloned_node_id = format!("{namespace}_block_{index}");
        reserved_node_ids.insert(cloned_node_id.clone());
        block_mappings.push(FunctionInliningIdMapping {
            source_id: format!("{}::{}", block.id.graph_id, block.id.node_id),
            cloned_id: format!("{caller_graph_id}::{cloned_node_id}"),
        });
    }

    let mut value_mappings = Vec::with_capacity(callee_graph.expressions.expressions.len());
    for (index, expression) in callee_graph.expressions.expressions.iter().enumerate() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err(()); }
        let cloned_node_id = format!("{namespace}_value_{index}");
        reserved_node_ids.insert(cloned_node_id.clone());
        value_mappings.push(FunctionInliningIdMapping {
            source_id: format!(
                "{}::{}::{}",
                expression.id.graph_id, expression.id.node_id, expression.id.pin_id
            ),
            cloned_id: format!(
                "{caller_graph_id}::{cloned_node_id}::{}",
                expression.id.pin_id
            ),
        });
    }

    Ok(FunctionInliningSitePlan {
        call_graph_id: call_site.graph_id.clone(),
        call_node_id: call_site.node_id.clone(),
        clone_graph_id: caller_graph_id.to_string(),
        clone_namespace: namespace,
        operation_mappings,
        block_mappings,
        value_mappings,
    })
}

fn encode_id_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len().saturating_mul(2));
    for byte in value.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(&mut encoded, "{byte:02x}");
    }
    encoded
}

/// Связь клонированной Operation с исходной операцией функции.
///
/// SourceMap использует cloned_operation_id как ключ, а source_operation_id
/// позволяет перенести исходный SourceOrigin без потери Blueprint ownership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionInliningSourceMapping {
    pub cloned_operation_id: OperationId,
    pub source_operation_id: OperationId,
}

/// Отделённый от caller IR результат глубокого клонирования одной функции.
///
/// Клон ещё не добавлен в вызывающий Graph: для этого требуется отдельный
/// проход по Exec continuation и устранение исходного call node. Благодаря
/// этому материализация не может случайно изменить production compilation.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionInliningClone {
    pub function_id: String,
    pub call_graph_id: String,
    pub call_node_id: String,
    pub clone_namespace: String,
    pub operations: Vec<IrOperation>,
    pub edges: Vec<IrEdge>,
    pub expressions: Vec<IrExpression>,
    pub entry_blocks: Vec<IrBlockId>,
    pub blocks: Vec<IrBasicBlock>,
    pub return_blocks: Vec<IrBlockId>,
    pub return_value: Option<IrExpressionOperand>,
    pub source_mappings: Vec<FunctionInliningSourceMapping>,
}

fn data_source_to_expression_operand(
    source: &IrDataInputSource,
    data_type: IrType,
    caller_graph_id: &str,
) -> IrExpressionOperand {
    match source {
        IrDataInputSource::Connection { source_node_id, source_pin_id } => {
            IrExpressionOperand::Value(IrValueId {
                graph_id: caller_graph_id.to_string(),
                node_id: source_node_id.clone(),
                pin_id: source_pin_id.clone(),
            })
        }
        IrDataInputSource::Literal { value } => IrExpressionOperand::Literal {
            data_type,
            value: value.clone(),
        },
        IrDataInputSource::Unbound => IrExpressionOperand::Unbound { data_type },
    }
}

fn resolve_inline_call_arguments(
    function: &IrFunction,
    call_operation: &IrOperation,
) -> Result<BTreeMap<String, IrDataInputSource>, String> {
    let scalar_input_pins = call_operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Input && pin.data_type != IrType::Execution)
        .count();
    if scalar_input_pins != function.inputs.len() {
        return Err("Количество входных Data Pins вызова не совпадает с сигнатурой функции".to_string());
    }

    let mut arguments = BTreeMap::new();
    for parameter in &function.inputs {
        if parameter.direction != IrPinDirection::Input || !is_scalar(parameter.data_type) {
            return Err(format!("Параметр '{}' не является поддерживаемым scalar input", parameter.name));
        }

        let mut call_pins = call_operation.pins.iter().filter(|pin| {
            pin.direction == IrPinDirection::Input
                && pin.name.eq_ignore_ascii_case(&parameter.name)
                && pin.data_type == parameter.data_type
        });
        let Some(call_pin) = call_pins.next() else {
            return Err(format!("У call node отсутствует входной Pin '{}'", parameter.name));
        };
        if call_pins.next().is_some() {
            return Err(format!("Входной Pin '{}' вызова неоднозначен", parameter.name));
        }

        let mut inputs = call_operation.data_inputs.iter().filter(|input| {
            input.target_pin_id == call_pin.id && input.data_type == parameter.data_type
        });
        let Some(input) = inputs.next() else {
            return Err(format!("Для аргумента '{}' отсутствует Data Input", parameter.name));
        };
        if inputs.next().is_some() {
            return Err(format!("Для аргумента '{}' найдено несколько Data Inputs", parameter.name));
        }

        if arguments.insert(parameter.name.to_ascii_lowercase(), input.source.clone()).is_some() {
            return Err(format!("Параметр '{}' повторяется в сигнатуре", parameter.name));
        }
    }

    Ok(arguments)
}

/// Готовит deep clone Function Graph для конкретного вызова.
///
/// Выполняются:
/// - проверка актуальности deterministic site plan;
/// - связывание input pins по имени и типу;
/// - подстановка EntryParameter в data inputs и Expression operands;
/// - remapping OperationId, IrValueId, BlockId, Edges и CFG targets;
/// - сохранение исходного operation ownership для SourceMap.
///
/// Функция не мутирует исходный VisualIr.
pub fn materialize_function_inline_clone(
    ir: &VisualIr,
    function_id: &str,
    plan: &FunctionInliningSitePlan,
    cross_graph: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
) -> Result<FunctionInliningClone, String> {
    if cross_graph.analysis_budget_exhausted || cross_graph.conservative_fallback {
        return Err("Межграфовый анализ не доказал безопасность клонирования".to_string());
    }

    let function = ir.functions.iter()
        .find(|function| function.id == function_id)
        .ok_or_else(|| format!("Function '{}' отсутствует", function_id))?;
    let function_graph = ir.graphs.iter()
        .find(|graph| {
            graph.id == format!("function:{function_id}")
                && matches!(&graph.kind, IrGraphKind::Function { function_id: owner } if owner == function_id)
        })
        .ok_or_else(|| "Function Graph отсутствует или имеет несовпадающий owner".to_string())?;
    let caller_graph = ir.graphs.iter()
        .find(|graph| graph.id == plan.call_graph_id)
        .ok_or_else(|| "Caller Graph из inlining plan больше не существует".to_string())?;

    let mut analysis_budget = config.max_work_items;
    rejection_reason(
        ir,
        function_graph,
        function_id,
        cross_graph,
        config,
        &mut analysis_budget,
    ).map_err(|reason| format!("Function больше не eligible: {reason}"))?;

    if plan.clone_graph_id != caller_graph.id || plan.clone_namespace.is_empty() {
        return Err("Inlining site plan не соответствует caller Graph".to_string());
    }

    let mut matching_calls = caller_graph.operations.iter().filter(|operation| {
        operation.source_node_id == plan.call_node_id
            && matches!(
                &operation.opcode,
                IrOpcode::FunctionCall {
                    function_id: Some(target),
                    ..
                } if target == function_id
            )
    });
    let call_operation = matching_calls.next()
        .ok_or_else(|| "Call node из inlining plan отсутствует или имеет другой target".to_string())?;
    if matching_calls.next().is_some() {
        return Err("Call node неоднозначен: найдено несколько операций с одинаковым source ID".to_string());
    }

    let arguments = resolve_inline_call_arguments(function, call_operation)?;
    let output = function.outputs.first()
        .ok_or_else(|| "Функция не имеет output".to_string())?;
    let mut call_output_pins = call_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Output
            && pin.name.eq_ignore_ascii_case(&output.name)
            && pin.data_type == output.data_type
    });
    if call_output_pins.next().is_none() {
        return Err("Call node не имеет output pin, соответствующего сигнатуре функции".to_string());
    }
    if call_output_pins.next().is_some() {
        return Err("Output pin call node неоднозначен".to_string());
    }

    let entry_operations = function_graph.operations.iter()
        .filter(|operation| matches!(&operation.opcode, IrOpcode::Entry))
        .collect::<Vec<_>>();
    if entry_operations.len() != 1 {
        return Err("Function Graph должен содержать ровно один Entry operation".to_string());
    }
    let entry_operation = entry_operations[0];

    let mut parameter_arguments = BTreeMap::<IrValueId, IrExpressionOperand>::new();
    for parameter_expression in &function_graph.expressions.expressions {
        let IrExpressionKind::EntryParameter { function_id: owner, parameter_name } =
            &parameter_expression.kind else { continue; };
        if owner != function_id {
            return Err("EntryParameter принадлежит другой функции".to_string());
        }
        let parameter = function.inputs.iter().find(|pin| {
            pin.name.eq_ignore_ascii_case(parameter_name)
                && pin.data_type == parameter_expression.data_type
                && pin.direction == IrPinDirection::Input
        }).ok_or_else(|| format!("EntryParameter '{}' не соответствует сигнатуре", parameter_name))?;
        let entry_pin = entry_operation.pins.iter().find(|pin| {
            pin.direction == IrPinDirection::Output
                && pin.name.eq_ignore_ascii_case(&parameter.name)
                && pin.data_type == parameter.data_type
        }).ok_or_else(|| format!("Entry operation не выдаёт параметр '{}'", parameter.name))?;
        if parameter_expression.id.node_id != entry_operation.source_node_id
            || parameter_expression.id.pin_id != entry_pin.id
            || parameter_expression.id.graph_id != function_graph.id
        {
            return Err(format!("EntryParameter '{}' имеет некорректный Value ID", parameter.name));
        }
        let source = arguments.get(&parameter.name.to_ascii_lowercase())
            .ok_or_else(|| format!("Не найден аргумент '{}'", parameter.name))?;
        parameter_arguments.insert(
            parameter_expression.id.clone(),
            data_source_to_expression_operand(source, parameter.data_type, &caller_graph.id),
        );
    }

    let mut operation_id_map = BTreeMap::<OperationId, OperationId>::new();
    let mut operation_node_map = BTreeMap::<String, String>::new();
    let mut operations = Vec::with_capacity(function_graph.operations.len());
    let mut source_mappings = Vec::with_capacity(function_graph.operations.len());
    for (index, operation) in function_graph.operations.iter().enumerate() {
        let clone_node_id = format!("{}_op_{index}", plan.clone_namespace);
        if operation_node_map.insert(operation.source_node_id.clone(), clone_node_id.clone()).is_some() {
            return Err("Function Graph содержит повторяющиеся source node IDs".to_string());
        }
        let cloned_id = OperationId {
            graph_id: caller_graph.id.clone(),
            node_id: clone_node_id.clone(),
            ordinal: operation.id.ordinal,
        };
        if operation_id_map.insert(operation.id.clone(), cloned_id.clone()).is_some() {
            return Err("Function Graph содержит повторяющиеся Operation IDs".to_string());
        }
        source_mappings.push(FunctionInliningSourceMapping {
            cloned_operation_id: cloned_id.clone(),
            source_operation_id: operation.id.clone(),
        });
        operations.push(IrOperation {
            id: cloned_id,
            source_node_id: clone_node_id,
            opcode: operation.opcode.clone(),
            title: operation.title.clone(),
            pins: operation.pins.clone(),
            data_inputs: Vec::with_capacity(operation.data_inputs.len()),
            pin_values: operation.pin_values.clone(),
            variable_id: operation.variable_id.clone(),
            function_id: operation.function_id.clone(),
        });
    }

    let mut value_id_map = BTreeMap::<IrValueId, IrValueId>::new();
    let mut value_node_map = BTreeMap::<IrValueId, String>::new();
    for (index, expression) in function_graph.expressions.expressions.iter().enumerate() {
        if matches!(&expression.kind, IrExpressionKind::EntryParameter { .. }) {
            continue;
        }
        let clone_node_id = format!("{}_value_{index}", plan.clone_namespace);
        value_node_map.insert(expression.id.clone(), clone_node_id.clone());
        value_id_map.insert(expression.id.clone(), IrValueId {
            graph_id: caller_graph.id.clone(),
            node_id: clone_node_id,
            pin_id: expression.id.pin_id.clone(),
        });
    }

    let map_data_source = |source: &IrDataInputSource, data_type: IrType| -> Result<IrDataInputSource, String> {
        match source {
            IrDataInputSource::Literal { value } => Ok(IrDataInputSource::Literal { value: value.clone() }),
            IrDataInputSource::Unbound => Ok(IrDataInputSource::Unbound),
            IrDataInputSource::Connection { source_node_id, source_pin_id } => {
                if source_node_id == &entry_operation.source_node_id {
                    let entry_pin = entry_operation.pins.iter().find(|pin| {
                        pin.id == *source_pin_id
                            && pin.direction == IrPinDirection::Output
                            && pin.data_type == data_type
                    }).ok_or_else(|| "Data Input ссылается на неизвестный Entry output".to_string())?;
                    let parameter = function.inputs.iter().find(|pin| {
                        pin.name.eq_ignore_ascii_case(&entry_pin.name)
                            && pin.data_type == entry_pin.data_type
                    }).ok_or_else(|| "Entry output не соответствует input функции".to_string())?;
                    arguments.get(&parameter.name.to_ascii_lowercase())
                        .cloned()
                        .ok_or_else(|| format!("Не найден аргумент '{}'", parameter.name))
                } else {
                    let cloned_node_id = operation_node_map.get(source_node_id)
                        .ok_or_else(|| format!("Data Input ссылается на внешний/отсутствующий node '{source_node_id}'"))?;
                    Ok(IrDataInputSource::Connection {
                        source_node_id: cloned_node_id.clone(),
                        source_pin_id: source_pin_id.clone(),
                    })
                }
            }
        }
    };

    for (index, operation) in function_graph.operations.iter().enumerate() {
        let mut data_inputs = Vec::with_capacity(operation.data_inputs.len());
        for input in &operation.data_inputs {
            data_inputs.push(IrDataInput {
                target_pin_id: input.target_pin_id.clone(),
                data_type: input.data_type,
                source: map_data_source(&input.source, input.data_type)?,
            });
        }
        operations[index].data_inputs = data_inputs;
    }

    let map_operand = |operand: &IrExpressionOperand| -> Result<IrExpressionOperand, String> {
        match operand {
            IrExpressionOperand::Literal { data_type, value } => Ok(IrExpressionOperand::Literal {
                data_type: *data_type,
                value: value.clone(),
            }),
            IrExpressionOperand::Unbound { data_type } => Ok(IrExpressionOperand::Unbound {
                data_type: *data_type,
            }),
            IrExpressionOperand::Value(value_id) => {
                if let Some(argument) = parameter_arguments.get(value_id) {
                    return Ok(argument.clone());
                }
                let cloned = value_id_map.get(value_id)
                    .ok_or_else(|| "Expression operand ссылается на неизвестное Value ID".to_string())?;
                Ok(IrExpressionOperand::Value(cloned.clone()))
            }
        }
    };

    let mut expressions = Vec::with_capacity(value_id_map.len());
    for expression in &function_graph.expressions.expressions {
        let cloned_id = match value_id_map.get(&expression.id) {
            Some(id) => id.clone(),
            None => continue,
        };
        let kind = match &expression.kind {
            IrExpressionKind::Operation { opcode, operands } => {
                let mut cloned_operands = Vec::with_capacity(operands.len());
                for operand in operands {
                    cloned_operands.push(map_operand(operand)?);
                }
                IrExpressionKind::Operation {
                    opcode: opcode.clone(),
                    operands: cloned_operands,
                }
            }
            IrExpressionKind::Constant { value, opcode, operands } => {
                let mut cloned_operands = Vec::with_capacity(operands.len());
                for operand in operands {
                    cloned_operands.push(map_operand(operand)?);
                }
                IrExpressionKind::Constant {
                    value: value.clone(),
                    opcode: opcode.clone(),
                    operands: cloned_operands,
                }
            }
            IrExpressionKind::EntryParameter { .. } => continue,
            IrExpressionKind::EventParameter { .. } | IrExpressionKind::VariableRead { .. } => {
                return Err("Function expression содержит состояние или внешний EventParameter".to_string());
            }
        };
        expressions.push(IrExpression {
            id: cloned_id,
            data_type: expression.data_type,
            kind,
        });
    }

    let mut block_id_map = BTreeMap::<IrBlockId, IrBlockId>::new();
    for (index, block) in function_graph.control_flow.blocks.iter().enumerate() {
        block_id_map.insert(block.id.clone(), IrBlockId {
            graph_id: caller_graph.id.clone(),
            node_id: format!("{}_block_{index}", plan.clone_namespace),
        });
    }

    let map_target = |target: &IrBlockTarget| -> Result<IrBlockTarget, String> {
        let block_id = block_id_map.get(&target.block_id)
            .ok_or_else(|| "CFG target ссылается на неизвестный block".to_string())?;
        Ok(IrBlockTarget {
            block_id: block_id.clone(),
            source_pin_id: target.source_pin_id.clone(),
        })
    };
    let map_terminator = |terminator: &IrTerminator| -> Result<IrTerminator, String> {
        Ok(match terminator {
            IrTerminator::Jump { target } => IrTerminator::Jump { target: map_target(target)? },
            IrTerminator::Branch { condition, then_target, else_target } => {
                IrTerminator::Branch {
                    condition: map_operand(condition)?,
                    then_target: then_target.as_ref().map(&map_target).transpose()?,
                    else_target: else_target.as_ref().map(&map_target).transpose()?,
                }
            }
            IrTerminator::Sequence { targets } => IrTerminator::Sequence {
                targets: targets.iter().map(&map_target).collect::<Result<Vec<_>, _>>()?,
            },
            IrTerminator::Return => IrTerminator::Return,
            IrTerminator::Exit => IrTerminator::Exit,
            IrTerminator::Dispatch { targets } => IrTerminator::Dispatch {
                targets: targets.iter().map(&map_target).collect::<Result<Vec<_>, _>>()?,
            },
        })
    };

    let mut entry_blocks = Vec::with_capacity(function_graph.control_flow.entry_blocks.len());
    for entry in &function_graph.control_flow.entry_blocks {
        let cloned = block_id_map.get(entry)
            .ok_or_else(|| "CFG entry отсутствует в block map".to_string())?;
        entry_blocks.push(cloned.clone());
    }

    let mut blocks = Vec::with_capacity(function_graph.control_flow.blocks.len());
    let mut return_blocks = Vec::new();
    for block in &function_graph.control_flow.blocks {
        let cloned_id = block_id_map.get(&block.id)
            .ok_or_else(|| "CFG block отсутствует в block map".to_string())?;
        let cloned_operation_id = operation_id_map.get(&block.operation_id)
            .ok_or_else(|| "CFG block ссылается на отсутствующую operation".to_string())?;
        if matches!(&block.terminator, IrTerminator::Return) {
            return_blocks.push(cloned_id.clone());
        }
        blocks.push(IrBasicBlock {
            id: cloned_id.clone(),
            operation_id: cloned_operation_id.clone(),
            terminator: map_terminator(&block.terminator)?,
        });
    }

    if return_blocks.len() != 1 {
        return Err("Поддерживаемое линейное inlining тело должно иметь ровно один Return block".to_string());
    }

    let return_block = function_graph.control_flow.blocks.iter()
        .find(|block| matches!(&block.terminator, IrTerminator::Return))
        .ok_or_else(|| "Return block отсутствует".to_string())?;
    let return_operation = function_graph.operations.iter()
        .find(|operation| operation.id == return_block.operation_id)
        .ok_or_else(|| "Return block ссылается на отсутствующую operation".to_string())?;
    if !matches!(&return_operation.opcode, IrOpcode::Return) {
        return Err("Return block не связан с Return operation".to_string());
    }
    let output = function.outputs.first()
        .ok_or_else(|| "Функция не имеет output".to_string())?;
    let mut return_pins = return_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Input
            && pin.name.eq_ignore_ascii_case(&output.name)
            && pin.data_type == output.data_type
    });
    let return_pin = return_pins.next()
        .ok_or_else(|| "Return operation не имеет соответствующего input pin".to_string())?;
    if return_pins.next().is_some() {
        return Err("Return input pin неоднозначен".to_string());
    }
    let mut return_inputs = return_operation.data_inputs.iter().filter(|input| {
        input.target_pin_id == return_pin.id && input.data_type == output.data_type
    });
    let return_input = return_inputs.next()
        .ok_or_else(|| "Return input не подключён".to_string())?;
    if return_inputs.next().is_some() {
        return Err("Return input имеет несколько источников".to_string());
    }

    let return_value = match &return_input.source {
        IrDataInputSource::Connection { source_node_id, source_pin_id }
            if source_node_id == &entry_operation.source_node_id =>
        {
            let entry_pin = entry_operation.pins.iter().find(|pin| {
                pin.id == *source_pin_id
                    && pin.direction == IrPinDirection::Output
                    && pin.data_type == output.data_type
            }).ok_or_else(|| "Return ссылается на неизвестный Entry output".to_string())?;
            let parameter = function.inputs.iter().find(|pin| {
                pin.name.eq_ignore_ascii_case(&entry_pin.name)
                    && pin.data_type == output.data_type
            }).ok_or_else(|| "Return Entry output не соответствует input функции".to_string())?;
            Some(data_source_to_expression_operand(
                arguments.get(&parameter.name.to_ascii_lowercase())
                    .ok_or_else(|| "Return parameter argument отсутствует".to_string())?,
                output.data_type,
                &caller_graph.id,
            ))
        }
        IrDataInputSource::Connection { source_node_id, source_pin_id } => {
            let value_id = IrValueId {
                graph_id: function_graph.id.clone(),
                node_id: source_node_id.clone(),
                pin_id: source_pin_id.clone(),
            };
            let cloned_value_id = value_id_map.get(&value_id)
                .ok_or_else(|| "Return ссылается на expression без clone mapping".to_string())?;
            Some(IrExpressionOperand::Value(cloned_value_id.clone()))
        }
        IrDataInputSource::Literal { value } => Some(IrExpressionOperand::Literal {
            data_type: output.data_type,
            value: value.clone(),
        }),
        IrDataInputSource::Unbound => return Err("Return value не связан с источником".to_string()),
    };

    let mut edges = Vec::with_capacity(function_graph.edges.len());
    for (index, edge) in function_graph.edges.iter().enumerate() {
        let from_node = operation_node_map.get(&edge.from_node)
            .ok_or_else(|| "Edge from_node отсутствует в operation clone map".to_string())?;
        let to_node = operation_node_map.get(&edge.to_node)
            .ok_or_else(|| "Edge to_node отсутствует в operation clone map".to_string())?;
        edges.push(IrEdge {
            id: format!("{}_edge_{index}", plan.clone_namespace),
            from_node: from_node.clone(),
            from_pin: edge.from_pin.clone(),
            to_node: to_node.clone(),
            to_pin: edge.to_pin.clone(),
            kind: edge.kind,
        });
    }

    // Site plan должен быть получен от тех же source vectors. Устаревший plan
    // не применяется даже если namespace по-прежнему свободен.
    if plan.operation_mappings.len() != function_graph.operations.len()
        || plan.block_mappings.len() != function_graph.control_flow.blocks.len()
        || plan.value_mappings.len() != function_graph.expressions.expressions.len()
    {
        return Err("Inlining site plan устарел: изменился состав Function Graph".to_string());
    }

    Ok(FunctionInliningClone {
        function_id: function_id.to_string(),
        call_graph_id: caller_graph.id.clone(),
        call_node_id: call_operation.source_node_id.clone(),
        clone_namespace: plan.clone_namespace.clone(),
        operations,
        edges,
        expressions,
        entry_blocks,
        blocks,
        return_blocks,
        return_value,
        source_mappings,
    })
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
    let call_sites_by_function = match collect_call_sites(ir, &mut budget) {
        Ok(sites) => sites,
        Err(()) => {
            report.budget_exhausted = true;
            return report;
        }
    };
    let mut reserved_by_graph = BTreeMap::<String, BTreeSet<String>>::new();
    for graph in &ir.graphs {
        let reserved = reserved_by_graph.entry(graph.id.clone()).or_default();
        reserved.extend(graph.operations.iter().map(|operation| operation.source_node_id.clone()));
        reserved.extend(graph.control_flow.blocks.iter().map(|block| block.id.node_id.clone()));
        reserved.extend(graph.expressions.expressions.iter().map(|expression| expression.id.node_id.clone()));
    }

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
                planned_sites: Vec::new(),
            });
            continue;
        };

        let function_call_sites = call_sites_by_function.get(&function.id)
            .cloned()
            .unwrap_or_default();
        let call_sites = function_call_sites.len();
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
        let mut planned_sites = Vec::new();
        if eligible {
            for call_site in &function_call_sites {
                let reserved = reserved_by_graph.entry(call_site.graph_id.clone()).or_default();
                match build_site_plan(graph, &call_site.graph_id, call_site, reserved, &mut budget) {
                    Ok(plan) => planned_sites.push(plan),
                    Err(()) => {
                        report.budget_exhausted = true;
                        break;
                    }
                }
            }
        }
        report.work_items = config.max_work_items.saturating_sub(budget);
        report.candidates_detail.push(FunctionInliningCandidate {
            function_id: function.id.clone(),
            graph_id,
            call_sites,
            operation_count: graph.operations.len(),
            expression_count: graph.expressions.expressions.len(),
            eligible: eligible && !report.budget_exhausted,
            reason: if report.budget_exhausted {
                "исчерпан бюджет подготовки remapping plan".to_string()
            } else {
                reason.err().unwrap_or_else(|| {
                    "Pure scalar linear CFG; no recursion, side effects, locals or unknown operations".to_string()
                })
            },
            planned_sites,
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
    fn deduplicates_call_sites_mirrored_in_operations_and_expressions() {
        use crate::visual::compiler::ir::{
            IrExpression, IrExpressionKind, IrExpressionOperand, IrValueId,
        };

        let (mut ir, cross_graph) = fixture();
        ir.graphs[1].expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "call_add".to_string(),
                pin_id: "return".to_string(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall {
                    function_id: Some("fn_add".to_string()),
                    symbol: "Add".to_string(),
                },
                operands: vec![
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "2".into() },
                ],
            },
        });

        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.candidates_detail[0].call_sites, 1);
    }

    #[test]
    fn plans_deterministic_unique_operation_block_and_value_ids_per_call_site() {
        use crate::visual::compiler::ir::{
            IrExpression, IrExpressionKind, IrPin, IrPinDirection, IrValueId,
        };

        let (mut ir, cross_graph) = fixture();
        let function_graph = &mut ir.graphs[0];
        function_graph.operations[0].pins.push(IrPin {
            id: "result".into(), name: "result".into(),
            data_type: IrType::Integer, direction: IrPinDirection::Output,
        });
        function_graph.expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: function_graph.id.clone(),
                node_id: "entry".into(),
                pin_id: "result".into(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::EntryParameter {
                function_id: "fn_add".into(), parameter_name: "a".into(),
            },
        });

        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.eligible_candidates, 1);
        let candidate = &report.candidates_detail[0];
        assert_eq!(candidate.planned_sites.len(), 1);
        let plan = &candidate.planned_sites[0];
        assert_eq!(plan.clone_graph_id, "eventGraph");
        assert_eq!(plan.operation_mappings.len(), 2);
        assert_eq!(plan.block_mappings.len(), 2);
        assert_eq!(plan.value_mappings.len(), 1);

        let cloned_ids = plan.operation_mappings.iter()
            .map(|mapping| mapping.cloned_id.clone())
            .chain(plan.block_mappings.iter().map(|mapping| mapping.cloned_id.clone()))
            .chain(plan.value_mappings.iter().map(|mapping| mapping.cloned_id.clone()))
            .collect::<BTreeSet<_>>();
        let total_ids = plan.operation_mappings.len()
            + plan.block_mappings.len()
            + plan.value_mappings.len();
        assert_eq!(cloned_ids.len(), total_ids);
        assert!(cloned_ids.iter().all(|id| id.starts_with("eventGraph::")));

        let repeated = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(candidate.planned_sites, repeated.candidates_detail[0].planned_sites);
    }

    fn materializable_add_fixture() -> (VisualIr, CrossGraphOptimizationReport) {
        use crate::visual::compiler::ir::{
            ArithmeticOperation, IrDataInput, IrDataInputSource, IrEdge, IrEdgeKind,
            IrExpression, IrExpressionKind, IrExpressionOperand, IrOperation, IrPin,
            IrPinDirection, IrValueId,
        };

        let function_id = "fn_add".to_string();
        let function_graph_id = "function:fn_add".to_string();
        let mut function_ir = IrFunction {
            id: function_id.clone(),
            name: "Add".to_string(),
            pure: true,
            inputs: vec![
                IrPin { id: "arg_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                IrPin { id: "arg_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
            ],
            outputs: vec![
                IrPin { id: "result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output },
            ],
            local_variables: Vec::new(),
        };

        let entry = IrOperation {
            id: OperationId { graph_id: function_graph_id.clone(), node_id: "entry".into(), ordinal: 0 },
            source_node_id: "entry".into(),
            opcode: IrOpcode::Entry,
            title: "Entry".into(),
            pins: vec![
                IrPin { id: "entry_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Output },
                IrPin { id: "entry_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Output },
            ],
            data_inputs: Vec::new(),
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        let add = IrOperation {
            id: OperationId { graph_id: function_graph_id.clone(), node_id: "add".into(), ordinal: 0 },
            source_node_id: "add".into(),
            opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
            title: "Add".into(),
            pins: vec![
                IrPin { id: "left".into(), name: "left".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                IrPin { id: "right".into(), name: "right".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                IrPin { id: "sum".into(), name: "sum".into(), data_type: IrType::Integer, direction: IrPinDirection::Output },
            ],
            data_inputs: vec![
                IrDataInput {
                    target_pin_id: "left".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "entry".into(), source_pin_id: "entry_a".into() },
                },
                IrDataInput {
                    target_pin_id: "right".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "entry".into(), source_pin_id: "entry_b".into() },
                },
            ],
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        let ret = IrOperation {
            id: OperationId { graph_id: function_graph_id.clone(), node_id: "return".into(), ordinal: 0 },
            source_node_id: "return".into(),
            opcode: IrOpcode::Return,
            title: "Return".into(),
            pins: vec![
                IrPin { id: "return_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
            ],
            data_inputs: vec![
                IrDataInput {
                    target_pin_id: "return_result".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "add".into(), source_pin_id: "sum".into() },
                },
            ],
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };

        let entry_id = IrBlockId { graph_id: function_graph_id.clone(), node_id: "entry".into() };
        let add_id = IrBlockId { graph_id: function_graph_id.clone(), node_id: "add".into() };
        let return_id = IrBlockId { graph_id: function_graph_id.clone(), node_id: "return".into() };
        let function_graph = IrGraph {
            id: function_graph_id.clone(),
            kind: IrGraphKind::Function { function_id: function_id.clone() },
            operations: vec![entry, add, ret],
            edges: vec![
                IrEdge { id: "entry-add".into(), from_node: "entry".into(), from_pin: "then".into(), to_node: "add".into(), to_pin: "exec".into(), kind: IrEdgeKind::Execution },
                IrEdge { id: "add-return".into(), from_node: "add".into(), from_pin: "then".into(), to_node: "return".into(), to_pin: "exec".into(), kind: IrEdgeKind::Execution },
            ],
            expressions: super::super::ir::IrExpressionGraph {
                expressions: vec![
                    IrExpression {
                        id: IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_a".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::EntryParameter { function_id: function_id.clone(), parameter_name: "a".into() },
                    },
                    IrExpression {
                        id: IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_b".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::EntryParameter { function_id: function_id.clone(), parameter_name: "b".into() },
                    },
                    IrExpression {
                        id: IrValueId { graph_id: function_graph_id.clone(), node_id: "add".into(), pin_id: "sum".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::Operation {
                            opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
                            operands: vec![
                                IrExpressionOperand::Value(IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_a".into() }),
                                IrExpressionOperand::Value(IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_b".into() }),
                            ],
                        },
                    },
                ],
            },
            control_flow: IrControlFlowGraph {
                entry_blocks: vec![entry_id.clone()],
                blocks: vec![
                    IrBasicBlock {
                        id: entry_id.clone(),
                        operation_id: OperationId { graph_id: function_graph_id.clone(), node_id: "entry".into(), ordinal: 0 },
                        terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: add_id.clone(), source_pin_id: "then".into() } },
                    },
                    IrBasicBlock {
                        id: add_id.clone(),
                        operation_id: OperationId { graph_id: function_graph_id.clone(), node_id: "add".into(), ordinal: 0 },
                        terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: return_id.clone(), source_pin_id: "then".into() } },
                    },
                    IrBasicBlock {
                        id: return_id.clone(),
                        operation_id: OperationId { graph_id: function_graph_id.clone(), node_id: "return".into(), ordinal: 0 },
                        terminator: IrTerminator::Return,
                    },
                ],
            },
        };

        let caller_operation = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "call_add".into(), ordinal: 0 },
            source_node_id: "call_add".into(),
            opcode: IrOpcode::FunctionCall { function_id: Some(function_id.clone()), symbol: "Add".into() },
            title: "Add".into(),
            pins: vec![
                IrPin { id: "call_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                IrPin { id: "call_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input },
                IrPin { id: "call_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output },
            ],
            data_inputs: vec![
                IrDataInput { target_pin_id: "call_a".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "19".into() } },
                IrDataInput { target_pin_id: "call_b".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "23".into() } },
            ],
            pin_values: Default::default(),
            variable_id: None,
            function_id: Some(function_id.clone()),
        };
        let caller_graph = IrGraph {
            id: "eventGraph".into(),
            kind: IrGraphKind::Event,
            operations: vec![caller_operation],
            edges: Vec::new(),
            expressions: Default::default(),
            control_flow: Default::default(),
        };

        function_ir.pure = true;
        let ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "Function inline clone".into(),
            globals: Vec::new(),
            functions: vec![function_ir],
            graphs: vec![function_graph, caller_graph],
        };
        (ir, CrossGraphOptimizationReport::default())
    }

    #[test]
    fn materializes_deep_clone_with_parameter_substitution_and_remapped_cfg() {
        let (ir, cross_graph) = materializable_add_fixture();
        let eligibility = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        let candidate = &eligibility.candidates_detail[0];
        assert!(candidate.eligible, "Candidate rejected: {}", candidate.reason);
        assert_eq!(candidate.planned_sites.len(), 1);

        let cloned = materialize_function_inline_clone(
            &ir,
            "fn_add",
            &candidate.planned_sites[0],
            &cross_graph,
            FunctionInliningConfig::default(),
        ).expect("Deep clone должен успешно материализоваться");

        assert_eq!(cloned.operations.len(), 3);
        assert_eq!(cloned.edges.len(), 2);
        assert_eq!(cloned.blocks.len(), 3);
        assert_eq!(cloned.entry_blocks.len(), 1);
        assert_eq!(cloned.return_blocks.len(), 1);
        assert_eq!(cloned.expressions.len(), 1);
        assert_eq!(cloned.source_mappings.len(), 3);

        let add_operation = cloned.operations.iter()
            .find(|operation| matches!(&operation.opcode, IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add)))
            .expect("Cloned Add operation должен существовать");
        assert_eq!(add_operation.data_inputs.len(), 2);
        assert!(add_operation.data_inputs.iter().all(|input| {
            matches!(&input.source, IrDataInputSource::Literal { .. })
        }));
        assert_eq!(add_operation.data_inputs[0].source, IrDataInputSource::Literal { value: "19".into() });
        assert_eq!(add_operation.data_inputs[1].source, IrDataInputSource::Literal { value: "23".into() });

        let expression = &cloned.expressions[0];
        assert!(matches!(
            &expression.kind,
            IrExpressionKind::Operation { operands, .. }
                if operands == &vec![
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "19".into() },
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "23".into() },
                ]
        ));

        let return_value = cloned.return_value.as_ref().expect("Function должен вернуть expression");
        assert!(matches!(return_value, IrExpressionOperand::Value(value)
            if value.graph_id == "eventGraph"
                && value.node_id.starts_with("__se_inline_")
                && value.node_id.contains("_value_")));

        assert!(cloned.blocks.iter().all(|block| block.id.graph_id == "eventGraph"));
        assert!(cloned.blocks.iter().all(|block| block.operation_id.graph_id == "eventGraph"));
        assert!(cloned.expressions.iter().all(|value| value.id.graph_id == "eventGraph"));
        assert!(cloned.operations.iter().all(|operation| operation.id.graph_id == "eventGraph"));
        assert!(cloned.edges.iter().all(|edge| edge.id.starts_with("__se_inline_")));
    }

    #[test]
    fn rejects_stale_inline_plan_when_function_body_changes() {
        let (mut ir, cross_graph) = materializable_add_fixture();
        let eligibility = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        let plan = eligibility.candidates_detail[0].planned_sites[0].clone();
        ir.graphs[0].operations.pop();

        let error = materialize_function_inline_clone(
            &ir, "fn_add", &plan, &cross_graph, FunctionInliningConfig::default()
        ).expect_err("Устаревший plan должен отклоняться");
        assert!(error.contains("Function Graph") || error.contains("CFG"));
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
