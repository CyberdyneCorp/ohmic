//! Executes compute shaders from naga's intermediate representation, one invocation at a time.
//!
//! It stands in for a GPU that follows IEEE 754 exactly, so the arithmetic in the shaders can be
//! compared with the Rust reference in ordinary tests. It covers what our shaders use and panics
//! on anything else. It says nothing about what a real driver does.

use naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, MathFunction, Module, Scalar,
    ScalarKind, Statement, SwitchValue, TypeInner, UnaryOperator,
};

/// A WGSL value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    F32(f32),
    F64(f64),
    U32(u32),
    I32(i32),
    Bool(bool),
    /// A vector, array or structure.
    Composite(Vec<Value>),
    /// A place in a variable: which one, then the index at each level.
    Pointer(Root, Vec<usize>),
}

/// The variable a pointer starts from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Root {
    Global(usize),
    Local(usize),
}

impl Value {
    pub(crate) fn vector(items: impl IntoIterator<Item = f32>) -> Self {
        Self::Composite(items.into_iter().map(Self::F32).collect())
    }

    pub(crate) fn as_u32(&self) -> u32 {
        match self {
            Self::U32(x) => *x,
            other => panic!("not a u32: {other:?}"),
        }
    }

    pub(crate) fn as_f32(&self) -> f32 {
        match self {
            Self::F32(x) => *x,
            other => panic!("not an f32: {other:?}"),
        }
    }

    pub(crate) fn items(&self) -> &[Value] {
        match self {
            Self::Composite(items) => items,
            other => panic!("not a composite: {other:?}"),
        }
    }

    fn index(&self) -> usize {
        match self {
            Self::U32(x) => *x as usize,
            Self::I32(x) => usize::try_from(*x).unwrap(),
            other => panic!("not an index: {other:?}"),
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Self::Bool(x) => *x,
            other => panic!("not a bool: {other:?}"),
        }
    }

    fn at(&self, path: &[usize]) -> &Self {
        path.iter().fold(self, |value, &i| &value.items()[i])
    }

    fn at_mut(&mut self, path: &[usize]) -> &mut Self {
        path.iter().fold(self, |value, &i| match value {
            Self::Composite(items) => &mut items[i],
            other => panic!("not a composite: {other:?}"),
        })
    }
}

/// A shader with its global variables, in the order of their declaration.
pub(crate) struct Machine<'a> {
    pub(crate) module: &'a Module,
    pub(crate) globals: Vec<Value>,
    /// Replace subnormal `f32` results by zero, as GPUs may.
    pub(crate) flush_subnormals: bool,
}

struct Frame<'a> {
    function: &'a Function,
    arguments: Vec<Value>,
    locals: Vec<Value>,
    results: Vec<Option<Value>>,
}

enum Flow {
    Next,
    Break,
    Continue,
    Return(Option<Value>),
}

impl Machine<'_> {
    /// Runs the only entry point for one global invocation.
    pub(crate) fn invoke(&mut self, x: u32) {
        let module = self.module;
        let [entry] = module.entry_points.as_slice() else { panic!("expected one entry point") };
        let id = Value::Composite([x, 0, 0].map(Value::U32).to_vec());
        self.call(&entry.function, vec![id]);
    }

    fn call(&mut self, function: &Function, arguments: Vec<Value>) -> Option<Value> {
        let mut frame = Frame {
            function,
            arguments,
            locals: Vec::new(),
            results: vec![None; function.expressions.len()],
        };
        for (_, local) in function.local_variables.iter() {
            let value = match local.init {
                Some(init) => self.value(&frame, init),
                None => self.zero(local.ty),
            };
            frame.locals.push(value);
        }
        match self.block(&mut frame, &function.body) {
            Flow::Return(value) => value,
            _ => None,
        }
    }

    fn block(&mut self, frame: &mut Frame<'_>, block: &Block) -> Flow {
        for statement in block.iter() {
            let flow = self.statement(frame, statement);
            if !matches!(flow, Flow::Next) {
                return flow;
            }
        }
        Flow::Next
    }

    fn statement(&mut self, frame: &mut Frame<'_>, statement: &Statement) -> Flow {
        match statement {
            Statement::Emit(range) => {
                for handle in range.clone() {
                    let value = self.evaluate(frame, handle);
                    frame.results[handle.index()] = Some(value);
                }
            }
            Statement::Block(block) => return self.block(frame, block),
            Statement::If { condition, accept, reject } => {
                let taken = self.value(frame, *condition).as_bool();
                return self.block(frame, if taken { accept } else { reject });
            }
            Statement::Switch { selector, cases } => {
                let selected = self.value(frame, *selector).as_u32();
                assert!(cases.iter().all(|c| !c.fall_through), "fall-through is not covered");
                let case = cases
                    .iter()
                    .find(|c| c.value == SwitchValue::U32(selected))
                    .or_else(|| cases.iter().find(|c| c.value == SwitchValue::Default));
                return match self.block(frame, &case.unwrap().body) {
                    Flow::Break => Flow::Next,
                    flow => flow,
                };
            }
            Statement::Loop { body, continuing, break_if: None } => loop {
                match self.block(frame, body) {
                    Flow::Next | Flow::Continue => {}
                    Flow::Break => break,
                    flow @ Flow::Return(_) => return flow,
                }
                self.block(frame, continuing);
            },
            Statement::Break => return Flow::Break,
            Statement::Continue => return Flow::Continue,
            Statement::Return { value } => {
                return Flow::Return(value.map(|v| self.value(frame, v)));
            }
            Statement::Store { pointer, value } => {
                let value = self.value(frame, *value);
                match self.value(frame, *pointer) {
                    Value::Pointer(Root::Global(i), path) => *self.globals[i].at_mut(&path) = value,
                    Value::Pointer(Root::Local(i), path) => *frame.locals[i].at_mut(&path) = value,
                    other => panic!("not a pointer: {other:?}"),
                }
            }
            Statement::Call { function, arguments, result } => {
                let arguments = arguments.iter().map(|&a| self.value(frame, a)).collect();
                let module = self.module;
                let returned = self.call(&module.functions[*function], arguments);
                if let Some(result) = result {
                    frame.results[result.index()] = returned;
                }
            }
            other => panic!("statement not covered: {other:?}"),
        }
        Flow::Next
    }

    /// The value of an expression that was emitted, or that needs no emitting.
    fn value(&self, frame: &Frame<'_>, handle: Handle<Expression>) -> Value {
        match &frame.results[handle.index()] {
            Some(value) => value.clone(),
            None => {
                let expression = &frame.function.expressions[handle];
                // Constant expressions are not emitted. A load without one has no defined time.
                let load = matches!(expression, Expression::Load { .. });
                assert!(!load, "used before its emit: {expression:?}");
                self.evaluate(frame, handle)
            }
        }
    }

    fn evaluate(&self, frame: &Frame<'_>, handle: Handle<Expression>) -> Value {
        let value = |h: Handle<Expression>| self.value(frame, h);
        let result = match &frame.function.expressions[handle] {
            Expression::Literal(literal) => constant(literal),
            Expression::Constant(constant) => {
                self.global_expression(self.module.constants[*constant].init)
            }
            Expression::ZeroValue(ty) => self.zero(*ty),
            Expression::Compose { components, .. } => {
                Value::Composite(components.iter().map(|&c| value(c)).collect())
            }
            Expression::Access { base, index } => element(value(*base), value(*index).index()),
            Expression::AccessIndex { base, index } => element(value(*base), *index as usize),
            Expression::Swizzle { size, vector, pattern } => {
                let vector = value(*vector);
                let kept = pattern.iter().take(*size as usize);
                Value::Composite(kept.map(|&c| vector.items()[c as usize].clone()).collect())
            }
            Expression::FunctionArgument(i) => frame.arguments[*i as usize].clone(),
            Expression::GlobalVariable(v) => Value::Pointer(Root::Global(v.index()), vec![]),
            Expression::LocalVariable(v) => Value::Pointer(Root::Local(v.index()), vec![]),
            Expression::Load { pointer } => match value(*pointer) {
                Value::Pointer(Root::Global(i), path) => self.globals[i].at(&path).clone(),
                Value::Pointer(Root::Local(i), path) => frame.locals[i].at(&path).clone(),
                other => panic!("not a pointer: {other:?}"),
            },
            Expression::Unary { op, expr } => unary(*op, value(*expr)),
            Expression::Binary { op, left, right } => binary(*op, value(*left), value(*right)),
            Expression::Math { fun: MathFunction::Abs, arg, .. } => match value(*arg) {
                Value::F64(x) => Value::F64(x.abs()),
                other => panic!("abs not covered for {other:?}"),
            },
            Expression::Math { fun: MathFunction::Floor, arg, .. } => {
                Value::F32(value(*arg).as_f32().floor())
            }
            Expression::As { expr, target } => convert(value(*expr), *target),
            Expression::Bitcast { expr, ty } => match self.module.types[*ty].inner {
                TypeInner::Scalar(scalar) => bitcast(value(*expr), scalar),
                ref other => panic!("bitcast not covered: {other:?}"),
            },
            other => panic!("expression not covered: {other:?}"),
        };
        match result {
            Value::F32(x) if self.flush_subnormals && x.is_subnormal() => {
                Value::F32(0f32.copysign(x))
            }
            result => result,
        }
    }

    fn global_expression(&self, handle: Handle<Expression>) -> Value {
        match &self.module.global_expressions[handle] {
            Expression::Literal(literal) => constant(literal),
            other => panic!("constant not covered: {other:?}"),
        }
    }

    fn zero(&self, ty: Handle<naga::Type>) -> Value {
        match self.module.types[ty].inner {
            TypeInner::Scalar(scalar) => zero(scalar),
            TypeInner::Vector { size, scalar } => {
                Value::Composite(vec![zero(scalar); size as usize])
            }
            ref other => panic!("zero value not covered: {other:?}"),
        }
    }
}

fn constant(literal: &Literal) -> Value {
    match *literal {
        Literal::F32(x) => Value::F32(x),
        Literal::F64(x) => Value::F64(x),
        Literal::U32(x) => Value::U32(x),
        Literal::I32(x) => Value::I32(x),
        Literal::Bool(x) => Value::Bool(x),
        ref other => panic!("literal not covered: {other:?}"),
    }
}

fn zero(scalar: Scalar) -> Value {
    match (scalar.kind, scalar.width) {
        (ScalarKind::Float, 4) => Value::F32(0.0),
        (ScalarKind::Float, 8) => Value::F64(0.0),
        (ScalarKind::Uint, 4) => Value::U32(0),
        (ScalarKind::Sint, 4) => Value::I32(0),
        (ScalarKind::Bool, _) => Value::Bool(false),
        other => panic!("scalar not covered: {other:?}"),
    }
}

fn element(base: Value, index: usize) -> Value {
    match base {
        Value::Pointer(root, mut path) => {
            path.push(index);
            Value::Pointer(root, path)
        }
        other => other.items()[index].clone(),
    }
}

fn unary(op: UnaryOperator, value: Value) -> Value {
    match (op, value) {
        (UnaryOperator::Negate, Value::F32(x)) => Value::F32(-x),
        (UnaryOperator::Negate, Value::I32(x)) => Value::I32(x.wrapping_neg()),
        (UnaryOperator::LogicalNot, Value::Bool(x)) => Value::Bool(!x),
        other => panic!("unary operator not covered: {other:?}"),
    }
}

macro_rules! float_binary {
    ($op:expr, $a:expr, $b:expr, $kind:path) => {
        match $op {
            BinaryOperator::Add => $kind($a + $b),
            BinaryOperator::Subtract => $kind($a - $b),
            BinaryOperator::Multiply => $kind($a * $b),
            BinaryOperator::Divide => $kind($a / $b),
            op => compare(op, $a.partial_cmp(&$b)),
        }
    };
}

fn binary(op: BinaryOperator, left: Value, right: Value) -> Value {
    match (left, right) {
        (Value::F32(a), Value::F32(b)) => {
            assert_ne!(op, BinaryOperator::Divide, "f32 division differs between GPUs");
            float_binary!(op, a, b, Value::F32)
        }
        (Value::F64(a), Value::F64(b)) => float_binary!(op, a, b, Value::F64),
        (Value::U32(a), Value::U32(b)) => match op {
            BinaryOperator::Add => Value::U32(a.wrapping_add(b)),
            BinaryOperator::Subtract => Value::U32(a.wrapping_sub(b)),
            BinaryOperator::Multiply => Value::U32(a.wrapping_mul(b)),
            BinaryOperator::And => Value::U32(a & b),
            BinaryOperator::InclusiveOr => Value::U32(a | b),
            BinaryOperator::ExclusiveOr => Value::U32(a ^ b),
            BinaryOperator::ShiftLeft => Value::U32(a << b),
            BinaryOperator::ShiftRight => Value::U32(a >> b),
            op => compare(op, a.partial_cmp(&b)),
        },
        (Value::I32(a), Value::I32(b)) => match op {
            BinaryOperator::Add => Value::I32(a.wrapping_add(b)),
            BinaryOperator::Subtract => Value::I32(a.wrapping_sub(b)),
            op => compare(op, a.partial_cmp(&b)),
        },
        (Value::I32(a), Value::U32(b)) if op == BinaryOperator::ShiftRight => Value::I32(a >> b),
        (Value::Bool(a), Value::Bool(b)) => match op {
            BinaryOperator::LogicalAnd => Value::Bool(a && b),
            BinaryOperator::LogicalOr => Value::Bool(a || b),
            other => panic!("operator not covered: {other:?}"),
        },
        other => panic!("operands of {op:?} not covered: {other:?}"),
    }
}

fn compare(op: BinaryOperator, order: Option<std::cmp::Ordering>) -> Value {
    Value::Bool(match op {
        BinaryOperator::Equal => order.is_some_and(|o| o.is_eq()),
        BinaryOperator::NotEqual => order.is_none_or(|o| o.is_ne()),
        BinaryOperator::Less => order.is_some_and(|o| o.is_lt()),
        BinaryOperator::LessEqual => order.is_some_and(|o| o.is_le()),
        BinaryOperator::Greater => order.is_some_and(|o| o.is_gt()),
        BinaryOperator::GreaterEqual => order.is_some_and(|o| o.is_ge()),
        other => panic!("operator not covered: {other:?}"),
    })
}

#[expect(clippy::cast_possible_truncation, reason = "WGSL conversions truncate")]
fn convert(value: Value, target: Scalar) -> Value {
    match (value, target.kind, target.width) {
        (Value::F32(x), ScalarKind::Sint, 4) => Value::I32(x as i32),
        (Value::U32(x), ScalarKind::Sint, 4) => Value::I32(x as i32),
        (Value::I32(x), ScalarKind::Float, 4) => Value::F32(x as f32),
        (Value::F32(x), ScalarKind::Float, 8) => Value::F64(f64::from(x)),
        other => panic!("conversion not covered: {other:?}"),
    }
}

fn bitcast(value: Value, target: Scalar) -> Value {
    let bits = match value {
        Value::F32(x) => x.to_bits(),
        Value::U32(x) => x,
        Value::I32(x) => x as u32,
        other => panic!("bitcast not covered: {other:?}"),
    };
    match (target.kind, target.width) {
        (ScalarKind::Float, 4) => Value::F32(f32::from_bits(bits)),
        (ScalarKind::Uint, 4) => Value::U32(bits),
        (ScalarKind::Sint, 4) => Value::I32(bits as i32),
        other => panic!("bitcast not covered: {other:?}"),
    }
}
