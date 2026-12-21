use std::collections::{HashMap, HashSet};

use crate::lexer::{StringSegment, Token, TokenKind};
use crate::Error;

const MAX_EXPRESSION_NESTING: usize = 128;

// A flat chain such as `1 + 1 + 1 + ...` is not nesting: every term sits at the
// same level. The limit for a chain is much higher than the nesting limit, and
// it only stops input that would need an unreasonable amount of memory.
const MAX_CHAIN_OPERATORS: usize = 4096;

#[derive(Debug, Clone)]
pub(crate) struct Expression {
    pub(crate) kind: ExpressionKind,
    pub(crate) line: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum ExpressionKind {
    Literal(Literal),
    Variable(String),
    Unary {
        operator: UnaryOperator,
        operand: Box<Expression>,
    },
    Binary {
        left: Box<Expression>,
        operator: BinaryOperator,
        right: Box<Expression>,
    },
    Call {
        name: String,
        arguments: Vec<Expression>,
    },
    List(Vec<Expression>),
    Map(Vec<(String, Expression)>),
    Index {
        target: Box<Expression>,
        index: Box<Expression>,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum Literal {
    String(String),
    Number(f64),
    Boolean(bool),
    Null,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum UnaryOperator {
    Not,
    Negate,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub(crate) enum ForSource {
    Range(Expression, Expression),
    Iterable(Expression),
}

#[derive(Debug, Clone)]
pub(crate) enum Statement {
    Let {
        name: String,
        value: Expression,
        line: usize,
    },
    Set {
        name: String,
        value: Expression,
        line: usize,
    },
    Print {
        value: Expression,
        line: usize,
    },
    If {
        condition: Expression,
        then_branch: Vec<Statement>,
        else_branch: Vec<Statement>,
        line: usize,
    },
    While {
        condition: Expression,
        body: Vec<Statement>,
        line: usize,
    },
    For {
        name: String,
        source: ForSource,
        body: Vec<Statement>,
        line: usize,
    },
    Function {
        name: String,
        params: Vec<String>,
        defaults: Vec<Option<Expression>>,
        body: Vec<Statement>,
        line: usize,
    },
    Return {
        value: Option<Expression>,
        line: usize,
    },
    Try {
        try_block: Vec<Statement>,
        catch_name: String,
        catch_block: Vec<Statement>,
        line: usize,
    },
    Break {
        line: usize,
    },
    Continue {
        line: usize,
    },
}

pub(crate) fn parse(tokens: Vec<Token>) -> Result<Vec<Statement>, Error> {
    let mut parser = Parser {
        tokens,
        current: 0,
        block_depth: 0,
        loop_depth: 0,
        function_depth: 0,
        expression_depth: 0,
    };
    parser.parse_statements(false)
}

pub(crate) fn parse_expression_from_tokens(
    tokens: Vec<Token>,
    line: usize,
) -> Result<Expression, Error> {
    let mut parser = Parser {
        tokens,
        current: 0,
        block_depth: 0,
        loop_depth: 0,
        function_depth: 0,
        expression_depth: 0,
    };
    let expression = parser.parse_expression()?;
    if !parser.is_at_end() {
        return Err(Error::new(line, "expected an expression"));
    }
    Ok(expression)
}

pub(crate) fn validate(statements: &[Statement]) -> Result<(), Error> {
    let mut functions = HashMap::new();
    collect_functions(statements, &mut functions)?;
    let mut scopes = vec![HashSet::new()];
    validate_statements(statements, &mut scopes, &functions)
}

fn collect_functions(
    statements: &[Statement],
    functions: &mut HashMap<String, (usize, usize)>,
) -> Result<(), Error> {
    for statement in statements {
        match statement {
            Statement::Function {
                name,
                params,
                defaults,
                body,
                line,
            } => {
                if functions.contains_key(name) {
                    return Err(Error::new(
                        *line,
                        format!("function `{name}` is already defined"),
                    ));
                }
                let mut seen = HashSet::new();
                for param in params {
                    if !seen.insert(param.clone()) {
                        return Err(Error::new(
                            *line,
                            format!("duplicate parameter `{param}` in function `{name}`"),
                        ));
                    }
                }
                let required = defaults.iter().filter(|d| d.is_none()).count();
                functions.insert(name.clone(), (required, params.len()));
                collect_functions(body, functions)?;
            }
            Statement::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_functions(then_branch, functions)?;
                collect_functions(else_branch, functions)?;
            }
            Statement::While { body, .. } => collect_functions(body, functions)?,
            Statement::For { body, .. } => collect_functions(body, functions)?,
            Statement::Try {
                try_block,
                catch_block,
                ..
            } => {
                collect_functions(try_block, functions)?;
                collect_functions(catch_block, functions)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The scope at the top of the stack. Every caller pushes a scope first, so
/// the stack is never empty; an empty stack is a bug that returns an error
/// instead of stopping the host program.
fn top_scope(scopes: &mut [HashSet<String>], line: usize) -> Result<&mut HashSet<String>, Error> {
    match scopes.last_mut() {
        Some(scope) => Ok(scope),
        None => Err(Error::new(line, "internal error: the scope stack is empty")),
    }
}

fn validate_statements(
    statements: &[Statement],
    scopes: &mut Vec<HashSet<String>>,
    functions: &HashMap<String, (usize, usize)>,
) -> Result<(), Error> {
    for statement in statements {
        match statement {
            Statement::Let { name, value, line } => {
                validate_expression(value, scopes, functions)?;
                let current_scope = top_scope(scopes, *line)?;
                if !current_scope.insert(name.clone()) {
                    return Err(Error::new(
                        *line,
                        format!("variable `{name}` is already defined in this block"),
                    ));
                }
            }
            Statement::Set { name, value, line } => {
                validate_expression(value, scopes, functions)?;
                if !scopes.iter().rev().any(|scope| scope.contains(name)) {
                    return Err(Error::new(
                        *line,
                        format!("variable `{name}` is not defined"),
                    ));
                }
            }
            Statement::Print { value, .. } => validate_expression(value, scopes, functions)?,
            Statement::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                validate_expression(condition, scopes, functions)?;
                scopes.push(HashSet::new());
                let then_result = validate_statements(then_branch, scopes, functions);
                scopes.pop();
                then_result?;

                scopes.push(HashSet::new());
                let else_result = validate_statements(else_branch, scopes, functions);
                scopes.pop();
                else_result?;
            }
            Statement::While {
                condition, body, ..
            } => {
                validate_expression(condition, scopes, functions)?;
                scopes.push(HashSet::new());
                let body_result = validate_statements(body, scopes, functions);
                scopes.pop();
                body_result?;
            }
            Statement::For {
                name,
                source,
                body,
                line,
            } => {
                match source {
                    ForSource::Range(start, end) => {
                        validate_expression(start, scopes, functions)?;
                        validate_expression(end, scopes, functions)?;
                    }
                    ForSource::Iterable(expr) => {
                        validate_expression(expr, scopes, functions)?;
                    }
                }
                scopes.push(HashSet::new());
                let current = top_scope(scopes, *line)?;
                if !current.insert(name.clone()) {
                    scopes.pop();
                    return Err(Error::new(
                        *line,
                        format!("variable `{name}` is already defined in this block"),
                    ));
                }
                let body_result = validate_statements(body, scopes, functions);
                scopes.pop();
                body_result?;
            }
            Statement::Try {
                try_block,
                catch_name,
                catch_block,
                line,
            } => {
                scopes.push(HashSet::new());
                let try_result = validate_statements(try_block, scopes, functions);
                scopes.pop();
                try_result?;

                scopes.push(HashSet::new());
                let current = top_scope(scopes, *line)?;
                if !current.insert(catch_name.clone()) {
                    scopes.pop();
                    return Err(Error::new(
                        *line,
                        format!("variable `{catch_name}` is already defined in this block"),
                    ));
                }
                let catch_result = validate_statements(catch_block, scopes, functions);
                scopes.pop();
                catch_result?;
            }
            Statement::Function {
                params,
                defaults,
                body,
                line,
                ..
            } => {
                scopes.push(HashSet::new());
                let mut result = Ok(());
                // A default value can use the parameters before it, so each one
                // is checked with the earlier parameters already in scope. It
                // also runs on every call, so a bad one must fail here rather
                // than in the middle of a program.
                for (param, default) in params.iter().zip(defaults.iter()) {
                    if let Some(expression) = default {
                        result = validate_expression(expression, scopes, functions);
                        if result.is_err() {
                            break;
                        }
                    }
                    let current = top_scope(scopes, *line)?;
                    if !current.insert(param.clone()) {
                        result = Err(Error::new(*line, format!("duplicate parameter `{param}`")));
                        break;
                    }
                }
                if result.is_ok() {
                    result = validate_statements(body, scopes, functions);
                }
                scopes.pop();
                result?;
            }
            Statement::Return { value, .. } => {
                if let Some(value) = value {
                    validate_expression(value, scopes, functions)?;
                }
            }
            Statement::Break { .. } | Statement::Continue { .. } => {}
        }
    }
    Ok(())
}

fn validate_expression(
    expression: &Expression,
    scopes: &[HashSet<String>],
    functions: &HashMap<String, (usize, usize)>,
) -> Result<(), Error> {
    match &expression.kind {
        ExpressionKind::Literal(_) => Ok(()),
        ExpressionKind::Variable(name) => {
            if scopes.iter().rev().any(|scope| scope.contains(name)) {
                Ok(())
            } else {
                Err(Error::new(
                    expression.line,
                    format!("variable `{name}` is not defined"),
                ))
            }
        }
        ExpressionKind::Unary { operand, .. } => validate_expression(operand, scopes, functions),
        ExpressionKind::Binary { left, right, .. } => {
            validate_expression(left, scopes, functions)?;
            validate_expression(right, scopes, functions)
        }
        ExpressionKind::Call { name, arguments } => {
            if functions.contains_key(name) {
                // Arity is checked at runtime so default parameters and their
                // names can produce a precise error.
            } else if let Some((expected, allowed)) = builtin_arity(name, arguments.len()) {
                if !allowed {
                    return Err(Error::new(
                        expression.line,
                        format!("function `{name}` expects {expected}"),
                    ));
                }
            } else {
                return Err(Error::new(
                    expression.line,
                    format!("unknown function `{name}`"),
                ));
            }
            for argument in arguments {
                validate_expression(argument, scopes, functions)?;
            }
            Ok(())
        }
        ExpressionKind::List(elements) => {
            for element in elements {
                validate_expression(element, scopes, functions)?;
            }
            Ok(())
        }
        ExpressionKind::Map(entries) => {
            for (_, value) in entries {
                validate_expression(value, scopes, functions)?;
            }
            Ok(())
        }
        ExpressionKind::Index { target, index } => {
            validate_expression(target, scopes, functions)?;
            validate_expression(index, scopes, functions)
        }
    }
}

struct Parser {
    tokens: Vec<Token>,
    current: usize,
    block_depth: usize,
    loop_depth: usize,
    function_depth: usize,
    expression_depth: usize,
}

impl Parser {
    fn parse_statements(&mut self, in_block: bool) -> Result<Vec<Statement>, Error> {
        let mut statements = Vec::new();
        self.skip_separators();

        while !self.is_at_end() && !(in_block && self.check(&TokenKind::RightBrace)) {
            if self.check(&TokenKind::RightBrace) {
                let token = self.peek();
                return Err(Error::at(token.line, token.column, "unexpected `}`"));
            }
            statements.push(self.parse_statement()?);
            if !self.is_at_end()
                && !(in_block && self.check(&TokenKind::RightBrace))
                && !self.is_separator()
            {
                let token = self.peek();
                return Err(Error::at(
                    token.line,
                    token.column,
                    "expected a newline or `;` between statements",
                ));
            }
            self.skip_separators();
        }

        if in_block {
            self.consume(TokenKind::RightBrace, "expected `}` to close this block")?;
        }
        Ok(statements)
    }

    fn parse_statement(&mut self) -> Result<Statement, Error> {
        let token = self.advance().clone();
        let keyword = match token.kind {
            TokenKind::Identifier(keyword) => keyword,
            _ => return Err(Error::at(token.line, token.column, "expected a statement")),
        };

        match keyword.as_str() {
            "let" => self.parse_binding(token.line, false),
            "set" => self.parse_binding(token.line, true),
            "print" => Ok(Statement::Print {
                value: self.parse_expression()?,
                line: token.line,
            }),
            "if" => self.parse_if(token.line),
            "while" => self.parse_while(token.line),
            "for" => self.parse_for(token.line),
            "fn" => self.parse_function(token.line),
            "try" => self.parse_try(token.line),
            "catch" => Err(Error::at(
                token.line,
                token.column,
                "`catch` must follow a `try { ... }` block: try { ... } catch name { ... }",
            )),
            "return" => {
                if self.function_depth == 0 {
                    return Err(Error::at(
                        token.line,
                        token.column,
                        "`return` is only allowed inside a function",
                    ));
                }
                self.parse_return(token.line)
            }
            "break" => {
                if self.loop_depth == 0 {
                    return Err(Error::at(
                        token.line,
                        token.column,
                        "`break` is only allowed inside a loop",
                    ));
                }
                Ok(Statement::Break { line: token.line })
            }
            "continue" => {
                if self.loop_depth == 0 {
                    return Err(Error::at(
                        token.line,
                        token.column,
                        "`continue` is only allowed inside a loop",
                    ));
                }
                Ok(Statement::Continue { line: token.line })
            }
            _ => Err(Error::at(
                token.line,
                token.column,
                format!("unknown statement `{keyword}`"),
            )),
        }
    }

    fn parse_binding(&mut self, line: usize, mutable: bool) -> Result<Statement, Error> {
        let name_token = self.advance().clone();
        let name = match name_token.kind {
            TokenKind::Identifier(name) if !is_keyword(&name) => name,
            _ => {
                return Err(Error::at(
                    name_token.line,
                    name_token.column,
                    "expected a variable name",
                ))
            }
        };
        self.consume(TokenKind::Equal, "expected `=` after variable name")?;
        let value = self.parse_expression()?;
        if mutable {
            Ok(Statement::Set { name, value, line })
        } else {
            Ok(Statement::Let { name, value, line })
        }
    }

    fn parse_if(&mut self, line: usize) -> Result<Statement, Error> {
        let condition = self.parse_expression()?;
        let then_branch = self.parse_block()?;

        let mut lookahead = self.current;
        while matches!(
            self.tokens.get(lookahead).map(|token| &token.kind),
            Some(TokenKind::Newline)
        ) {
            lookahead += 1;
        }
        let else_branch = if matches!(
            self.tokens.get(lookahead).map(|token| &token.kind),
            Some(TokenKind::Identifier(keyword)) if keyword == "else"
        ) {
            self.current = lookahead + 1;
            if matches!(
                self.peek().kind,
                TokenKind::Identifier(ref keyword) if keyword == "if"
            ) {
                let else_line = self.peek().line;
                self.advance();
                vec![self.parse_if(else_line)?]
            } else {
                self.parse_block()?
            }
        } else {
            Vec::new()
        };

        Ok(Statement::If {
            condition,
            then_branch,
            else_branch,
            line,
        })
    }

    fn parse_while(&mut self, line: usize) -> Result<Statement, Error> {
        let condition = self.parse_expression()?;
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        Ok(Statement::While {
            condition,
            body: body?,
            line,
        })
    }

    fn parse_for(&mut self, line: usize) -> Result<Statement, Error> {
        let name_token = self.advance().clone();
        let name = match name_token.kind {
            TokenKind::Identifier(name) if !is_keyword(&name) => name,
            _ => {
                return Err(Error::at(
                    name_token.line,
                    name_token.column,
                    "expected a loop variable",
                ))
            }
        };
        let in_token = self.advance().clone();
        match in_token.kind {
            TokenKind::Identifier(keyword) if keyword == "in" => {}
            _ => {
                return Err(Error::at(
                    in_token.line,
                    in_token.column,
                    "expected `in` after the loop variable",
                ));
            }
        }
        let first = self.parse_expression()?;
        let source = if self.matches(&TokenKind::DotDot) {
            let end = self.parse_expression()?;
            ForSource::Range(first, end)
        } else {
            ForSource::Iterable(first)
        };
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        Ok(Statement::For {
            name,
            source,
            body: body?,
            line,
        })
    }

    fn parse_function(&mut self, line: usize) -> Result<Statement, Error> {
        let name_token = self.advance().clone();
        let name = match name_token.kind {
            TokenKind::Identifier(name) if !is_keyword(&name) => name,
            _ => {
                return Err(Error::at(
                    name_token.line,
                    name_token.column,
                    "expected a function name",
                ))
            }
        };
        self.consume(TokenKind::LeftParen, "expected `(` after the function name")?;
        let mut params = Vec::new();
        let mut defaults: Vec<Option<Expression>> = Vec::new();
        let mut seen_default = false;
        if !self.check(&TokenKind::RightParen) {
            loop {
                let param_token = self.advance().clone();
                let param = match param_token.kind {
                    TokenKind::Identifier(param) if !is_keyword(&param) => param,
                    _ => {
                        return Err(Error::at(
                            param_token.line,
                            param_token.column,
                            "expected a parameter name",
                        ));
                    }
                };
                if params.contains(&param) {
                    return Err(Error::at(
                        param_token.line,
                        param_token.column,
                        format!("duplicate parameter `{param}`"),
                    ));
                }
                let default = if self.check(&TokenKind::Equal) {
                    self.advance();
                    seen_default = true;
                    Some(self.parse_expression()?)
                } else {
                    if seen_default {
                        return Err(Error::at(
                            param_token.line,
                            param_token.column,
                            format!(
                                "parameter `{param}` without a default cannot follow one with a default"
                            ),
                        ));
                    }
                    None
                };
                params.push(param);
                defaults.push(default);
                if self.check(&TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
        }
        self.consume(TokenKind::RightParen, "expected `)` after the parameters")?;
        // `break` and `continue` in a function body belong to a loop outside
        // the function; they cannot work, so they are refused.
        let outer_loop_depth = self.loop_depth;
        self.loop_depth = 0;
        self.function_depth += 1;
        let body = self.parse_block();
        self.function_depth -= 1;
        self.loop_depth = outer_loop_depth;
        let body = body?;
        Ok(Statement::Function {
            name,
            params,
            defaults,
            body,
            line,
        })
    }

    fn parse_try(&mut self, line: usize) -> Result<Statement, Error> {
        let try_block = self.parse_block()?;
        // expect catch keyword
        let catch_token = self.peek().clone();
        let catch_kw = match &catch_token.kind {
            TokenKind::Identifier(k) if k == "catch" => k.clone(),
            _ => {
                return Err(Error::at(
                    catch_token.line,
                    catch_token.column,
                    "missing `catch` block after `try`: try { ... } catch name { ... }",
                ))
            }
        };
        let _ = catch_kw;
        self.advance();
        let name_token = self.advance().clone();
        let catch_name = match name_token.kind {
            TokenKind::Identifier(name) if !is_keyword(&name) => name,
            _ => {
                return Err(Error::at(
                    name_token.line,
                    name_token.column,
                    "expected a variable name after `catch`",
                ))
            }
        };
        let catch_block = self.parse_block()?;
        Ok(Statement::Try {
            try_block,
            catch_name,
            catch_block,
            line,
        })
    }

    fn parse_return(&mut self, line: usize) -> Result<Statement, Error> {
        if self.check(&TokenKind::Newline)
            || self.check(&TokenKind::Semicolon)
            || self.check(&TokenKind::RightBrace)
            || self.is_at_end()
        {
            return Ok(Statement::Return { value: None, line });
        }
        let value = self.parse_expression()?;
        Ok(Statement::Return {
            value: Some(value),
            line,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Statement>, Error> {
        self.consume(TokenKind::LeftBrace, "expected `{` before block")?;
        self.block_depth += 1;
        if self.block_depth > 128 {
            self.block_depth -= 1;
            let token = self.peek();
            return Err(Error::at(
                token.line,
                token.column,
                "block nesting limit exceeded",
            ));
        }
        let result = self.parse_statements(true);
        self.block_depth -= 1;
        result
    }

    fn parse_expression(&mut self) -> Result<Expression, Error> {
        self.parse_precedence(1)
    }

    fn parse_precedence(&mut self, minimum_precedence: u8) -> Result<Expression, Error> {
        if self.expression_depth >= MAX_EXPRESSION_NESTING {
            let token = self.peek();
            return Err(Error::at(
                token.line,
                token.column,
                "expression nesting limit exceeded",
            ));
        }
        self.expression_depth += 1;
        let result = self.parse_precedence_inner(minimum_precedence);
        self.expression_depth -= 1;
        result
    }

    fn parse_precedence_inner(&mut self, minimum_precedence: u8) -> Result<Expression, Error> {
        let mut left = self.parse_unary()?;
        let mut operator_count = 0;

        while let Some((operator, precedence)) = binary_operator(&self.peek().kind) {
            if precedence < minimum_precedence {
                break;
            }
            if operator_count >= MAX_CHAIN_OPERATORS {
                let token = self.peek();
                return Err(Error::at(
                    token.line,
                    token.column,
                    "expression nesting limit exceeded",
                ));
            }
            operator_count += 1;
            self.advance();
            let right = self.parse_precedence(precedence + 1)?;
            let line = left.line;
            left = Expression {
                kind: ExpressionKind::Binary {
                    left: Box::new(left),
                    operator,
                    right: Box::new(right),
                },
                line,
            };
        }

        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expression, Error> {
        if self.expression_depth >= MAX_EXPRESSION_NESTING {
            let token = self.peek();
            return Err(Error::at(
                token.line,
                token.column,
                "expression nesting limit exceeded",
            ));
        }
        self.expression_depth += 1;
        let result = self.parse_unary_inner();
        self.expression_depth -= 1;
        result
    }

    fn parse_unary_inner(&mut self) -> Result<Expression, Error> {
        let operator = match &self.peek().kind {
            TokenKind::Bang => Some(UnaryOperator::Not),
            TokenKind::Minus => Some(UnaryOperator::Negate),
            TokenKind::Identifier(keyword) if keyword == "not" => Some(UnaryOperator::Not),
            _ => None,
        };
        if let Some(operator) = operator {
            let line = self.advance().line;
            let operand = self.parse_unary()?;
            return Ok(Expression {
                kind: ExpressionKind::Unary {
                    operator,
                    operand: Box::new(operand),
                },
                line,
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expression, Error> {
        let token = self.peek().clone();
        let mut expression = match token.kind {
            TokenKind::LeftBracket => {
                self.advance();
                let mut elements = Vec::new();
                if !self.check(&TokenKind::RightBracket) {
                    loop {
                        elements.push(self.parse_expression()?);
                        if self.check(&TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }
                let line = token.line;
                self.consume(TokenKind::RightBracket, "expected `]` after list")?;
                Expression {
                    kind: ExpressionKind::List(elements),
                    line,
                }
            }
            TokenKind::LeftBrace => {
                self.advance();
                let line = token.line;
                let mut entries: Vec<(String, Expression)> = Vec::new();
                if !self.check(&TokenKind::RightBrace) {
                    loop {
                        let key_token = self.advance().clone();
                        let key = match key_token.kind {
                            TokenKind::String(key) => key,
                            _ => {
                                return Err(Error::at(
                                    key_token.line,
                                    key_token.column,
                                    "map keys must be strings, as in {\"name\": \"Ada\"}",
                                ))
                            }
                        };
                        self.consume(TokenKind::Colon, "expected `:` after the map key")?;
                        let value = self.parse_expression()?;
                        // A repeated key keeps its first position and takes
                        // the last value, the same rule `put` and JSON use.
                        if let Some(entry) = entries.iter_mut().find(|(k, _)| *k == key) {
                            entry.1 = value;
                        } else {
                            entries.push((key, value));
                        }
                        if self.check(&TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }
                self.consume(TokenKind::RightBrace, "expected `}` after map")?;
                Expression {
                    kind: ExpressionKind::Map(entries),
                    line,
                }
            }
            TokenKind::String(value) => {
                self.advance();
                Expression {
                    kind: ExpressionKind::Literal(Literal::String(value)),
                    line: token.line,
                }
            }
            TokenKind::Interpolated(segments) => {
                self.advance();
                let line = token.line;
                let mut result: Option<Expression> = None;
                for segment in segments {
                    let part = match segment {
                        StringSegment::Text(value) => Expression {
                            kind: ExpressionKind::Literal(Literal::String(value)),
                            line,
                        },
                        StringSegment::Expr(tokens) => {
                            let inner = parse_expression_from_tokens(tokens, line)?;
                            Expression {
                                kind: ExpressionKind::Call {
                                    name: "str".to_owned(),
                                    arguments: vec![inner],
                                },
                                line,
                            }
                        }
                    };
                    result = Some(match result {
                        None => part,
                        Some(left) => Expression {
                            kind: ExpressionKind::Binary {
                                left: Box::new(left),
                                operator: BinaryOperator::Add,
                                right: Box::new(part),
                            },
                            line,
                        },
                    });
                }
                result.unwrap_or(Expression {
                    kind: ExpressionKind::Literal(Literal::String(String::new())),
                    line,
                })
            }
            TokenKind::Number(value) => {
                self.advance();
                Expression {
                    kind: ExpressionKind::Literal(Literal::Number(value)),
                    line: token.line,
                }
            }
            TokenKind::LeftParen => {
                self.advance();
                let expression = self.parse_expression()?;
                self.consume(TokenKind::RightParen, "expected `)` after expression")?;
                expression
            }
            TokenKind::Identifier(name) if name == "true" || name == "false" => {
                self.advance();
                Expression {
                    kind: ExpressionKind::Literal(Literal::Boolean(name == "true")),
                    line: token.line,
                }
            }
            TokenKind::Identifier(name) if name == "null" => {
                self.advance();
                Expression {
                    kind: ExpressionKind::Literal(Literal::Null),
                    line: token.line,
                }
            }
            TokenKind::Identifier(name) => {
                self.advance();
                if self.matches(&TokenKind::LeftParen) {
                    let arguments = self.parse_arguments()?;
                    Expression {
                        kind: ExpressionKind::Call { name, arguments },
                        line: token.line,
                    }
                } else {
                    Expression {
                        kind: ExpressionKind::Variable(name),
                        line: token.line,
                    }
                }
            }
            _ => {
                let token = self.advance().clone();
                return Err(Error::at(
                    token.line,
                    token.column,
                    "expected an expression",
                ));
            }
        };

        // Postfix indexing: expr[index]
        while self.check(&TokenKind::LeftBracket) {
            self.advance();
            let index = self.parse_expression()?;
            let line = expression.line;
            self.consume(TokenKind::RightBracket, "expected `]` after index")?;
            expression = Expression {
                kind: ExpressionKind::Index {
                    target: Box::new(expression),
                    index: Box::new(index),
                },
                line,
            };
        }

        Ok(expression)
    }

    fn parse_arguments(&mut self) -> Result<Vec<Expression>, Error> {
        let mut arguments = Vec::new();
        if self.check(&TokenKind::RightParen) {
            self.advance();
            return Ok(arguments);
        }
        loop {
            arguments.push(self.parse_expression()?);
            if !self.matches(&TokenKind::Comma) {
                break;
            }
        }
        self.consume(TokenKind::RightParen, "expected `)` after arguments")?;
        Ok(arguments)
    }

    fn skip_separators(&mut self) {
        while self.is_separator() {
            self.advance();
        }
    }

    fn is_separator(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Newline | TokenKind::Semicolon)
    }

    fn is_at_end(&self) -> bool {
        self.check(&TokenKind::Eof)
    }

    fn check(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }

    fn matches(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn consume(&mut self, kind: TokenKind, message: &str) -> Result<(), Error> {
        if self.check(&kind) {
            self.advance();
            Ok(())
        } else {
            let token = self.peek();
            Err(Error::at(token.line, token.column, message))
        }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.current]
    }

    fn advance(&mut self) -> &Token {
        let current = self.current;
        if !self.is_at_end() {
            self.current += 1;
        }
        &self.tokens[current]
    }
}

fn binary_operator(kind: &TokenKind) -> Option<(BinaryOperator, u8)> {
    let operator = match kind {
        TokenKind::Identifier(keyword) if keyword == "or" => (BinaryOperator::Or, 1),
        TokenKind::Identifier(keyword) if keyword == "and" => (BinaryOperator::And, 2),
        TokenKind::EqualEqual => (BinaryOperator::Equal, 3),
        TokenKind::BangEqual => (BinaryOperator::NotEqual, 3),
        TokenKind::Less => (BinaryOperator::Less, 4),
        TokenKind::LessEqual => (BinaryOperator::LessEqual, 4),
        TokenKind::Greater => (BinaryOperator::Greater, 4),
        TokenKind::GreaterEqual => (BinaryOperator::GreaterEqual, 4),
        TokenKind::Plus => (BinaryOperator::Add, 5),
        TokenKind::Minus => (BinaryOperator::Subtract, 5),
        TokenKind::Star => (BinaryOperator::Multiply, 6),
        TokenKind::Slash => (BinaryOperator::Divide, 6),
        TokenKind::Percent => (BinaryOperator::Remainder, 6),
        _ => return None,
    };
    Some(operator)
}

/// Arity of every built-in function: the message fragment and whether the
/// given argument count is allowed. `None` means the name is not a built-in.
fn builtin_arity(name: &str, count: usize) -> Option<(&'static str, bool)> {
    let (expected, allowed) = match name {
        "arg" | "len" | "str" | "num" | "upper" | "lower" | "trim" | "abs" | "sqrt" | "env"
        | "open" | "read" | "keys" | "values" | "sort" | "reverse" | "json_parse"
        | "format_date" | "format_time" => ("1 argument", count == 1),
        "contains" | "starts" | "ends" | "min" | "max" | "index" | "repeat" | "pow" | "append"
        | "gcd" | "lcm" | "join" | "has" | "remove" | "merge" | "write" | "append_text"
        | "random_int" => ("2 arguments", count == 2),
        "replace" | "sub" | "clamp" | "put" => ("3 arguments", count == 3),
        "input" => ("0 or 1 argument", count <= 1),
        "os" | "home" | "sep" | "cwd" | "random" | "now" => ("0 arguments", count == 0),
        "split" | "json_stringify" => ("1 or 2 arguments", count == 1 || count == 2),
        _ => return None,
    };
    Some((expected, allowed))
}

fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "let"
            | "set"
            | "print"
            | "if"
            | "else"
            | "while"
            | "for"
            | "in"
            | "fn"
            | "return"
            | "break"
            | "continue"
            | "true"
            | "false"
            | "null"
            | "and"
            | "or"
            | "not"
    )
}
