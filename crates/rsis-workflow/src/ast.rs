use crate::value::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathSeg {
    Name(String),
    Index(usize),
}

impl PathSeg {
    pub fn name(&self) -> Option<&str> {
        match self {
            PathSeg::Name(name) => Some(name),
            PathSeg::Index(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Literal(Value),
    Variable(Vec<PathSeg>),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    And,
    Or,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Expr {
    pub fn variable_name(&self) -> Option<String> {
        match self {
            Expr::Variable(segments) => {
                let mut name = String::new();
                for (index, segment) in segments.iter().enumerate() {
                    if let PathSeg::Name(part) = segment {
                        if index > 0 {
                            name.push('.');
                        }
                        name.push_str(part);
                    }
                }
                (!name.is_empty()).then_some(name)
            }
            _ => None,
        }
    }

    pub fn collect_variables(&self, out: &mut Vec<String>) {
        match self {
            Expr::Literal(_) => {}
            Expr::Variable(segments) => {
                let mut name = String::new();
                for segment in segments {
                    if let PathSeg::Name(part) = segment {
                        if !name.is_empty() {
                            name.push('.');
                        }
                        name.push_str(part);
                    }
                }
                if !name.is_empty() && !out.contains(&name) {
                    out.push(name);
                }
            }
            Expr::Unary(_, operand) => operand.collect_variables(out),
            Expr::Binary(_, lhs, rhs) => {
                lhs.collect_variables(out);
                rhs.collect_variables(out);
            }
            Expr::Call(_, args) => {
                for arg in args {
                    arg.collect_variables(out);
                }
            }
        }
    }

    pub fn collect_calls(&self, out: &mut Vec<String>) {
        match self {
            Expr::Literal(_) | Expr::Variable(_) => {}
            Expr::Unary(_, operand) => operand.collect_calls(out),
            Expr::Binary(_, lhs, rhs) => {
                lhs.collect_calls(out);
                rhs.collect_calls(out);
            }
            Expr::Call(name, args) => {
                if !out.contains(name) {
                    out.push(name.clone());
                }
                for arg in args {
                    arg.collect_calls(out);
                }
            }
        }
    }
}
