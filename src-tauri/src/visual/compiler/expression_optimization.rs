//! Анализ живых Expression Value и безопасное Expression DCE.
//!
//! Удаляются только выражения, результат которых не используется сохранёнными
//! операциями или CFG terminators. Вызовы и неизвестные opcode считаются
//! потенциально имеющими побочные эффекты и сохраняются консервативно.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use super::ir::{
    IrExpression, IrExpressionKind, IrExpressionOperand, IrGraph, IrOpcode, IrTerminator,
    IrValueId,
};

/// Детерминированный план разрешения Expression Value dependencies.
///
/// Индексы execution_order ссылаются на исходный вектор expressions.
/// Сам IR не переставляется: стабильные Value ID и SourceMap ownership остаются
/// неизменными. Expressions с неизвестными зависимостями или циклами блокируются.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpressionDependencyReport {
    pub execution_order: Vec<usize>,
    pub dependency_edges: usize,
    pub unresolved_dependencies: usize,
    pub blocked_expressions: usize,
    pub work_items: usize,
    pub budget_exhausted: bool,
}

/// Строит ограниченный topological schedule по Expression Value dependencies.
///
/// Value edges направлены от producer к consumer. Provenance operands уже
/// свёрнутого Constant не считается runtime dependency. Неизвестные/чужие
/// Value ID и циклы не исправляются догадками: соответствующая ветка пропускается.
pub fn resolve_expression_dependencies(
    graph: &IrGraph,
    max_work_items: usize,
) -> ExpressionDependencyReport {
    let expressions = &graph.expressions.expressions;
    let expression_count = expressions.len();
    if expression_count == 0 {
        return ExpressionDependencyReport::default();
    }

    let mut report = ExpressionDependencyReport::default();
    let mut index_by_id = HashMap::<IrValueId, usize>::with_capacity(expression_count);
    let mut duplicate_ids = 0usize;

    for (index, expression) in expressions.iter().enumerate() {
        report.work_items = report.work_items.saturating_add(1);
        if report.work_items > max_work_items {
            report.budget_exhausted = true;
            report.blocked_expressions = expression_count;
            return report;
        }
        if index_by_id.insert(expression.id.clone(), index).is_some() {
            duplicate_ids = duplicate_ids.saturating_add(1);
        }
    }

    // Дубликат ID делает любой lookup неоднозначным — не строим частичный DAG.
    if duplicate_ids > 0 {
        report.unresolved_dependencies = duplicate_ids;
        report.blocked_expressions = expression_count;
        return report;
    }

    let mut indegree = vec![0usize; expression_count];
    let mut dependents = vec![Vec::<usize>::new(); expression_count];
    let mut invalid_consumers = HashSet::<usize>::new();

    for (consumer_index, expression) in expressions.iter().enumerate() {
        let IrExpressionKind::Operation { operands, .. } = &expression.kind else {
            continue;
        };

        for operand in operands {
            let IrExpressionOperand::Value(dependency_id) = operand else {
                continue;
            };

            report.work_items = report.work_items.saturating_add(1);
            if report.work_items > max_work_items {
                report.execution_order.clear();
                report.budget_exhausted = true;
                report.blocked_expressions = expression_count;
                return report;
            }

            if dependency_id.graph_id != graph.id {
                report.unresolved_dependencies = report.unresolved_dependencies.saturating_add(1);
                invalid_consumers.insert(consumer_index);
                continue;
            }

            let Some(&dependency_index) = index_by_id.get(dependency_id) else {
                report.unresolved_dependencies = report.unresolved_dependencies.saturating_add(1);
                invalid_consumers.insert(consumer_index);
                continue;
            };

            indegree[consumer_index] = indegree[consumer_index].saturating_add(1);
            dependents[dependency_index].push(consumer_index);
            report.dependency_edges = report.dependency_edges.saturating_add(1);
        }
    }

    // BTreeSet обеспечивает одинаковый порядок при одинаковом IR.
    let mut ready = BTreeSet::<usize>::new();
    for index in 0..expression_count {
        if indegree[index] == 0 && !invalid_consumers.contains(&index) {
            ready.insert(index);
        }
    }

    while let Some(producer_index) = ready.pop_first() {
        report.execution_order.push(producer_index);

        for &consumer_index in &dependents[producer_index] {
            indegree[consumer_index] = indegree[consumer_index].saturating_sub(1);
            if indegree[consumer_index] == 0 && !invalid_consumers.contains(&consumer_index) {
                ready.insert(consumer_index);
            }
        }
    }

    report.blocked_expressions =
        expression_count.saturating_sub(report.execution_order.len());
    report
}

/// Статистика анализа живых значений и удаления выражений.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpressionLivenessReport {
    /// Значения, достижимые от реальных потребителей или побочных эффектов.
    pub live_expressions: usize,
    /// Безопасно удалённые неиспользуемые выражения.
    pub eliminated_expressions: usize,
    /// Выражения, сохранённые из-за неизвестной/потенциально побочной семантики.
    pub preserved_side_effect_expressions: usize,
}

/// Только эти opcode имеют явно доказанную чистую семантику.
/// Любой новый opcode по умолчанию должен считаться потенциально побочным.
fn is_proven_pure(opcode: &IrOpcode) -> bool {
    matches!(
        opcode,
        IrOpcode::Arithmetic(_)
            | IrOpcode::Compare(_)
            | IrOpcode::Logic(_)
            | IrOpcode::ToFloat
            | IrOpcode::ToInteger
            | IrOpcode::MakeVector3
            | IrOpcode::BreakVector3
            | IrOpcode::MakeVector2
            | IrOpcode::BreakVector2
    )
}

fn push_operand(operand: &IrExpressionOperand, pending: &mut VecDeque<IrValueId>) {
    if let IrExpressionOperand::Value(value_id) = operand {
        pending.push_back(value_id.clone());
    }
}

fn expression_operands(expression: &IrExpression) -> &[IrExpressionOperand] {
    match &expression.kind {
        IrExpressionKind::Operation { operands, .. } => operands,
        // Provenance константы предназначен для аудита, а не для runtime.
        // Исходные вычисления не становятся live только из-за provenance.
        IrExpressionKind::Constant { .. }
        | IrExpressionKind::EventParameter { .. }
        | IrExpressionKind::EntryParameter { .. }
        | IrExpressionKind::VariableRead { .. } => &[],
    }
}

/// Определяет live expressions и удаляет мёртвые значения из одного графа.
///
/// Если граф не содержит Operations, сохраняем выражения: это поддерживает
/// изолированные Expression IR fixtures и будущие pure graph outputs, пока
/// их контракт не представлен отдельными output roots в IR.
pub fn eliminate_dead_expressions(graph: &mut IrGraph) -> ExpressionLivenessReport {
    if graph.operations.is_empty() || graph.expressions.expressions.is_empty() {
        return ExpressionLivenessReport {
            live_expressions: graph.expressions.expressions.len(),
            ..ExpressionLivenessReport::default()
        };
    }

    let expressions_by_id = graph
        .expressions
        .expressions
        .iter()
        .map(|expression| (expression.id.clone(), expression))
        .collect::<HashMap<_, _>>();

    let mut pending = VecDeque::<IrValueId>::new();

    // Входы всех сохранённых операций — реальные потребители Data Values.
    for operation in &graph.operations {
        for input in &operation.data_inputs {
            if let super::ir::IrDataInputSource::Connection {
                source_node_id,
                source_pin_id,
            } = &input.source
            {
                pending.push_back(IrValueId {
                    graph_id: graph.id.clone(),
                    node_id: source_node_id.clone(),
                    pin_id: source_pin_id.clone(),
                });
            }
        }
    }

    // Branch condition также является корнем, даже если его нет среди
    // operation.data_inputs из-за отдельного представления CFG terminator.
    for block in &graph.control_flow.blocks {
        if let IrTerminator::Branch { condition, .. } = &block.terminator {
            push_operand(condition, &mut pending);
        }
    }

    // Параметры Entry/Event являются публичными выходами графа:
    // их потребители находятся за пределами текущего IrGraph (например,
    // вызывающий FunctionCall или runtime event dispatcher), поэтому обычные
    // data_inputs не отражают их использование. Всегда сохраняем эти значения.
    for expression in &graph.expressions.expressions {
        if matches!(
            &expression.kind,
            IrExpressionKind::EntryParameter { .. } | IrExpressionKind::EventParameter { .. }
        ) {
            pending.push_back(expression.id.clone());
        }
    }

    // Side-effect expressions — корни независимо от использования результата.
    // Native/Function calls, variable reads/writes, event access и новые opcode
    // нельзя удалять без отдельного доказательства чистоты.
    let mut preserved_side_effect_expressions = 0usize;
    for expression in &graph.expressions.expressions {
        if let IrExpressionKind::Operation { opcode, .. } = &expression.kind {
            if !is_proven_pure(opcode) {
                pending.push_back(expression.id.clone());
                preserved_side_effect_expressions =
                    preserved_side_effect_expressions.saturating_add(1);
            }
        }
    }

    let mut live = HashSet::<IrValueId>::new();
    while let Some(value_id) = pending.pop_front() {
        if !live.insert(value_id.clone()) {
            continue;
        }

        let Some(expression) = expressions_by_id.get(&value_id) else {
            // Отсутствующая ссылка будет обработана IR validation/backend.
            // DCE не маскирует её и не создаёт фиктивное значение.
            continue;
        };

        for operand in expression_operands(expression) {
            push_operand(operand, &mut pending);
        }
    }

    let original_count = graph.expressions.expressions.len();
    graph
        .expressions
        .expressions
        .retain(|expression| live.contains(&expression.id));

    ExpressionLivenessReport {
        live_expressions: graph.expressions.expressions.len(),
        eliminated_expressions: original_count.saturating_sub(graph.expressions.expressions.len()),
        preserved_side_effect_expressions,
    }
}


/// Проверяет чистоту значения рекурсивно. Параметры графа являются стабильными
/// входами; VariableRead, Constant provenance и неизвестные opcode не CSE-ятся.
fn is_expression_pure(
    value_id: &IrValueId,
    expressions: &HashMap<IrValueId, IrExpression>,
    visiting: &mut HashSet<IrValueId>,
    memo: &mut HashMap<IrValueId, bool>,
) -> bool {
    if let Some(result) = memo.get(value_id) {
        return *result;
    }
    if !visiting.insert(value_id.clone()) {
        return false;
    }

    let result = expressions.get(value_id).is_some_and(|expression| {
        match &expression.kind {
            IrExpressionKind::EntryParameter { .. } | IrExpressionKind::EventParameter { .. } => true,
            IrExpressionKind::Operation { opcode, operands } if is_proven_pure(opcode) => {
                operands.iter().all(|operand| match operand {
                    IrExpressionOperand::Value(dependency) => {
                        is_expression_pure(dependency, expressions, visiting, memo)
                    }
                    IrExpressionOperand::Literal { .. } => true,
                    IrExpressionOperand::Unbound { .. } => false,
                })
            }
            // Чтение изменяемого состояния и provenance констант не объединяем.
            IrExpressionKind::VariableRead { .. }
            | IrExpressionKind::Constant { .. }
            | IrExpressionKind::Operation { .. } => false,
        }
    });

    visiting.remove(value_id);
    memo.insert(value_id.clone(), result);
    result
}

fn rewrite_value(value_id: &mut IrValueId, aliases: &HashMap<IrValueId, IrValueId>) {
    let mut current = value_id.clone();
    let mut visited = HashSet::new();
    while let Some(next) = aliases.get(&current) {
        if !visited.insert(current.clone()) {
            break;
        }
        current = next.clone();
    }
    *value_id = current;
}

/// Объединяет идентичные доказанно чистые выражения в пределах одного графа.
///
/// Сохраняет ID канонического producer, provenance SourceMap и визуальные
/// Edges. Все IR-потребители переписываются на канонический Value ID.
pub fn eliminate_common_subexpressions(graph: &mut IrGraph) -> usize {
    if graph.expressions.expressions.len() < 2 {
        return 0;
    }

    let expressions_by_id = graph.expressions.expressions.iter()
        .map(|expression| (expression.id.clone(), expression.clone()))
        .collect::<HashMap<_, _>>();
    let mut purity_memo = HashMap::<IrValueId, bool>::new();
    let mut aliases = HashMap::<IrValueId, IrValueId>::new();
    let mut canonical = HashMap::<String, IrValueId>::new();

    for expression in &mut graph.expressions.expressions {
        if let IrExpressionKind::Operation { operands, .. } = &mut expression.kind {
            for operand in operands {
                if let IrExpressionOperand::Value(value_id) = operand {
                    rewrite_value(value_id, &aliases);
                }
            }
        }

        let IrExpressionKind::Operation { opcode, operands } = &expression.kind else {
            continue;
        };
        if !is_proven_pure(&opcode) {
            continue;
        }

        let mut visiting = HashSet::new();
        if !is_expression_pure(&expression.id, &expressions_by_id, &mut visiting, &mut purity_memo) {
            continue;
        }

        // Debug-представление включает тип, opcode и уже канонизированные
        // операнды; это исключает слияние значений разных типов.
        let key = format!("{:?}|{:?}|{:?}", expression.data_type, opcode, operands);
        if let Some(canonical_id) = canonical.get(&key) {
            if canonical_id != &expression.id {
                aliases.insert(expression.id.clone(), canonical_id.clone());
            }
        } else {
            canonical.insert(key, expression.id.clone());
        }
    }

    if aliases.is_empty() {
        return 0;
    }

    // Переписываем вложенные Expression dependencies.
    for expression in &mut graph.expressions.expressions {
        match &mut expression.kind {
            IrExpressionKind::Operation { operands, .. }
            | IrExpressionKind::Constant { operands, .. } => {
                for operand in operands {
                    if let IrExpressionOperand::Value(value_id) = operand {
                        rewrite_value(value_id, &aliases);
                    }
                }
            }
            _ => {}
        }
    }

    // Переписываем Data Flow потребителей, не меняя исходные Visual Edges.
    for operation in &mut graph.operations {
        for input in &mut operation.data_inputs {
            if let super::ir::IrDataInputSource::Connection { source_node_id, source_pin_id } = &mut input.source {
                let mut value_id = IrValueId {
                    graph_id: graph.id.clone(),
                    node_id: source_node_id.clone(),
                    pin_id: source_pin_id.clone(),
                };
                rewrite_value(&mut value_id, &aliases);
                *source_node_id = value_id.node_id;
                *source_pin_id = value_id.pin_id;
            }
        }
    }

    // Branch condition — отдельный IR consumer.
    for block in &mut graph.control_flow.blocks {
        if let IrTerminator::Branch { condition: IrExpressionOperand::Value(value_id), .. } = &mut block.terminator {
            rewrite_value(value_id, &aliases);
        }
    }

    let original_count = graph.expressions.expressions.len();
    graph.expressions.expressions.retain(|expression| !aliases.contains_key(&expression.id));
    original_count.saturating_sub(graph.expressions.expressions.len())
}

#[cfg(test)]
mod tests {
    use super::{eliminate_common_subexpressions, eliminate_dead_expressions};
    use crate::visual::compiler::ir::{
        ArithmeticOperation, IrDataInput, IrDataInputSource, IrExpression, IrExpressionGraph,
        IrExpressionKind, IrExpressionOperand, IrGraph, IrGraphKind, IrOpcode, IrOperation,
        IrType, IrValueId,
    };

    fn value(node: &str) -> IrValueId {
        IrValueId {
            graph_id: "eventGraph".to_string(),
            node_id: node.to_string(),
            pin_id: "result".to_string(),
        }
    }

    fn arithmetic(node: &str, left: i32, right: i32) -> IrExpression {
        IrExpression {
            id: value(node),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: left.to_string(),
                    },
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: right.to_string(),
                    },
                ],
            },
        }
    }

    fn consumer(source: &str) -> IrOperation {
        IrOperation {
            id: super::super::ir::OperationId {
                graph_id: "eventGraph".to_string(),
                node_id: "print".to_string(),
                ordinal: 0,
            },
            source_node_id: "print".to_string(),
            opcode: IrOpcode::Print,
            title: "Print".to_string(),
            pins: Vec::new(),
            data_inputs: vec![IrDataInput {
                target_pin_id: "value".to_string(),
                data_type: IrType::Integer,
                source: IrDataInputSource::Connection {
                    source_node_id: source.to_string(),
                    source_pin_id: "result".to_string(),
                },
            }],
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        }
    }

    fn graph(expressions: Vec<IrExpression>, operations: Vec<IrOperation>) -> IrGraph {
        IrGraph {
            id: "eventGraph".to_string(),
            kind: IrGraphKind::Event,
            operations,
            edges: Vec::new(),
            expressions: IrExpressionGraph { expressions },
            control_flow: Default::default(),
        }
    }

    #[test]
    fn dependency_resolver_schedules_producers_before_multi_input_consumer() {
        use super::resolve_expression_dependencies;
        use crate::visual::compiler::ir::{
            ArithmeticOperation, IrExpression, IrExpressionKind, IrExpressionOperand,
        };

        let consumer = IrExpression {
            id: value("consumer"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Value(value("left")),
                    IrExpressionOperand::Value(value("right")),
                ],
            },
        };
        let graph = graph(
            vec![consumer, arithmetic("left", 2, 3), arithmetic("right", 4, 5)],
            Vec::new(),
        );
        let report = resolve_expression_dependencies(&graph, 100);

        assert_eq!(report.execution_order, vec![1, 2, 0]);
        assert_eq!(report.dependency_edges, 2);
        assert_eq!(report.unresolved_dependencies, 0);
        assert_eq!(report.blocked_expressions, 0);
        assert!(!report.budget_exhausted);
    }

    #[test]
    fn dependency_resolver_blocks_missing_and_cross_graph_values() {
        use super::resolve_expression_dependencies;
        use crate::visual::compiler::ir::{
            ArithmeticOperation, IrExpression, IrExpressionKind, IrExpressionOperand,
        };

        let invalid = IrExpression {
            id: value("consumer"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Value(IrValueId {
                        graph_id: "otherGraph".into(),
                        node_id: "producer".into(),
                        pin_id: "result".into(),
                    }),
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                ],
            },
        };
        let graph = graph(vec![invalid], Vec::new());
        let report = resolve_expression_dependencies(&graph, 100);

        assert!(report.execution_order.is_empty());
        assert_eq!(report.unresolved_dependencies, 1);
        assert_eq!(report.blocked_expressions, 1);
    }

    #[test]
    fn dependency_resolver_blocks_cycles_without_partial_schedule() {
        use super::resolve_expression_dependencies;
        use crate::visual::compiler::ir::{
            ArithmeticOperation, IrExpression, IrExpressionKind, IrExpressionOperand,
        };

        let first = IrExpression {
            id: value("first"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Value(value("second")),
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                ],
            },
        };
        let second = IrExpression {
            id: value("second"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Value(value("first")),
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                ],
            },
        };
        let graph = graph(vec![first, second], Vec::new());
        let report = resolve_expression_dependencies(&graph, 100);

        assert!(report.execution_order.is_empty());
        assert_eq!(report.blocked_expressions, 2);
    }

    #[test]
    fn dependency_resolver_stops_at_its_work_budget() {
        use super::resolve_expression_dependencies;

        let graph = graph(vec![arithmetic("value", 1, 2)], Vec::new());
        let report = resolve_expression_dependencies(&graph, 0);

        assert!(report.budget_exhausted);
        assert!(report.execution_order.is_empty());
        assert_eq!(report.blocked_expressions, 1);
    }

    #[test]
    fn preserves_function_entry_parameters_as_graph_outputs() {
        use crate::visual::compiler::lowering::lower_visual_project_json;

        const FIXTURE: &str = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");
        let graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| graph.id == "function:fn_calculate_score")
            .expect("Fixture должен содержать Function Graph");

        let parameter_ids = graph
            .expressions
            .expressions
            .iter()
            .filter_map(|expression| {
                matches!(&expression.kind, IrExpressionKind::EntryParameter { .. })
                    .then_some(expression.id.clone())
            })
            .collect::<Vec<_>>();
        assert!(!parameter_ids.is_empty(), "Fixture должен содержать EntryParameter");

        eliminate_dead_expressions(graph);

        for parameter_id in parameter_ids {
            assert!(
                graph.expressions.expressions.iter().any(|expression| expression.id == parameter_id),
                "EntryParameter должен оставаться доступным как выход Function Graph"
            );
        }
    }

    #[test]
    fn cse_merges_identical_pure_values_and_rewrites_consumers() {
        let mut graph = graph(
            vec![arithmetic("first", 4, 5), arithmetic("second", 4, 5)],
            vec![consumer("second")],
        );

        let removed = eliminate_common_subexpressions(&mut graph);

        assert_eq!(removed, 1);
        assert_eq!(graph.expressions.expressions.len(), 1);
        assert_eq!(graph.expressions.expressions[0].id, value("first"));
        let source = &graph.operations[0].data_inputs[0].source;
        assert!(matches!(
            source,
            IrDataInputSource::Connection { source_node_id, .. } if source_node_id == "first"
        ));
    }

    #[test]
    fn cse_does_not_merge_variable_reads_or_side_effect_calls() {
        let variable_read = |node: &str| IrExpression {
            id: value(node),
            data_type: IrType::Integer,
            kind: IrExpressionKind::VariableRead {
                variable_id: Some("score".to_string()),
            },
        };
        let call = |node: &str| IrExpression {
            id: value(node),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::NativeCall { symbol: "ReadScore".to_string() },
                operands: Vec::new(),
            },
        };
        let mut graph = graph(
            vec![
                variable_read("read_a"),
                variable_read("read_b"),
                call("call_a"),
                call("call_b"),
            ],
            vec![consumer("read_a")],
        );

        assert_eq!(eliminate_common_subexpressions(&mut graph), 0);
        assert_eq!(graph.expressions.expressions.len(), 4);
    }

    #[test]
    fn removes_unused_pure_expressions_and_keeps_transitive_dependencies() {
        let mut graph = graph(
            vec![
                arithmetic("used", 2, 3),
                arithmetic("unused", 8, 9),
            ],
            vec![consumer("used")],
        );

        let report = eliminate_dead_expressions(&mut graph);

        assert_eq!(report.live_expressions, 1);
        assert_eq!(report.eliminated_expressions, 1);
        assert_eq!(graph.expressions.expressions[0].id, value("used"));
    }

    #[test]
    fn preserves_call_expressions_even_when_their_result_is_unused() {
        let call = IrExpression {
            id: value("native_call"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::NativeCall {
                    symbol: "UpdateScore".to_string(),
                },
                operands: Vec::new(),
            },
        };
        let mut graph = graph(vec![call], vec![consumer("missing_value")]);

        let report = eliminate_dead_expressions(&mut graph);

        assert_eq!(report.eliminated_expressions, 0);
        assert_eq!(report.preserved_side_effect_expressions, 1);
        assert_eq!(graph.expressions.expressions.len(), 1);
    }

    #[test]
    fn preserves_expression_chain_required_by_consumer() {
        let root = IrExpression {
            id: value("root"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Value(value("dependency")),
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: "1".to_string(),
                    },
                ],
            },
        };
        let dependency = arithmetic("dependency", 3, 4);
        let mut graph = graph(vec![root, dependency], vec![consumer("root")]);

        let report = eliminate_dead_expressions(&mut graph);

        assert_eq!(report.live_expressions, 2);
        assert_eq!(report.eliminated_expressions, 0);
    }
}
