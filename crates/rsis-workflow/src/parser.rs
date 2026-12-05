use crate::ast::{BinaryOp, Expr, UnaryOp};
use crate::error::ExprError;
use crate::lexer::{Token, TokenRef, lex};
use crate::value::Value;

pub fn parse(source: &str) -> Result<Expr, ExprError> {
    let tokens = lex(source)?;
    let mut parser = Parser { tokens, index: 0 };
    let expression = parser.parse_binary(0)?;
    if parser.index < parser.tokens.len() {
        let token_ref = &parser.tokens[parser.index];
        return Err(ExprError::parse(
            format!("unexpected trailing input near {:?}", token_ref.token),
            token_ref.position,
        ));
    }
    Ok(expression)
}

struct Parser {
    tokens: Vec<TokenRef>,
    index: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens
            .get(self.index)
            .map(|token_ref| &token_ref.token)
    }

    fn advance(&mut self) -> Option<&TokenRef> {
        let token_ref = self.tokens.get(self.index);
        if token_ref.is_some() {
            self.index += 1;
        }
        token_ref
    }

    fn precedence(token: &Token) -> Option<u8> {
        match token {
            Token::Or => Some(1),
            Token::And => Some(2),
            Token::Eq | Token::Ne | Token::Lt | Token::Le | Token::Gt | Token::Ge => Some(3),
            Token::Plus | Token::Minus => Some(4),
            Token::Star | Token::Slash | Token::Percent => Some(5),
            _ => None,
        }
    }

    fn binary_op(token: &Token) -> Option<BinaryOp> {
        match token {
            Token::Or => Some(BinaryOp::Or),
            Token::And => Some(BinaryOp::And),
            Token::Eq => Some(BinaryOp::Eq),
            Token::Ne => Some(BinaryOp::Ne),
            Token::Lt => Some(BinaryOp::Lt),
            Token::Le => Some(BinaryOp::Le),
            Token::Gt => Some(BinaryOp::Gt),
            Token::Ge => Some(BinaryOp::Ge),
            Token::Plus => Some(BinaryOp::Add),
            Token::Minus => Some(BinaryOp::Sub),
            Token::Star => Some(BinaryOp::Mul),
            Token::Slash => Some(BinaryOp::Div),
            Token::Percent => Some(BinaryOp::Rem),
            _ => None,
        }
    }

    fn parse_binary(&mut self, min_precedence: u8) -> Result<Expr, ExprError> {
        let mut lhs = self.parse_unary()?;
        while let Some(token) = self.peek().cloned() {
            let Some(precedence) = Self::precedence(&token) else {
                break;
            };
            if precedence < min_precedence {
                break;
            }
            let position = self
                .advance()
                .map(|token_ref| token_ref.position)
                .unwrap_or(0);
            let op = Self::binary_op(&token)
                .ok_or_else(|| ExprError::parse("expected binary operator", position))?;
            let rhs = self.parse_binary(precedence + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ExprError> {
        let Some(token_ref) = self.tokens.get(self.index) else {
            return Err(ExprError::parse(
                "unexpected end of expression",
                self.end_position(),
            ));
        };
        match &token_ref.token {
            Token::Not => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary(UnaryOp::Not, Box::new(operand)))
            }
            Token::Minus => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary(UnaryOp::Neg, Box::new(operand)))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, ExprError> {
        let Some(token_ref) = self.advance().cloned() else {
            return Err(ExprError::parse(
                "unexpected end of expression",
                self.end_position(),
            ));
        };
        let position = token_ref.position;
        match token_ref.token {
            Token::Int(value) => Ok(Expr::Literal(Value::Int(value))),
            Token::Str(value) => Ok(Expr::Literal(Value::Str(value))),
            Token::Var(segments) => Ok(Expr::Variable(segments)),
            Token::Ident(name) => match name.as_str() {
                "true" => Ok(Expr::Literal(Value::Bool(true))),
                "false" => Ok(Expr::Literal(Value::Bool(false))),
                "null" => Ok(Expr::Literal(Value::Null)),
                _ => {
                    if self.peek() == Some(&Token::LParen) {
                        self.advance();
                        let args = self.parse_call_args(position)?;
                        Ok(Expr::Call(name, args))
                    } else {
                        Err(ExprError::parse(
                            format!("unknown identifier '{name}' (variables use ${{...}} syntax)"),
                            position,
                        ))
                    }
                }
            },
            Token::LParen => {
                let inner = self.parse_binary(0)?;
                if self.advance().map(|token_ref| &token_ref.token) != Some(&Token::RParen) {
                    return Err(ExprError::parse("expected ')'", position));
                }
                Ok(inner)
            }
            other => Err(ExprError::parse(
                format!("unexpected token {other:?}"),
                position,
            )),
        }
    }

    fn parse_call_args(&mut self, start: usize) -> Result<Vec<Expr>, ExprError> {
        let mut args = Vec::new();
        if self.peek() == Some(&Token::RParen) {
            self.advance();
            return Ok(args);
        }
        loop {
            args.push(self.parse_binary(0)?);
            match self.advance().map(|token_ref| token_ref.token.clone()) {
                Some(Token::Comma) => continue,
                Some(Token::RParen) => return Ok(args),
                _ => return Err(ExprError::parse("expected ',' or ')'", start)),
            }
        }
    }

    fn end_position(&self) -> usize {
        self.tokens
            .last()
            .map(|token_ref| token_ref.position + 1)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_precedence_correctly() {
        assert_eq!(
            parse("1 + 2 * 3").map(|expr| format!("{expr:?}")).unwrap(),
            format!(
                "{:?}",
                Expr::Binary(
                    BinaryOp::Add,
                    Box::new(Expr::Literal(Value::Int(1))),
                    Box::new(Expr::Binary(
                        BinaryOp::Mul,
                        Box::new(Expr::Literal(Value::Int(2))),
                        Box::new(Expr::Literal(Value::Int(3)))
                    ))
                )
            )
        );
    }

    #[test]
    fn collects_variable_names() {
        let expr = parse("${task.a} || ${var.b} == ${task.a}").unwrap();
        let mut names = Vec::new();
        expr.collect_variables(&mut names);
        assert_eq!(names, vec!["task.a".to_string(), "var.b".to_string()]);
    }

    #[test]
    fn rejects_bare_identifier() {
        assert!(parse("just_a_name").is_err());
    }

    #[test]
    fn rejects_trailing_tokens() {
        assert!(parse("1 2").is_err());
        assert!(parse("(1").is_err());
    }

    #[test]
    fn parses_calls_and_indexing() {
        assert!(parse("len(${selected_components})").is_ok());
        assert!(parse("contains(${list}, ${selected_components[0]})").is_ok());
    }
}
