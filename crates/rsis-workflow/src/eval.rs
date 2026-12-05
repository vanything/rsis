use rsis_ir::Version;

use crate::ast::{BinaryOp, Expr, PathSeg, UnaryOp};
use crate::context::Context;
use crate::error::ExprError;
use crate::value::Value;

pub trait EvalHost {
    fn file_exists(&self, path: &str) -> Result<bool, ExprError>;
    fn dir_exists(&self, path: &str) -> Result<bool, ExprError>;
}

pub struct NoHost;

impl EvalHost for NoHost {
    fn file_exists(&self, _path: &str) -> Result<bool, ExprError> {
        Err(ExprError::runtime(
            "filesystem functions require an evaluation host",
        ))
    }

    fn dir_exists(&self, _path: &str) -> Result<bool, ExprError> {
        Err(ExprError::runtime(
            "filesystem functions require an evaluation host",
        ))
    }
}

pub fn eval(expr: &Expr, context: &Context, host: &dyn EvalHost) -> Result<Value, ExprError> {
    match expr {
        Expr::Literal(value) => Ok(value.clone()),
        Expr::Variable(segments) => eval_variable(segments, context),
        Expr::Unary(op, operand) => {
            let value = eval(operand, context, host)?;
            match op {
                UnaryOp::Not => match value {
                    Value::Bool(inner) => Ok(Value::Bool(!inner)),
                    other => Err(ExprError::type_error(format!(
                        "operator '!' requires bool, got {}",
                        other.kind_name()
                    ))),
                },
                UnaryOp::Neg => match value {
                    Value::Int(inner) => Ok(Value::Int(inner.wrapping_neg())),
                    other => Err(ExprError::type_error(format!(
                        "unary '-' requires int, got {}",
                        other.kind_name()
                    ))),
                },
            }
        }
        Expr::Binary(op, lhs, rhs) => eval_binary(op, lhs, rhs, context, host),
        Expr::Call(name, args) => eval_call(name, args, context, host),
    }
}

fn eval_variable(segments: &[PathSeg], context: &Context) -> Result<Value, ExprError> {
    let mut name = String::new();
    let mut indexes: Vec<usize> = Vec::new();
    for segment in segments {
        match segment {
            PathSeg::Name(part) => {
                if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(part);
            }
            PathSeg::Index(index) => indexes.push(*index),
        }
    }
    let mut value = context
        .get(&name)
        .cloned()
        .ok_or_else(|| ExprError::runtime(format!("unknown variable '{name}'")))?;
    for index in indexes {
        match value {
            Value::List(items) => {
                value = items
                    .get(index)
                    .cloned()
                    .ok_or_else(|| ExprError::runtime(format!("index {index} out of bounds")))?;
            }
            other => {
                return Err(ExprError::type_error(format!(
                    "cannot index into {}",
                    other.kind_name()
                )));
            }
        }
    }
    Ok(value)
}

fn eval_binary(
    op: &BinaryOp,
    lhs_expr: &Expr,
    rhs_expr: &Expr,
    context: &Context,
    host: &dyn EvalHost,
) -> Result<Value, ExprError> {
    if matches!(op, BinaryOp::And | BinaryOp::Or) {
        let lhs = eval(lhs_expr, context, host)?;
        let lhs_bool = lhs.as_bool().ok_or_else(|| {
            ExprError::type_error(format!(
                "logical operator requires bool, got {}",
                lhs.kind_name()
            ))
        })?;
        match (op, lhs_bool) {
            (BinaryOp::And, false) => return Ok(Value::Bool(false)),
            (BinaryOp::Or, true) => return Ok(Value::Bool(true)),
            _ => {}
        }
        let rhs = eval(rhs_expr, context, host)?;
        let rhs_bool = rhs.as_bool().ok_or_else(|| {
            ExprError::type_error(format!(
                "logical operator requires bool, got {}",
                rhs.kind_name()
            ))
        })?;
        return Ok(Value::Bool(rhs_bool));
    }

    let lhs = eval(lhs_expr, context, host)?;
    let rhs = eval(rhs_expr, context, host)?;

    match op {
        BinaryOp::Eq => Ok(Value::Bool(values_equal(&lhs, &rhs)?)),
        BinaryOp::Ne => Ok(Value::Bool(!values_equal(&lhs, &rhs)?)),
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let lhs_int = lhs.as_int().ok_or_else(|| {
                ExprError::type_error(format!(
                    "relational operator requires int, got {}",
                    lhs.kind_name()
                ))
            })?;
            let rhs_int = rhs.as_int().ok_or_else(|| {
                ExprError::type_error(format!(
                    "relational operator requires int, got {}",
                    rhs.kind_name()
                ))
            })?;
            let result = match op {
                BinaryOp::Lt => lhs_int < rhs_int,
                BinaryOp::Le => lhs_int <= rhs_int,
                BinaryOp::Gt => lhs_int > rhs_int,
                BinaryOp::Ge => lhs_int >= rhs_int,
                _ => unreachable!(),
            };
            Ok(Value::Bool(result))
        }
        BinaryOp::Add => match (&lhs, &rhs) {
            (Value::Int(left), Value::Int(right)) => left
                .checked_add(*right)
                .map(Value::Int)
                .ok_or_else(|| ExprError::runtime("integer overflow in '+'")),
            (Value::Str(left), Value::Str(right)) => Ok(Value::Str(format!("{left}{right}"))),
            (Value::List(left), Value::List(right)) => {
                let mut combined = left.clone();
                combined.extend(right.clone());
                Ok(Value::List(combined))
            }
            _ => Err(ExprError::type_error(format!(
                "operator '+' requires int+int, string+string, or list+list, got {} + {}",
                lhs.kind_name(),
                rhs.kind_name()
            ))),
        },
        BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
            let lhs_int = lhs.as_int().ok_or_else(|| {
                ExprError::type_error(format!(
                    "arithmetic operator requires int, got {}",
                    lhs.kind_name()
                ))
            })?;
            let rhs_int = rhs.as_int().ok_or_else(|| {
                ExprError::type_error(format!(
                    "arithmetic operator requires int, got {}",
                    rhs.kind_name()
                ))
            })?;
            let result = match op {
                BinaryOp::Sub => lhs_int
                    .checked_sub(rhs_int)
                    .ok_or_else(|| ExprError::runtime("integer overflow in '-'")),
                BinaryOp::Mul => lhs_int
                    .checked_mul(rhs_int)
                    .ok_or_else(|| ExprError::runtime("integer overflow in '*'")),
                BinaryOp::Div => {
                    if rhs_int == 0 {
                        return Err(ExprError::runtime("division by zero"));
                    }
                    lhs_int
                        .checked_div(rhs_int)
                        .ok_or_else(|| ExprError::runtime("integer overflow in '/'"))
                }
                BinaryOp::Rem => {
                    if rhs_int == 0 {
                        return Err(ExprError::runtime("remainder by zero"));
                    }
                    Ok(lhs_int.wrapping_rem(rhs_int))
                }
                _ => unreachable!(),
            };
            match result {
                Ok(value) => Ok(Value::Int(value)),
                Err(error) => Err(error),
            }
        }
        BinaryOp::And | BinaryOp::Or => unreachable!(),
    }
}

fn values_equal(lhs: &Value, rhs: &Value) -> Result<bool, ExprError> {
    if matches!(lhs, Value::Null) || matches!(rhs, Value::Null) {
        return Ok(matches!(lhs, Value::Null) && matches!(rhs, Value::Null));
    }
    match (lhs, rhs) {
        (Value::Null, _) | (_, Value::Null) => Ok(false),
        (Value::Bool(left), Value::Bool(right)) => Ok(left == right),
        (Value::Int(left), Value::Int(right)) => Ok(left == right),
        (Value::Str(left), Value::Str(right)) => Ok(left == right),
        (Value::List(left), Value::List(right)) => {
            if left.len() != right.len() {
                return Ok(false);
            }
            for (left_item, right_item) in left.iter().zip(right.iter()) {
                if !values_equal(left_item, right_item)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        _ => Err(ExprError::type_error(format!(
            "cannot compare {} with {}",
            lhs.kind_name(),
            rhs.kind_name()
        ))),
    }
}

fn eval_call(
    name: &str,
    args: &[Expr],
    context: &Context,
    host: &dyn EvalHost,
) -> Result<Value, ExprError> {
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        values.push(eval(arg, context, host)?);
    }
    apply_function(name, values, host)
}

fn expect_args(name: &str, values: &[Value], expected: usize) -> Result<(), ExprError> {
    if values.len() != expected {
        return Err(ExprError::type_error(format!(
            "{name} expects {expected} argument(s), got {}",
            values.len()
        )));
    }
    Ok(())
}

fn apply_function(name: &str, values: Vec<Value>, host: &dyn EvalHost) -> Result<Value, ExprError> {
    match name {
        "len" => {
            expect_args("len", &values, 1)?;
            match &values[0] {
                Value::Str(text) => Ok(Value::Int(text.chars().count() as i64)),
                Value::List(items) => Ok(Value::Int(items.len() as i64)),
                other => Err(ExprError::type_error(format!(
                    "len requires string or list, got {}",
                    other.kind_name()
                ))),
            }
        }
        "contains" => {
            expect_args("contains", &values, 2)?;
            match (&values[0], &values[1]) {
                (Value::List(items), needle) => {
                    for item in items {
                        if values_equal(item, needle)? {
                            return Ok(Value::Bool(true));
                        }
                    }
                    Ok(Value::Bool(false))
                }
                (Value::Str(haystack), Value::Str(needle)) => {
                    Ok(Value::Bool(haystack.contains(needle.as_str())))
                }
                _ => Err(ExprError::type_error(
                    "contains requires (list, any) or (string, string)",
                )),
            }
        }
        "file_exists" => {
            expect_args("file_exists", &values, 1)?;
            let path = values[0]
                .as_str()
                .ok_or_else(|| ExprError::type_error("file_exists requires a string path"))?;
            host.file_exists(path).map(Value::Bool)
        }
        "dir_exists" => {
            expect_args("dir_exists", &values, 1)?;
            let path = values[0]
                .as_str()
                .ok_or_else(|| ExprError::type_error("dir_exists requires a string path"))?;
            host.dir_exists(path).map(Value::Bool)
        }
        "version_compare" => {
            expect_args("version_compare", &values, 2)?;
            let left = values[0].as_str().ok_or_else(|| {
                ExprError::type_error("version_compare requires string arguments")
            })?;
            let right = values[1].as_str().ok_or_else(|| {
                ExprError::type_error("version_compare requires string arguments")
            })?;
            let left_version =
                Version::parse(left).map_err(|error| ExprError::runtime(error.to_string()))?;
            let right_version =
                Version::parse(right).map_err(|error| ExprError::runtime(error.to_string()))?;
            Ok(Value::Int(match left_version.cmp(&right_version) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }))
        }
        "env" => {
            expect_args("env", &values, 1)?;
            let key = values[0]
                .as_str()
                .ok_or_else(|| ExprError::type_error("env requires a string name"))?;
            match std::env::var(key) {
                Ok(value) => Ok(Value::Str(value)),
                Err(_) => Ok(Value::Null),
            }
        }
        "trim" | "lower" | "upper" => {
            expect_args(name, &values, 1)?;
            let text = values[0]
                .as_str()
                .ok_or_else(|| ExprError::type_error(format!("{name} requires a string")))?;
            let result = match name {
                "trim" => text.trim().to_string(),
                "lower" => text.to_lowercase(),
                _ => text.to_uppercase(),
            };
            Ok(Value::Str(result))
        }
        other => Err(ExprError::runtime(format!("unknown function '{other}'"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_str(source: &str) -> Result<Value, ExprError> {
        let expr = crate::parse(source)
            .map_err(|error| ExprError::runtime(format!("parse failed in test: {error}")))?;
        eval(&expr, &Context::new(), &NoHost)
    }

    fn eval_with(source: &str, context: &Context) -> Result<Value, ExprError> {
        let expr = crate::parse(source).unwrap();
        eval(&expr, context, &NoHost)
    }

    #[test]
    fn evaluates_arithmetic_with_precedence() {
        assert_eq!(eval_str("1 + 2 * 3").unwrap(), Value::Int(7));
        assert_eq!(eval_str("(1 + 2) * 3").unwrap(), Value::Int(9));
        assert_eq!(eval_str("10 % 3").unwrap(), Value::Int(1));
        assert_eq!(eval_str("-5 + 2").unwrap(), Value::Int(-3));
    }

    #[test]
    fn evaluates_logic_with_short_circuit() {
        assert_eq!(
            eval_str("true && false || true").unwrap(),
            Value::Bool(true)
        );
        assert_eq!(eval_str("false && 1 / 0 == 0").unwrap(), Value::Bool(false));
        assert_eq!(eval_str("true || 1 / 0 == 0").unwrap(), Value::Bool(true));
    }

    #[test]
    fn null_aware_equality() {
        assert_eq!(eval_str("null == null").unwrap(), Value::Bool(true));
        assert_eq!(eval_str("null != null").unwrap(), Value::Bool(false));
        assert_eq!(eval_str("\"abc\" != null").unwrap(), Value::Bool(true));
        assert_eq!(eval_str("null == \"abc\"").unwrap(), Value::Bool(false));
    }

    #[test]
    fn cross_kind_equality_is_type_error() {
        assert!(eval_str("1 == \"1\"").is_err());
        assert!(eval_str("true == 1").is_err());
    }

    #[test]
    fn string_and_list_concatenation() {
        assert_eq!(
            eval_str("\"a\" + \"b\"").unwrap(),
            Value::Str("ab".to_string())
        );
    }

    #[test]
    fn relational_operators_reject_non_ints() {
        assert!(eval_str("\"a\" < \"b\"").is_err());
        assert!(eval_str("true > false").is_err());
    }

    #[test]
    fn division_and_remainder_by_zero_error() {
        assert!(eval_str("1 / 0").is_err());
        assert!(eval_str("1 % 0").is_err());
    }

    #[test]
    fn resolves_context_variables_and_indexing() {
        let mut context = Context::new();
        context.set("old_version", Value::Str("1.2.3".to_string()));
        context.set(
            "selected_components",
            Value::List(vec![
                Value::Str("core".to_string()),
                Value::Str("cli".to_string()),
            ]),
        );
        assert_eq!(
            eval_with("${old_version} != null", &context).unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            eval_with("${selected_components[1]}", &context).unwrap(),
            Value::Str("cli".to_string())
        );
        assert_eq!(
            eval_with("contains(${selected_components}, \"cli\")", &context).unwrap(),
            Value::Bool(true)
        );
    }

    #[test]
    fn unknown_variable_and_bad_index_error() {
        let context = Context::new();
        assert!(eval_with("${missing}", &context).is_err());
        let mut with_list = Context::new();
        with_list.set("items", Value::List(vec![Value::Int(1)]));
        assert!(eval_with("${items[5]}", &with_list).is_err());
    }

    #[test]
    fn builtin_functions() {
        assert_eq!(eval_str("len(\"hello\")").unwrap(), Value::Int(5));
        assert_eq!(eval_str("len(\"中文\")").unwrap(), Value::Int(2));
        assert_eq!(eval_str("trim(\"  x  \")").unwrap(), Value::Str("x".into()));
        assert_eq!(
            eval_str("lower(\"AbC\")").unwrap(),
            Value::Str("abc".into())
        );
        assert_eq!(
            eval_str("version_compare(\"1.2.10\", \"1.2.9\")").unwrap(),
            Value::Int(1)
        );
        assert_eq!(
            eval_str("version_compare(\"1.0\", \"1.0.0.0\")").unwrap(),
            Value::Int(0)
        );
        assert!(matches!(
            eval_str("env(\"RSIS_DEFINITELY_UNSET_VAR_42\")").unwrap(),
            Value::Null
        ));
    }

    #[test]
    fn filesystem_functions_require_host() {
        assert!(eval_str("file_exists(\"C:\\\\nope\")").is_err());
    }

    #[test]
    fn unknown_function_is_error() {
        assert!(eval_str("bogus(1)").is_err());
    }

    #[test]
    fn function_arity_is_checked() {
        assert!(eval_str("len()").is_err());
        assert!(eval_str("contains(\"a\")").is_err());
    }
}
