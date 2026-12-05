use std::collections::BTreeSet;

use rsis_workflow::{Expr, Value};

use crate::vars::builtin_functions;

pub fn validate_expression(source: &str, known: &BTreeSet<String>) -> Result<(), String> {
    let expression =
        rsis_workflow::parse(source).map_err(|error| format!("invalid expression ({error})"))?;
    let mut variables = Vec::new();
    expression.collect_variables(&mut variables);
    for variable in variables {
        if !known.contains(&variable) {
            return Err(format!("unknown variable '${{{variable}}}'"));
        }
    }
    let mut calls = Vec::new();
    expression.collect_calls(&mut calls);
    for call in calls {
        if !builtin_functions().contains(&call.as_str()) {
            return Err(format!("unknown function '{call}'"));
        }
    }
    infer_kind(&expression, known)?;
    Ok(())
}

fn infer_kind(expression: &Expr, known: &BTreeSet<String>) -> Result<Value, String> {
    let unknown = || Value::Null;
    let _ = unknown;
    let variable_kind = |name: &str| -> Option<Value> {
        if name.starts_with("task.") || name.starts_with("component.") {
            Some(Value::Bool(false))
        } else if name == "old_version"
            || name == "version"
            || name == "install_dir"
            || name == "package_name"
            || name == "package_id"
        {
            Some(Value::Str(String::new()))
        } else if name == "selected_components" || name == "selected_tasks" {
            Some(Value::List(Vec::new()))
        } else if name == "mode" || name == "install_scope" {
            Some(Value::Str(String::new()))
        } else {
            let _ = known;
            None
        }
    };
    match expression {
        Expr::Literal(value) => Ok(value.clone()),
        Expr::Variable(segments) => {
            let name = expression
                .variable_name()
                .ok_or_else(|| "malformed variable reference".to_string())?;
            let _ = segments;
            Ok(variable_kind(&name).unwrap_or(Value::Null))
        }
        Expr::Unary(op, operand) => {
            let kind = infer_kind(operand, known)?;
            match op {
                rsis_workflow::UnaryOp::Not => match kind {
                    Value::Bool(_) | Value::Null => Ok(Value::Bool(false)),
                    other => Err(format!(
                        "operator '!' requires bool, got {}",
                        other.kind_name()
                    )),
                },
                rsis_workflow::UnaryOp::Neg => match kind {
                    Value::Int(_) | Value::Null => Ok(Value::Int(0)),
                    other => Err(format!("unary '-' requires int, got {}", other.kind_name())),
                },
            }
        }
        Expr::Binary(op, lhs, rhs) => {
            let left = infer_kind(lhs, known)?;
            let right = infer_kind(rhs, known)?;
            use rsis_workflow::BinaryOp::*;
            match op {
                And | Or => {
                    for (side, kind) in [("left", left), ("right", right)] {
                        match kind {
                            Value::Bool(_) | Value::Null => {}
                            other => {
                                return Err(format!(
                                    "{side} operand of logical operator must be bool, got {}",
                                    other.kind_name()
                                ));
                            }
                        }
                    }
                    Ok(Value::Bool(false))
                }
                Eq | Ne => Ok(Value::Bool(false)),
                Lt | Le | Gt | Ge => {
                    for (side, kind) in [("left", left), ("right", right)] {
                        match kind {
                            Value::Int(_) | Value::Null => {}
                            other => {
                                return Err(format!(
                                    "{side} operand of relational operator must be int, got {}",
                                    other.kind_name()
                                ));
                            }
                        }
                    }
                    Ok(Value::Bool(false))
                }
                Add => {
                    match (&left, &right) {
                        (Value::Int(_), Value::Int(_))
                        | (Value::Str(_), Value::Str(_))
                        | (Value::List(_), Value::List(_))
                        | (Value::Null, _)
                        | (_, Value::Null) => Ok(Value::Null),
                        _ => Err("operator '+' requires int+int, string+string, or list+list"
                            .to_string()),
                    }
                }
                Sub | Mul | Div | Rem => {
                    for (side, kind) in [("left", left), ("right", right)] {
                        match kind {
                            Value::Int(_) | Value::Null => {}
                            other => {
                                return Err(format!(
                                    "{side} operand of arithmetic operator must be int, got {}",
                                    other.kind_name()
                                ));
                            }
                        }
                    }
                    Ok(Value::Int(0))
                }
            }
        }
        Expr::Call(name, args) => {
            for arg in args {
                infer_kind(arg, known)?;
            }
            let result = match name.as_str() {
                "len" => Value::Int(0),
                "contains" | "file_exists" | "dir_exists" => Value::Bool(false),
                "version_compare" => Value::Int(0),
                "env" | "trim" | "lower" | "upper" => Value::Str(String::new()),
                _ => Value::Null,
            };
            Ok(result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        set.insert("task.desktop".to_string());
        set.insert("component.core".to_string());
        set.insert("var.counter".to_string());
        set.insert("old_version".to_string());
        set.insert("selected_components".to_string());
        set
    }

    #[test]
    fn accepts_valid_expressions() {
        assert!(validate_expression("${task.desktop} && ${old_version} != null", &known()).is_ok());
        assert!(validate_expression("len(${var.counter}) > 0", &known()).is_ok());
        assert!(
            validate_expression("contains(${selected_components}, \"core\")", &known()).is_ok()
        );
    }

    #[test]
    fn rejects_unknown_variable() {
        let result = validate_expression("${task.missing} == true", &known());
        assert!(result.unwrap_err().contains("unknown variable"));
    }

    #[test]
    fn rejects_unknown_function() {
        let result = validate_expression("bogus(1)", &known());
        assert!(result.unwrap_err().contains("unknown function"));
    }

    #[test]
    fn rejects_parse_errors() {
        assert!(validate_expression("1 +", &known()).is_err());
        assert!(validate_expression("a b c", &known()).is_err());
    }

    #[test]
    fn rejects_static_type_mismatch() {
        assert!(validate_expression("\"a\" && true", &known()).is_err());
        assert!(validate_expression("${task.desktop} + 1", &known()).is_err());
    }
}
