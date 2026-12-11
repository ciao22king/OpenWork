use std::collections::HashMap;
use std::fmt;
use std::io::Write;

use crate::parser::{
    BinaryOperator, Expression, ExpressionKind, Literal, Statement, UnaryOperator,
};
use crate::{Error, Program};

pub const DEFAULT_EXECUTION_LIMIT: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Number(f64),
    Boolean(bool),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(value) => f.write_str(value),
            Self::Number(value) => write!(f, "{value}"),
            Self::Boolean(value) => write!(f, "{value}"),
        }
    }
}

pub struct Runtime {
    execution_limit: usize,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new(DEFAULT_EXECUTION_LIMIT)
    }
}

impl Runtime {
    pub fn new(execution_limit: usize) -> Self {
        Self { execution_limit }
    }

    pub fn execute(
        &self,
        program: &Program,
        args: &[String],
        output: &mut impl Write,
    ) -> Result<(), Error> {
        let mut engine = Engine {
            scopes: vec![HashMap::new()],
            args,
            output,
            steps: 0,
            execution_limit: self.execution_limit,
        };
        engine.execute_statements(&program.statements)
    }
}

struct Engine<'a, W> {
    scopes: Vec<HashMap<String, Value>>,
    args: &'a [String],
    output: &'a mut W,
    steps: usize,
    execution_limit: usize,
}

impl<W: Write> Engine<'_, W> {
    fn execute_statements(&mut self, statements: &[Statement]) -> Result<(), Error> {
        for statement in statements {
            self.tick(statement_line(statement))?;
            match statement {
                Statement::Let { name, value, .. } => {
                    let value = self.evaluate(value)?;
                    self.scopes
                        .last_mut()
                        .expect("root scope always exists")
                        .insert(name.clone(), value);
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
                    if condition {
                        self.execute_block(then_branch)?;
                    } else {
                        self.execute_block(else_branch)?;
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
                    self.execute_block(body)?;
                },
            }
        }
        Ok(())
    }

    fn execute_block(&mut self, statements: &[Statement]) -> Result<(), Error> {
        self.scopes.push(HashMap::new());
        let result = self.execute_statements(statements);
        self.scopes.pop();
        result
    }

    fn evaluate(&self, expression: &Expression) -> Result<Value, Error> {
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
                        checked_number(-number, expression.line)
                    }
                }
            }
            ExpressionKind::Binary {
                left,
                operator,
                right,
            } => self.evaluate_binary(left, *operator, right, expression.line),
            ExpressionKind::Call { name, arguments } => {
                let argument = self.evaluate(&arguments[0])?;
                match name.as_str() {
                    "arg" => {
                        let index = argument.as_index(expression.line)?;
                        self.args
                            .get(index)
                            .cloned()
                            .map(Value::String)
                            .ok_or_else(|| {
                                Error::new(
                                    expression.line,
                                    format!("argument index {index} is out of range"),
                                )
                            })
                    }
                    "len" => match argument {
                        Value::String(value) => Ok(Value::Number(value.chars().count() as f64)),
                        _ => Err(Error::new(
                            expression.line,
                            "`len` expects a string argument",
                        )),
                    },
                    "str" => Ok(Value::String(argument.to_string())),
                    _ => Err(Error::new(
                        expression.line,
                        format!("unknown function `{name}`"),
                    )),
                }
            }
        }
    }

    fn evaluate_binary(
        &self,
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
                (Value::Number(left), Value::Number(right)) => checked_number(left + right, line),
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
                let result = match operator {
                    BinaryOperator::Subtract => left - right,
                    BinaryOperator::Multiply => left * right,
                    BinaryOperator::Divide if right != 0.0 => left / right,
                    BinaryOperator::Remainder if right != 0.0 => left % right,
                    BinaryOperator::Divide | BinaryOperator::Remainder => {
                        return Err(Error::new(line, "division by zero"));
                    }
                    _ => unreachable!(),
                };
                checked_number(result, line)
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
            return Err(type_error(
                line,
                "`arg` index must be a non-negative integer",
            ));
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
        (Value::Number(left), Value::Number(right)) => left.partial_cmp(&right),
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

fn checked_number(value: f64, line: usize) -> Result<Value, Error> {
    if value.is_finite() {
        Ok(Value::Number(value))
    } else {
        Err(Error::new(
            line,
            "numeric result is outside the supported range",
        ))
    }
}

fn type_error(line: usize, message: &str) -> Error {
    Error::new(line, message)
}

fn statement_line(statement: &Statement) -> usize {
    match statement {
        Statement::Let { line, .. }
        | Statement::Set { line, .. }
        | Statement::Print { line, .. }
        | Statement::If { line, .. }
        | Statement::While { line, .. } => *line,
    }
}
