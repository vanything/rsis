use crate::ast::PathSeg;
use crate::error::ExprError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Str(String),
    Int(i64),
    Ident(String),
    Var(Vec<PathSeg>),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    And,
    Or,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
}

#[derive(Clone, Debug)]
pub struct TokenRef {
    pub token: Token,
    pub position: usize,
}

pub fn lex(source: &str) -> Result<Vec<TokenRef>, ExprError> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        index: 0,
        depth: 0,
    };
    let mut tokens = Vec::new();
    while let Some(token_ref) = lexer.next_token()? {
        tokens.push(token_ref);
    }
    Ok(tokens)
}

struct Lexer {
    chars: Vec<char>,
    index: usize,
    depth: u32,
}

impl Lexer {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let current = self.peek();
        if current.is_some() {
            self.index += 1;
        }
        current
    }

    fn next_token(&mut self) -> Result<Option<TokenRef>, ExprError> {
        loop {
            let position = self.index;
            let current = match self.peek() {
                Some(current) => current,
                None => return Ok(None),
            };
            if current.is_whitespace() {
                self.advance();
                continue;
            }
            let token = match current {
                '(' => {
                    self.advance();
                    Token::LParen
                }
                ')' => {
                    self.advance();
                    Token::RParen
                }
                '[' => {
                    self.advance();
                    Token::LBracket
                }
                ']' => {
                    self.advance();
                    Token::RBracket
                }
                ',' => {
                    self.advance();
                    Token::Comma
                }
                '+' => {
                    self.advance();
                    Token::Plus
                }
                '-' => {
                    self.advance();
                    Token::Minus
                }
                '*' => {
                    self.advance();
                    Token::Star
                }
                '/' => {
                    self.advance();
                    Token::Slash
                }
                '%' => {
                    self.advance();
                    Token::Percent
                }
                '&' => {
                    self.advance();
                    if self.advance() == Some('&') {
                        Token::And
                    } else {
                        return Err(ExprError::parse("expected '&&'", position));
                    }
                }
                '|' => {
                    self.advance();
                    if self.advance() == Some('|') {
                        Token::Or
                    } else {
                        return Err(ExprError::parse("expected '||'", position));
                    }
                }
                '!' => {
                    self.advance();
                    if self.peek() == Some('=') {
                        self.advance();
                        Token::Ne
                    } else {
                        Token::Not
                    }
                }
                '=' => {
                    self.advance();
                    if self.advance() == Some('=') {
                        Token::Eq
                    } else {
                        return Err(ExprError::parse("expected '=='", position));
                    }
                }
                '<' => {
                    self.advance();
                    if self.peek() == Some('=') {
                        self.advance();
                        Token::Le
                    } else {
                        Token::Lt
                    }
                }
                '>' => {
                    self.advance();
                    if self.peek() == Some('=') {
                        self.advance();
                        Token::Ge
                    } else {
                        Token::Gt
                    }
                }
                '"' => {
                    self.advance();
                    Token::Str(self.lex_string(position)?)
                }
                '$' => {
                    self.advance();
                    if self.advance() != Some('{') {
                        return Err(ExprError::parse("expected '{' after '$'", position));
                    }
                    Token::Var(self.lex_variable(position)?)
                }
                current if current.is_ascii_digit() => Token::Int(self.lex_int(position)?),
                current if current.is_ascii_alphabetic() || current == '_' => {
                    Token::Ident(self.lex_ident())
                }
                other => {
                    return Err(ExprError::parse(
                        format!("unexpected character '{other}'"),
                        position,
                    ));
                }
            };
            return Ok(Some(TokenRef { token, position }));
        }
    }

    fn lex_string(&mut self, start: usize) -> Result<String, ExprError> {
        let mut text = String::new();
        loop {
            let position = self.index;
            let current = self
                .advance()
                .ok_or_else(|| ExprError::parse("unterminated string", start))?;
            match current {
                '"' => return Ok(text),
                '\\' => {
                    let escape = self
                        .advance()
                        .ok_or_else(|| ExprError::parse("unterminated escape", position))?;
                    let rendered = match escape {
                        '"' => '"',
                        '\\' => '\\',
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '0' => '\0',
                        other => {
                            return Err(ExprError::parse(
                                format!("unknown escape '\\{other}'"),
                                position,
                            ));
                        }
                    };
                    text.push(rendered);
                }
                current => text.push(current),
            }
        }
    }

    fn lex_int(&mut self, start: usize) -> Result<i64, ExprError> {
        let mut digits = String::new();
        while let Some(current) = self.peek() {
            if current.is_ascii_digit() {
                digits.push(current);
                self.advance();
            } else {
                break;
            }
        }
        digits
            .parse::<i64>()
            .map_err(|_| ExprError::parse("integer literal out of range", start))
    }

    fn lex_ident(&mut self) -> String {
        let mut ident = String::new();
        while let Some(current) = self.peek() {
            if current.is_ascii_alphanumeric() || current == '_' {
                ident.push(current);
                self.advance();
            } else {
                break;
            }
        }
        ident
    }

    fn lex_variable(&mut self, start: usize) -> Result<Vec<PathSeg>, ExprError> {
        self.depth += 1;
        if self.depth > 4 {
            return Err(ExprError::parse("variable path nesting too deep", start));
        }
        let mut segments = Vec::new();
        let first = self.lex_ident();
        if first.is_empty() {
            return Err(ExprError::parse("expected variable name after '${'", start));
        }
        segments.push(PathSeg::Name(first));
        loop {
            let position = self.index;
            match self.peek() {
                Some('.') => {
                    self.advance();
                    let name = self.lex_ident();
                    if name.is_empty() {
                        return Err(ExprError::parse("expected name after '.'", position));
                    }
                    if matches!(segments.last(), Some(PathSeg::Index(_))) {
                        return Err(ExprError::parse(
                            "member access after index is not supported",
                            position,
                        ));
                    }
                    segments.push(PathSeg::Name(name));
                }
                Some('[') => {
                    self.advance();
                    let index_text = {
                        let mut digits = String::new();
                        while let Some(current) = self.peek() {
                            if current.is_ascii_digit() {
                                digits.push(current);
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        digits
                    };
                    if index_text.is_empty() {
                        return Err(ExprError::parse("expected index digits", position));
                    }
                    let index = index_text
                        .parse::<usize>()
                        .map_err(|_| ExprError::parse("index out of range", position))?;
                    if self.advance() != Some(']') {
                        return Err(ExprError::parse("expected ']'", position));
                    }
                    segments.push(PathSeg::Index(index));
                }
                Some('}') => {
                    self.advance();
                    self.depth -= 1;
                    return Ok(segments);
                }
                _ => {
                    return Err(ExprError::parse("expected '}' closing variable", position));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(source: &str) -> Vec<Token> {
        lex(source)
            .unwrap()
            .into_iter()
            .map(|token_ref| token_ref.token)
            .collect()
    }

    #[test]
    fn lexes_operators_and_literals() {
        let result = tokens(r#"a && b || !c == != <= >= < > + - * / % 42 "hi\n""#);
        assert!(result.contains(&Token::And));
        assert!(result.contains(&Token::Or));
        assert!(result.contains(&Token::Not));
        assert!(result.contains(&Token::Eq));
        assert!(result.contains(&Token::Ne));
        assert!(result.contains(&Token::Le));
        assert!(result.contains(&Token::Ge));
        assert!(result.contains(&Token::Int(42)));
        assert!(result.contains(&Token::Str("hi\n".to_string())));
    }

    #[test]
    fn lexes_variable_paths() {
        let result = tokens("${task.desktop_shortcut}");
        assert_eq!(
            result,
            vec![Token::Var(vec![
                PathSeg::Name("task".into()),
                PathSeg::Name("desktop_shortcut".into())
            ])]
        );
        let result = tokens("${selected_components[0]}");
        assert_eq!(
            result,
            vec![Token::Var(vec![
                PathSeg::Name("selected_components".into()),
                PathSeg::Index(0)
            ])]
        );
    }

    #[test]
    fn rejects_single_ampersand() {
        assert!(lex("a & b").is_err());
    }

    #[test]
    fn rejects_unterminated_string() {
        assert!(lex("\"abc").is_err());
    }

    #[test]
    fn rejects_bad_variable_syntax() {
        assert!(lex("${}").is_err());
        assert!(lex("${a").is_err());
        assert!(lex("${a.}").is_err());
        assert!(lex("${a[}").is_err());
    }
}
