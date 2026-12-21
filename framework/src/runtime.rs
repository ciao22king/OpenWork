use std::collections::HashMap;
use std::env;
use std::fmt;
use std::io::{BufRead, Write};
use std::rc::Rc;

use crate::logic::{self, LogicError, Operation};
use crate::parser::{
    BinaryOperator, Expression, ExpressionKind, Literal, Statement, UnaryOperator,
};
use crate::{Error, Program};

pub const DEFAULT_EXECUTION_LIMIT: usize = 1_000_000;

/// Nested calls allowed before the runtime stops with an error. This is a
/// language limit, the same in debug and release builds: `execute` runs the
/// program on a thread with [`RUNTIME_STACK_SIZE`] of stack, so reaching the
/// limit reports an error instead of overflowing whatever stack the host
/// happened to call from (1 MB for a Windows main thread, far less per call
/// in a debug build than in a release one).
const MAX_CALL_DEPTH: usize = 384;

/// Stack size of the thread `execute` runs a program on. A debug build needs
/// roughly 30 KB of native stack per nested `.ow` call, so the 384-call
/// limit alone needs about 12 MB there; long operator chains also evaluate
/// recursively. 32 MiB keeps a wide margin over both. The stack is mostly
/// virtual memory: only the pages a program touches are committed.
const RUNTIME_STACK_SIZE: usize = 32 * 1024 * 1024;

/// Largest text `repeat` may build, so a bad count cannot exhaust memory.
const MAX_REPEAT_LENGTH: usize = 10_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Number(f64),
    Boolean(bool),
    List(Vec<Value>),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(value) => f.write_str(value),
            Self::Number(value) => {
                if *value == 0.0 {
                    f.write_str("0")
                } else {
                    write!(f, "{value}")
                }
            }
            Self::Boolean(value) => write!(f, "{value}"),
            Self::List(values) => {
                write!(f, "[")?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{value}")?;
                }
                write!(f, "]")
            }
        }
    }
}

pub struct Runtime {
    execution_limit: usize,
    input: Option<Box<dyn BufRead + Send>>,
    opener: fn(&str) -> bool,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new(DEFAULT_EXECUTION_LIMIT)
    }
}

impl Runtime {
    pub fn new(execution_limit: usize) -> Self {
        Self {
            execution_limit,
            input: None,
            opener: open_path,
        }
    }

    /// Read `input()` from a custom reader instead of standard input. The
    /// reader must be `Send`: `execute` runs the program on its own thread.
    pub fn with_input(mut self, input: Box<dyn BufRead + Send>) -> Self {
        self.input = Some(input);
        self
    }

    /// Use a custom function for `open()`. A host without a desktop can pass
    /// a function that opens its own viewer and report whether it worked.
    pub fn with_opener(mut self, opener: fn(&str) -> bool) -> Self {
        self.opener = opener;
        self
    }

    /// Run a compiled program. The program runs on a dedicated thread with a
    /// large stack (32 MiB), so deep `.ow` recursion reaches the call-depth
    /// limit and reports an error instead of overflowing the host thread's
    /// stack; that is why `output` must be `Send`. If the thread cannot
    /// start, the program runs on the current thread instead.
    pub fn execute(
        &mut self,
        program: &Program,
        args: &[String],
        output: &mut (impl Write + Send),
    ) -> Result<(), Error> {
        std::thread::scope(|scope| {
            // Check that a thread with this stack size can start at all: a
            // host may forbid threads or cap virtual memory. The check uses
            // an empty thread because, once the real closure is handed to
            // `spawn_scoped`, a failed spawn cannot give the borrows back
            // for an inline run.
            let probe = std::thread::Builder::new()
                .stack_size(RUNTIME_STACK_SIZE)
                .spawn_scoped(scope, || {});
            let Ok(probe) = probe else {
                return self.execute_inner(program, args, output);
            };
            let _ = probe.join();
            let runtime = &mut *self;
            let output = &mut *output;
            let spawned = std::thread::Builder::new()
                .name("openwork-runtime".to_owned())
                .stack_size(RUNTIME_STACK_SIZE)
                .spawn_scoped(scope, move || runtime.execute_inner(program, args, output));
            match spawned {
                Ok(handle) => match handle.join() {
                    Ok(result) => result,
                    // Keep the panic visible to the host, as it would be if
                    // the program had run on the host thread.
                    Err(payload) => std::panic::resume_unwind(payload),
                },
                Err(error) => Err(Error::new(
                    0,
                    format!("could not start the runtime thread: {error}"),
                )),
            }
        })
    }

    fn execute_inner(
        &mut self,
        program: &Program,
        args: &[String],
        output: &mut impl Write,
    ) -> Result<(), Error> {
        let mut functions = HashMap::new();
        collect_functions(&program.statements, &mut functions);
        let mut engine = Engine {
            scopes: vec![HashMap::new()],
            args,
            output,
            input: self.input.as_deref_mut(),
            scope_pool: Vec::new(),
            steps: 0,
            execution_limit: self.execution_limit,
            functions,
            call_depth: 0,
            opener: self.opener,
        };
        engine.execute_statements(&program.statements).map(|_| ())
    }
}

struct Engine<'a, 'input, W> {
    scopes: Vec<HashMap<String, Value>>,
    args: &'a [String],
    output: &'a mut W,
    input: Option<&'input mut (dyn BufRead + Send + 'static)>,
    scope_pool: Vec<HashMap<String, Value>>,
    steps: usize,
    execution_limit: usize,
    functions: HashMap<String, Rc<Function>>,
    call_depth: usize,
    opener: fn(&str) -> bool,
}

/// A function body, shared between calls instead of cloned for each one.
struct Function {
    params: Vec<String>,
    defaults: Vec<Option<Expression>>,
    body: Rc<Vec<Statement>>,
}

#[derive(Clone, PartialEq)]
enum Flow {
    None,
    Continue,
    Break,
    Return(Option<Value>),
}

impl<W: Write> Engine<'_, '_, W> {
    fn execute_statements(&mut self, statements: &[Statement]) -> Result<Flow, Error> {
        for statement in statements {
            self.tick(statement_line(statement))?;
            match statement {
                Statement::Let { name, value, .. } => {
                    let value = self.evaluate(value)?;
                    // The root scope is always on the stack. If it is not, that
                    // is a bug: report it instead of stopping the host.
                    let Some(scope) = self.scopes.last_mut() else {
                        return Err(Error::new(
                            statement_line(statement),
                            "internal error: the scope stack is empty",
                        ));
                    };
                    scope.insert(name.clone(), value);
                }
                Statement::Set { name, value, .. } => {
                    let value = self.evaluate(value)?;
                    let line = statement_line(statement);
                    let target = self
                        .scopes
                        .iter_mut()
                        .rev()
                        .find_map(|scope| scope.get_mut(name))
                        .ok_or_else(|| {
                            Error::new(line, format!("variable `{name}` is not defined"))
                        })?;
                    *target = value;
                }
                Statement::Print { value, line } => {
                    let value = self.evaluate(value)?;
                    writeln!(self.output, "{value}").map_err(|error| {
                        Error::new(*line, format!("could not write output: {error}"))
                    })?;
                }
                Statement::If {
                    condition,
                    then_branch,
                    else_branch,
                    line,
                } => {
                    let condition = self.evaluate(condition)?.as_boolean(*line)?;
                    let flow = if condition {
                        self.execute_block(then_branch)?
                    } else {
                        self.execute_block(else_branch)?
                    };
                    if flow != Flow::None {
                        return Ok(flow);
                    }
                }
                Statement::While {
                    condition,
                    body,
                    line,
                } => loop {
                    self.tick(*line)?;
                    if !self.evaluate(condition)?.as_boolean(*line)? {
                        break;
                    }
                    match self.execute_block(body)? {
                        Flow::Break => break,
                        Flow::None | Flow::Continue => {}
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                },
                Statement::For {
                    name,
                    source,
                    body,
                    line,
                } => {
                    use crate::parser::ForSource;
                    let values: Vec<Value> = match source {
                        ForSource::Range(start, end) => {
                            let start = self.evaluate(start)?.as_index(*line)?;
                            let end = self.evaluate(end)?.as_index(*line)?;
                            // The range becomes a list before the loop starts, so
                            // a huge range would take all memory before the
                            // execution limit can stop the loop. A range longer
                            // than the limit could never finish anyway.
                            if end.saturating_sub(start) > self.execution_limit {
                                return Err(Error::new(
                                    *line,
                                    "range is too large: it has more values than the execution limit allows",
                                ));
                            }
                            (start..end).map(|v| Value::Number(v as f64)).collect()
                        }
                        ForSource::Iterable(expr) => match self.evaluate(expr)? {
                            Value::List(items) => items,
                            Value::String(text) => {
                                text.chars().map(|c| Value::String(c.to_string())).collect()
                            }
                            _ => return Err(Error::new(*line, "`for ... in ...` expects a list")),
                        },
                    };
                    for value in values {
                        self.tick(*line)?;
                        let mut scope = self.scope_pool.pop().unwrap_or_default();
                        scope.clear();
                        scope.insert(name.clone(), value);
                        self.scopes.push(scope);
                        let flow = self.execute_statements(body)?;
                        if let Some(mut scope) = self.scopes.pop() {
                            scope.clear();
                            self.scope_pool.push(scope);
                        }
                        match flow {
                            Flow::Break => break,
                            Flow::None | Flow::Continue => {}
                            Flow::Return(value) => return Ok(Flow::Return(value)),
                        }
                    }
                }
                Statement::Try {
                    try_block,
                    catch_name,
                    catch_block,
                    line,
                } => {
                    self.tick(*line)?;
                    let result = self.execute_block(try_block);
                    match result {
                        Ok(flow) => {
                            if flow != Flow::None {
                                return Ok(flow);
                            }
                        }
                        Err(error) => {
                            // execute catch block with catch_name bound to error message
                            let mut scope = self.scope_pool.pop().unwrap_or_default();
                            scope.clear();
                            scope.insert(catch_name.clone(), Value::String(error.message.clone()));
                            self.scopes.push(scope);
                            let catch_flow = self.execute_statements(catch_block);
                            if let Some(mut scope) = self.scopes.pop() {
                                scope.clear();
                                self.scope_pool.push(scope);
                            }
                            let flow = catch_flow?;
                            if flow != Flow::None {
                                return Ok(flow);
                            }
                        }
                    }
                }
                Statement::Function { .. } => {}
                Statement::Return { value, line: _ } => {
                    let value = match value {
                        Some(expression) => Some(self.evaluate(expression)?),
                        None => Some(Value::Number(0.0)),
                    };
                    return Ok(Flow::Return(value));
                }
                Statement::Break { .. } => return Ok(Flow::Break),
                Statement::Continue { .. } => return Ok(Flow::Continue),
            }
        }
        Ok(Flow::None)
    }

    fn execute_block(&mut self, statements: &[Statement]) -> Result<Flow, Error> {
        let mut scope = self.scope_pool.pop().unwrap_or_default();
        scope.clear();
        self.scopes.push(scope);
        let result = self.execute_statements(statements);
        if let Some(mut scope) = self.scopes.pop() {
            scope.clear();
            self.scope_pool.push(scope);
        }
        result
    }

    fn evaluate(&mut self, expression: &Expression) -> Result<Value, Error> {
        match &expression.kind {
            ExpressionKind::Literal(literal) => Ok(match literal {
                Literal::String(value) => Value::String(value.clone()),
                Literal::Number(value) => Value::Number(*value),
                Literal::Boolean(value) => Value::Boolean(*value),
            }),
            ExpressionKind::Variable(name) => self
                .scopes
                .iter()
                .rev()
                .find_map(|scope| scope.get(name))
                .cloned()
                .ok_or_else(|| {
                    Error::new(expression.line, format!("variable `{name}` is not defined"))
                }),
            ExpressionKind::Unary { operator, operand } => {
                let value = self.evaluate(operand)?;
                match operator {
                    UnaryOperator::Not => Ok(Value::Boolean(!value.as_boolean(expression.line)?)),
                    UnaryOperator::Negate => {
                        let number = value.as_number(expression.line)?;
                        logic_number(Operation::Negate, number, 0.0, expression.line)
                    }
                }
            }
            ExpressionKind::Binary {
                left,
                operator,
                right,
            } => self.evaluate_binary(left, *operator, right, expression.line),
            ExpressionKind::Call { name, arguments } => self.call(name, arguments, expression.line),
            ExpressionKind::List(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(element)?);
                }
                Ok(Value::List(values))
            }
            ExpressionKind::Index { target, index } => {
                let target = self.evaluate(target)?;
                let index = self.evaluate(index)?.as_index(expression.line)?;
                match target {
                    Value::List(values) => values.get(index).cloned().ok_or_else(|| {
                        Error::new(
                            expression.line,
                            format!("list index {index} is out of range"),
                        )
                    }),
                    Value::String(text) => {
                        let ch = text.chars().nth(index).ok_or_else(|| {
                            Error::new(
                                expression.line,
                                format!("string index {index} is out of range"),
                            )
                        })?;
                        Ok(Value::String(ch.to_string()))
                    }
                    _ => Err(type_error(expression.line, "expected a list or string")),
                }
            }
        }
    }

    fn evaluate_binary(
        &mut self,
        left: &Expression,
        operator: BinaryOperator,
        right: &Expression,
        line: usize,
    ) -> Result<Value, Error> {
        let left_value = self.evaluate(left)?;
        if matches!(operator, BinaryOperator::And | BinaryOperator::Or) {
            let left_boolean = left_value.as_boolean(line)?;
            if matches!(operator, BinaryOperator::And) && !left_boolean {
                return Ok(Value::Boolean(false));
            }
            if matches!(operator, BinaryOperator::Or) && left_boolean {
                return Ok(Value::Boolean(true));
            }
            return Ok(Value::Boolean(self.evaluate(right)?.as_boolean(line)?));
        }

        let right_value = self.evaluate(right)?;
        match operator {
            BinaryOperator::Add => match (left_value, right_value) {
                (Value::Number(left), Value::Number(right)) => {
                    logic_number(Operation::Add, left, right, line)
                }
                (Value::String(mut left), Value::String(right)) => {
                    left.push_str(&right);
                    Ok(Value::String(left))
                }
                _ => Err(type_error(line, "`+` expects two numbers or two strings")),
            },
            BinaryOperator::Subtract
            | BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::Remainder => {
                let left = left_value.as_number(line)?;
                let right = right_value.as_number(line)?;
                let operation = match operator {
                    BinaryOperator::Subtract => Operation::Subtract,
                    BinaryOperator::Multiply => Operation::Multiply,
                    BinaryOperator::Divide => Operation::Divide,
                    BinaryOperator::Remainder => Operation::Remainder,
                    _ => unreachable!(),
                };
                logic_number(operation, left, right, line)
            }
            BinaryOperator::Equal => Ok(Value::Boolean(left_value == right_value)),
            BinaryOperator::NotEqual => Ok(Value::Boolean(left_value != right_value)),
            BinaryOperator::Less
            | BinaryOperator::LessEqual
            | BinaryOperator::Greater
            | BinaryOperator::GreaterEqual => {
                compare_values(left_value, right_value, operator, line)
            }
            BinaryOperator::And | BinaryOperator::Or => unreachable!(),
        }
    }

    fn call(&mut self, name: &str, arguments: &[Expression], line: usize) -> Result<Value, Error> {
        if self.functions.contains_key(name) {
            return self.call_function(name, arguments, line);
        }
        match name {
            "arg" => {
                let index = self.evaluate(&arguments[0])?.as_index(line)?;
                self.args
                    .get(index)
                    .cloned()
                    .map(Value::String)
                    .ok_or_else(|| {
                        Error::new(line, format!("argument index {index} is out of range"))
                    })
            }
            "len" => match self.evaluate(&arguments[0])? {
                Value::String(value) => Ok(Value::Number(value.chars().count() as f64)),
                Value::List(value) => Ok(Value::Number(value.len() as f64)),
                _ => Err(Error::new(line, "`len` expects a string or list argument")),
            },
            "str" => Ok(Value::String(self.evaluate(&arguments[0])?.to_string())),
            "num" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let trimmed = text.trim();
                match trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                {
                    Some(value) => Ok(Value::Number(value)),
                    None => Err(Error::new(
                        line,
                        format!("`num` cannot read `{trimmed}` as a number"),
                    )),
                }
            }
            "upper" => Ok(Value::String(
                self.text_argument(&arguments[0], line, name)?
                    .to_uppercase(),
            )),
            "lower" => Ok(Value::String(
                self.text_argument(&arguments[0], line, name)?
                    .to_lowercase(),
            )),
            "trim" => Ok(Value::String(
                self.text_argument(&arguments[0], line, name)?
                    .trim()
                    .to_owned(),
            )),
            "contains" => {
                let left = self.evaluate(&arguments[0])?;
                let right = self.evaluate(&arguments[1])?;
                match left {
                    Value::String(text) => {
                        let part = match right {
                            Value::String(value) => value,
                            _ => {
                                return Err(type_error(
                                    line,
                                    "`contains` expects a string as its second argument",
                                ))
                            }
                        };
                        Ok(Value::Boolean(text.contains(&part)))
                    }
                    Value::List(items) => {
                        Ok(Value::Boolean(items.iter().any(|item| item == &right)))
                    }
                    _ => Err(type_error(
                        line,
                        "`contains` expects a string or list as its first argument",
                    )),
                }
            }
            "starts" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let prefix = self.text_argument(&arguments[1], line, name)?;
                Ok(Value::Boolean(text.starts_with(&prefix)))
            }
            "ends" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let suffix = self.text_argument(&arguments[1], line, name)?;
                Ok(Value::Boolean(text.ends_with(&suffix)))
            }
            "replace" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let from = self.text_argument(&arguments[1], line, name)?;
                let to = self.text_argument(&arguments[2], line, name)?;
                Ok(Value::String(text.replace(&from, &to)))
            }
            "append" => {
                let list = self.evaluate(&arguments[0])?;
                let value = self.evaluate(&arguments[1])?;
                match list {
                    Value::List(mut values) => {
                        values.push(value);
                        Ok(Value::List(values))
                    }
                    _ => Err(type_error(
                        line,
                        "`append` expects a list as its first argument",
                    )),
                }
            }
            "abs" => logic_value(
                logic::absolute(self.number_argument(&arguments[0], line, name)?),
                line,
            ),
            "index" => {
                let left = self.evaluate(&arguments[0])?;
                let right = self.evaluate(&arguments[1])?;
                match left {
                    Value::String(text) => {
                        let part = match right {
                            Value::String(value) => value,
                            _ => {
                                return Err(type_error(
                                    line,
                                    "`index` expects a string as its second argument",
                                ))
                            }
                        };
                        let value = if part.is_empty() {
                            0.0
                        } else if let Some(byte_index) = text.find(&part) {
                            text[..byte_index].chars().count() as f64
                        } else {
                            -1.0
                        };
                        Ok(Value::Number(value))
                    }
                    Value::List(items) => {
                        let position = items.iter().position(|item| item == &right);
                        Ok(Value::Number(position.map(|p| p as f64).unwrap_or(-1.0)))
                    }
                    _ => Err(type_error(
                        line,
                        "`index` expects a string or list as its first argument",
                    )),
                }
            }
            "repeat" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let count = self.number_argument(&arguments[1], line, name)?;
                if count < 0.0 || count.fract() != 0.0 {
                    return Err(Error::new(
                        line,
                        format!("`{name}` count must be a non-negative integer"),
                    ));
                }
                let count = count as usize;
                if text.len().saturating_mul(count) > MAX_REPEAT_LENGTH {
                    return Err(Error::new(line, format!("`{name}` result is too large")));
                }
                Ok(Value::String(text.repeat(count)))
            }
            "sub" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let start = self.number_argument(&arguments[1], line, name)?;
                let length = self.number_argument(&arguments[2], line, name)?;
                if start < 0.0 || length < 0.0 || start.fract() != 0.0 || length.fract() != 0.0 {
                    return Err(Error::new(
                        line,
                        format!("`{name}` start and length must be non-negative integers"),
                    ));
                }
                let start = start as usize;
                let length = length as usize;
                let chars: Vec<char> = text.chars().collect();
                let end = start.checked_add(length).filter(|end| *end <= chars.len());
                let Some(end) = end else {
                    return Err(Error::new(
                        line,
                        format!("`{name}` range is outside the text"),
                    ));
                };
                Ok(Value::String(chars[start..end].iter().collect()))
            }
            "min" => {
                let left = self.number_argument(&arguments[0], line, name)?;
                let right = self.number_argument(&arguments[1], line, name)?;
                logic_value(logic::minimum(left, right), line)
            }
            "max" => {
                let left = self.number_argument(&arguments[0], line, name)?;
                let right = self.number_argument(&arguments[1], line, name)?;
                logic_value(logic::maximum(left, right), line)
            }
            "pow" => {
                let base = self.number_argument(&arguments[0], line, name)?;
                let exponent = self.number_argument(&arguments[1], line, name)?;
                if base == 0.0 && exponent < 0.0 {
                    return Err(Error::new(
                        line,
                        "`pow` cannot raise zero to a negative exponent",
                    ));
                }
                logic_value(logic::power(base, exponent), line)
            }
            "gcd" => {
                let left = self.integer_argument(&arguments[0], line, name)?;
                let right = self.integer_argument(&arguments[1], line, name)?;
                logic_value(logic::gcd(left, right), line)
            }
            "lcm" => {
                let left = self.integer_argument(&arguments[0], line, name)?;
                let right = self.integer_argument(&arguments[1], line, name)?;
                logic_value(logic::lcm(left, right), line)
            }
            "clamp" => {
                let value = self.number_argument(&arguments[0], line, name)?;
                let minimum = self.number_argument(&arguments[1], line, name)?;
                let maximum = self.number_argument(&arguments[2], line, name)?;
                if minimum > maximum {
                    return Err(Error::new(line, "`clamp` minimum is greater than maximum"));
                }
                logic_value(logic::clamp(value, minimum, maximum), line)
            }
            "sqrt" => {
                let value = self.number_argument(&arguments[0], line, name)?;
                if value < 0.0 {
                    return Err(Error::new(line, "`sqrt` expects a non-negative number"));
                }
                logic_value(logic::square_root(value), line)
            }
            "input" => {
                let prompt = if arguments.is_empty() {
                    String::new()
                } else {
                    self.text_argument(&arguments[0], line, name)?
                };
                self.read_line(&prompt, line).map(Value::String)
            }
            "os" => Ok(Value::String(current_os().to_owned())),
            "home" => Ok(Value::String(home_dir())),
            "sep" => Ok(Value::String(path_separator().to_owned())),
            "cwd" => Ok(Value::String(current_dir())),
            "env" => {
                let key = self.text_argument(&arguments[0], line, name)?;
                Ok(Value::String(env::var(&key).unwrap_or_default()))
            }
            "open" => {
                let path = self.text_argument(&arguments[0], line, name)?;
                Ok(Value::Boolean((self.opener)(&path)))
            }
            "read" => {
                let path = self.text_argument(&arguments[0], line, name)?;
                match std::fs::read_to_string(&path) {
                    Ok(contents) => Ok(Value::String(contents)),
                    Err(error) => Err(Error::new(
                        line,
                        format!("`read` cannot read `{path}`: {error}"),
                    )),
                }
            }
            "split" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                if arguments.len() == 1 {
                    let parts: Vec<Value> = text
                        .split_whitespace()
                        .map(|s| Value::String(s.to_owned()))
                        .collect();
                    Ok(Value::List(parts))
                } else {
                    let sep = self.text_argument(&arguments[1], line, name)?;
                    if sep.is_empty() {
                        return Err(Error::new(line, "`split` separator must not be empty"));
                    }
                    let parts: Vec<Value> = text
                        .split(&sep)
                        .map(|s| Value::String(s.to_owned()))
                        .collect();
                    Ok(Value::List(parts))
                }
            }
            "join" => {
                let value = self.evaluate(&arguments[0])?;
                let sep = self.text_argument(&arguments[1], line, name)?;
                match value {
                    Value::List(items) => {
                        let parts: Vec<String> = items.iter().map(|v| format!("{v}")).collect();
                        Ok(Value::String(parts.join(&sep)))
                    }
                    _ => Err(type_error(
                        line,
                        "`join` expects a list as its first argument",
                    )),
                }
            }
            _ => Err(Error::new(line, format!("unknown function `{name}`"))),
        }
    }

    fn call_function(
        &mut self,
        name: &str,
        arguments: &[Expression],
        line: usize,
    ) -> Result<Value, Error> {
        if self.call_depth >= MAX_CALL_DEPTH {
            return Err(Error::new(line, "function call depth limit exceeded"));
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| Error::new(line, format!("unknown function `{name}`")))?;
        let required = function.defaults.iter().filter(|d| d.is_none()).count();
        let has_defaults = required < function.params.len();
        if !has_defaults {
            // no default parameters: keep the original strict arity message
            if arguments.len() != function.params.len() {
                return Err(Error::new(
                    line,
                    format!(
                        "function `{name}` expects {} argument{}",
                        function.params.len(),
                        if function.params.len() == 1 { "" } else { "s" }
                    ),
                ));
            }
        } else {
            if arguments.len() > function.params.len() {
                return Err(Error::new(
                    line,
                    format!(
                        "function `{name}` expects at most {} argument{}",
                        function.params.len(),
                        if function.params.len() == 1 { "" } else { "s" }
                    ),
                ));
            }
            if arguments.len() < required {
                let missing_index = arguments.len();
                let param_name = function
                    .params
                    .get(missing_index)
                    .cloned()
                    .unwrap_or_default();
                return Err(Error::new(
                    line,
                    format!("function `{name}` is missing argument `{param_name}`"),
                ));
            }
        }
        let mut arg_values = Vec::with_capacity(arguments.len());
        for argument in arguments {
            arg_values.push(self.evaluate(argument)?);
        }
        let mut scope = self.scope_pool.pop().unwrap_or_default();
        scope.clear();
        // bind provided args first
        for (i, param) in function.params.iter().enumerate() {
            if i < arg_values.len() {
                scope.insert(param.clone(), arg_values[i].clone());
            }
        }
        self.scopes.push(scope);
        // evaluate defaults for missing params (earlier params are now in scope)
        for i in arg_values.len()..function.params.len() {
            if let Some(Some(default_expr)) = function.defaults.get(i) {
                let value = self.evaluate(default_expr)?;
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(function.params[i].clone(), value);
                }
            }
        }
        self.call_depth += 1;
        let flow = self.execute_statements(&function.body);
        self.call_depth -= 1;
        if let Some(mut scope) = self.scopes.pop() {
            scope.clear();
            self.scope_pool.push(scope);
        }
        match flow? {
            Flow::Return(value) => Ok(value.unwrap_or(Value::Number(0.0))),
            Flow::None | Flow::Continue | Flow::Break => Ok(Value::Number(0.0)),
        }
    }

    fn text_argument(
        &mut self,
        expression: &Expression,
        line: usize,
        function: &str,
    ) -> Result<String, Error> {
        match self.evaluate(expression)? {
            Value::String(value) => Ok(value),
            _ => Err(Error::new(
                line,
                format!("`{function}` expects a string argument"),
            )),
        }
    }

    fn number_argument(
        &mut self,
        expression: &Expression,
        line: usize,
        function: &str,
    ) -> Result<f64, Error> {
        self.evaluate(expression)?
            .as_number(line)
            .map_err(|_| Error::new(line, format!("`{function}` expects a number argument")))
    }

    fn integer_argument(
        &mut self,
        expression: &Expression,
        line: usize,
        function: &str,
    ) -> Result<f64, Error> {
        let value = self.number_argument(expression, line, function)?;
        if value < 0.0 || value.fract() != 0.0 {
            return Err(Error::new(
                line,
                format!("`{function}` expects non-negative integers"),
            ));
        }
        Ok(value)
    }

    /// Write the prompt, then read one line from the runtime input.
    fn read_line(&mut self, prompt: &str, line: usize) -> Result<String, Error> {
        if !prompt.is_empty() {
            use std::io::Write as _;
            let mut stderr = std::io::stderr();
            write!(stderr, "{prompt}")
                .and_then(|_| stderr.flush())
                .map_err(|error| Error::new(line, format!("could not write output: {error}")))?;
        }
        let mut buffer = String::new();
        let result = match self.input {
            Some(ref mut reader) => reader.read_line(&mut buffer),
            None => std::io::stdin().read_line(&mut buffer),
        };
        result.map_err(|error| Error::new(line, format!("could not read input: {error}")))?;
        if buffer.ends_with('\n') {
            buffer.pop();
            if buffer.ends_with('\r') {
                buffer.pop();
            }
        }
        Ok(buffer)
    }

    fn tick(&mut self, line: usize) -> Result<(), Error> {
        if self.steps >= self.execution_limit {
            return Err(Error::new(line, "execution limit exceeded"));
        }
        self.steps += 1;
        Ok(())
    }
}

impl Value {
    fn as_boolean(&self, line: usize) -> Result<bool, Error> {
        match self {
            Self::Boolean(value) => Ok(*value),
            _ => Err(type_error(line, "expected a boolean value")),
        }
    }

    fn as_number(&self, line: usize) -> Result<f64, Error> {
        match self {
            Self::Number(value) => Ok(*value),
            _ => Err(type_error(line, "expected a number")),
        }
    }

    fn as_index(&self, line: usize) -> Result<usize, Error> {
        let number = self.as_number(line)?;
        if number < 0.0 || number.fract() != 0.0 || number > usize::MAX as f64 {
            return Err(type_error(line, "index must be a non-negative integer"));
        }
        Ok(number as usize)
    }
}

fn compare_values(
    left: Value,
    right: Value,
    operator: BinaryOperator,
    line: usize,
) -> Result<Value, Error> {
    let ordering = match (left, right) {
        (Value::Number(left), Value::Number(right)) => logic::compare(left, right),
        (Value::String(left), Value::String(right)) => Some(left.cmp(&right)),
        _ => {
            return Err(type_error(
                line,
                "comparison expects two numbers or two strings",
            ));
        }
    };
    let ordering = ordering.ok_or_else(|| type_error(line, "cannot compare these values"))?;
    let result = match operator {
        BinaryOperator::Less => ordering.is_lt(),
        BinaryOperator::LessEqual => ordering.is_le(),
        BinaryOperator::Greater => ordering.is_gt(),
        BinaryOperator::GreaterEqual => ordering.is_ge(),
        _ => unreachable!(),
    };
    Ok(Value::Boolean(result))
}

fn logic_number(operation: Operation, left: f64, right: f64, line: usize) -> Result<Value, Error> {
    logic_value(logic::apply(operation, left, right), line)
}

fn logic_value(result: Result<f64, LogicError>, line: usize) -> Result<Value, Error> {
    match result {
        Ok(value) => Ok(Value::Number(value)),
        Err(LogicError::DivisionByZero) => Err(Error::new(line, "division by zero")),
        Err(LogicError::OutOfRange) => Err(Error::new(
            line,
            "numeric result is outside the supported range",
        )),
    }
}

fn type_error(line: usize, message: &str) -> Error {
    Error::new(line, message)
}

fn current_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "android") {
        // Termux on Android reports target_os = "android". It shares the
        // Linux code paths (paths, separators, home), but it is its own
        // platform name so users can branch on it.
        "android"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

fn path_separator() -> &'static str {
    if cfg!(target_os = "windows") {
        "\\"
    } else {
        "/"
    }
}

fn home_dir() -> String {
    if cfg!(target_os = "windows") {
        env::var("USERPROFILE")
            .or_else(|_| env::var("HOMEDRIVE").map(|drive| drive + "\\"))
            .unwrap_or_default()
    } else {
        env::var("HOME").unwrap_or_default()
    }
}

fn current_dir() -> String {
    env::current_dir()
        .map(|path| path.display().to_string())
        .unwrap_or_default()
}

fn open_path(path: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        spawn_opener("explorer", path)
    }
    #[cfg(target_os = "macos")]
    {
        spawn_opener("open", path)
    }
    #[cfg(target_os = "linux")]
    {
        spawn_opener("xdg-open", path)
    }
    #[cfg(target_os = "android")]
    {
        // Termux provides `termux-open` to hand a path to the Android viewer.
        spawn_opener("termux-open", path)
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        let _ = path;
        false
    }
}

/// Start the system handler for a path. The handler runs on its own, so `ow`
/// only reports whether it could start.
fn spawn_opener(program: &str, path: &str) -> bool {
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .is_ok()
}

fn statement_line(statement: &Statement) -> usize {
    match statement {
        Statement::Let { line, .. }
        | Statement::Set { line, .. }
        | Statement::Print { line, .. }
        | Statement::If { line, .. }
        | Statement::While { line, .. }
        | Statement::For { line, .. }
        | Statement::Function { line, .. }
        | Statement::Return { line, .. }
        | Statement::Break { line }
        | Statement::Continue { line }
        | Statement::Try { line, .. } => *line,
    }
}

fn collect_functions(statements: &[Statement], functions: &mut HashMap<String, Rc<Function>>) {
    for statement in statements {
        match statement {
            Statement::Function {
                name,
                params,
                defaults,
                body,
                ..
            } => {
                functions.insert(
                    name.clone(),
                    Rc::new(Function {
                        params: params.clone(),
                        defaults: defaults.clone(),
                        body: Rc::new(body.clone()),
                    }),
                );
                collect_functions(body, functions);
            }
            Statement::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_functions(then_branch, functions);
                collect_functions(else_branch, functions);
            }
            Statement::While { body, .. } => collect_functions(body, functions),
            Statement::For { body, .. } => collect_functions(body, functions),
            Statement::Try {
                try_block,
                catch_block,
                ..
            } => {
                collect_functions(try_block, functions);
                collect_functions(catch_block, functions);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{current_os, spawn_opener};

    #[test]
    fn reports_a_failed_opener_spawn() {
        assert!(!spawn_opener(
            "openwork-no-such-opener-program",
            "notes.txt"
        ));
    }

    // Every target we support must report a real platform name, never the
    // "unknown" fallback. On an unsupported target (none in CI) the fallback
    // is still allowed, so this only asserts the supported set.
    #[test]
    fn current_os_is_never_unknown_on_a_supported_target() {
        let os = current_os();
        assert!(
            matches!(os, "windows" | "macos" | "linux" | "android"),
            "current_os() returned an unsupported value: {os}"
        );
    }
}
