//! Generate Luau types from Tealr metadata without loading or running Lua.
//!
//! Enable `mlua_luau` to preserve `Option<T>` as `T?`. When exposing
//! `mlua::AnyUserData`, include this opaque type once in your definitions:
//!
//! ```luau
//! declare extern type userdata with
//! end
//! ```

use std::collections::BTreeMap;

use crate::{FunctionRepresentation, KindOfType, TealMultiValue, Type, TypeGenerator, TypeWalker};

/// A field ignored during deserialization still occupies a slot in the Lua table.
impl crate::ToTypename for serde::de::IgnoredAny {
    fn to_typename() -> Type {
        Type::new_single("unknown", KindOfType::Builtin)
    }
}

/// Used by LuauRecord. A defaulted Option field remains nullable just once.
#[doc(hidden)]
pub fn field<T: crate::ToTypename>(name: &'static str, optional: bool) -> crate::Field {
    let mut field = crate::Field::new::<T>(name);
    if optional {
        let nil = Type::new_single("nil", KindOfType::Builtin);
        if !matches!(&field.ty, Type::Or(types) if types.contains(&nil)) {
            field.ty = Type::Or(vec![field.ty, nil]);
        }
    }
    field
}

/// Render the signature of a Rust binding, including multi-value arguments and results.
/// With `mlua_luau`, owned input collections can be read-only. Returned tables
/// and table handles that a callback may write to retain their declared access.
///
/// ```
/// use tealr::luau::render_function;
/// assert_eq!(render_function::<(u32, String), bool>().unwrap(), "(number, string) -> boolean");
/// ```
pub fn render_function<A: TealMultiValue, R: TealMultiValue>() -> Result<String, String> {
    render_type(&Type::Function(FunctionRepresentation {
        params: A::get_input_params(),
        returns: R::get_types(),
    }))
}

/// Render one Luau type expression. Tuple and variadic packs belong in function signatures.
pub fn render_type(ty: &Type) -> Result<String, String> {
    render(ty, &[])
}

pub(crate) fn identifier(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || name.as_bytes()[0].is_ascii_digit()
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || matches!(
            name,
            "and"
                | "break"
                | "do"
                | "else"
                | "elseif"
                | "end"
                | "false"
                | "for"
                | "function"
                | "if"
                | "in"
                | "local"
                | "nil"
                | "not"
                | "or"
                | "repeat"
                | "return"
                | "then"
                | "true"
                | "until"
                | "while"
        )
    {
        return Err(format!("invalid Luau identifier {name:?}"));
    }
    Ok(name)
}

fn render(ty: &Type, bound: &[&str]) -> Result<String, String> {
    render_value(ty, bound, "")
}

fn render_value(ty: &Type, bound: &[&str], access: &str) -> Result<String, String> {
    let nested = |item: &Type| render_value(item, bound, access);
    // Frozen records propagate access to every indexer. A collection copied
    // into Rust may itself hold mutable table handles, so only qualify it.
    let indexer = access;
    #[cfg(feature = "mlua_luau")]
    let (ty, indexer) = match ty {
        Type::ReadOnly(inner) if matches!(inner.as_ref(), Type::Array(_) | Type::Map(_)) => {
            (inner.as_ref(), "read ")
        }
        _ => (ty, indexer),
    };
    match ty {
        Type::Single(single) => {
            let raw = single.name.0.as_ref();
            let name = match (single.kind.is_builtin(), raw) {
                (true, "integer") => "number",
                (true, "nil" | "true" | "false") => raw,
                _ => identifier(raw)?,
            };
            if single.generics.is_empty() {
                Ok(name.to_owned())
            } else {
                let args = single
                    .generics
                    .iter()
                    .map(nested)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("{name}<{}>", args.join(", ")))
            }
        }
        Type::Array(inner) => Ok(format!("{{{indexer}{}}}", nested(inner)?)),
        Type::Map(map) => Ok(format!(
            "{{{indexer}[{}]: {}}}",
            nested(&map.key)?,
            nested(&map.value)?
        )),
        Type::Or(types) => {
            let mut members = Vec::new();
            for member in types {
                let value = nested(member)?;
                let value = match member {
                    Type::Function(_) | Type::Or(_) => format!("({value})"),
                    _ => value,
                };
                if !members.contains(&value) {
                    members.push(value);
                }
            }
            match members.as_slice() {
                [] => Err("empty type union".into()),
                [a, b] if b == "nil" => Ok(format!("{a}?")),
                [a, b] if a == "nil" => Ok(format!("{b}?")),
                _ => Ok(members.join(" | ")),
            }
        }
        Type::Function(function) => {
            // Callback signatures can refer to the enclosing function's type variables.
            let mut scope = bound.to_vec();
            for name in crate::get_generics(ty) {
                let name = identifier(&name.0)?;
                if !bound.contains(&name) {
                    scope.push(name);
                }
            }
            let generics = &mut scope[bound.len()..];
            generics.sort_unstable();
            let prefix = if generics.is_empty() {
                String::new()
            } else {
                format!("<{}>", generics.join(", "))
            };
            let mut params = Vec::new();
            for (index, param) in function.params.iter().enumerate() {
                let name = param.param_name.as_ref().map(|name| name.0.as_ref());
                pack(
                    &mut params,
                    &param.ty,
                    name,
                    index + 1 == function.params.len(),
                    &scope,
                )?;
            }
            let mut results = Vec::new();
            for (index, result) in function.returns.iter().enumerate() {
                pack(
                    &mut results,
                    result,
                    None,
                    index + 1 == function.returns.len(),
                    &scope,
                )?;
            }
            let result = if results.len() == 1 {
                results.pop().unwrap()
            } else {
                format!("({})", results.join(", "))
            };
            Ok(format!("{prefix}({}) -> {result}", params.join(", ")))
        }
        #[cfg(feature = "mlua_luau")]
        Type::ReadOnly(_) => Err("read-only indexer requires a collection".into()),
        Type::Variadic(_) | Type::Tuple(_) => Err("unexpected pack in a value type".into()),
    }
}

fn pack(
    out: &mut Vec<String>,
    ty: &Type,
    name: Option<&str>,
    last: bool,
    bound: &[&str],
) -> Result<(), String> {
    if let Type::Tuple(items) = ty {
        for (index, item) in items.iter().enumerate() {
            pack(out, item, None, last && index + 1 == items.len(), bound)?;
        }
    } else if matches!(ty, Type::Variadic(_)) || name == Some("...") {
        if !last {
            return Err("variadic pack must be last".into());
        }
        let item = if let Type::Variadic(inner) = ty {
            inner.as_ref()
        } else {
            ty
        };
        out.push(format!("...{}", render(item, bound)?));
    } else {
        let value = render(ty, bound)?;
        out.push(match name {
            Some(name) => format!("{}: {value}", identifier(name)?),
            None => value,
        });
    }
    Ok(())
}

fn literal(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::from("\"");
    for &byte in bytes {
        match byte {
            b'"' => result.push_str("\\\""),
            b'\\' => result.push_str("\\\\"),
            b' '..=b'~' => result.push(byte.into()),
            _ => write!(result, "\\x{byte:02x}").unwrap(),
        }
    }
    result.push('"');
    result
}

/// Render a field name in Luau table type syntax. Ordinary identifiers
/// stay bare. Reserved words and other keys use a bracketed string literal,
/// for example `["cast-spin"]`. Append the field's colon and type separately.
pub fn render_property(name: &[u8]) -> String {
    match std::str::from_utf8(name).ok().and_then(|s| identifier(s).ok()) {
        Some(name) => name.to_owned(),
        None => format!("[{}]", literal(name)),
    }
}

/// Generate a definition file for Luau's analyzer. Records expose their structural
/// public API. Teal macros and metatable operators are not ordinary properties.
pub fn render_declarations(walker: &TypeWalker) -> Result<String, String> {
    declarations(walker, "", "")
}

/// Declare records borrowed from a catalog. A consumer can supply a richer
/// record without granting the reader permission to replace any field.
pub fn render_readonly_declarations(walker: &TypeWalker) -> Result<String, String> {
    declarations(walker, "read ", "")
}

/// Declare deeply frozen data. Mark fields and every nested array and map
/// indexer read-only. Register referenced records on the same walker so they
/// receive the same treatment. Callbacks retain their own calling conventions.
pub fn render_frozen_declarations(walker: &TypeWalker) -> Result<String, String> {
    declarations(walker, "read ", "read ")
}

fn declarations(walker: &TypeWalker, access: &str, indexer: &str) -> Result<String, String> {
    use std::fmt::Write;
    let mut out = String::new();
    for definition in &walker.given_types {
        let name = definition.type_name();
        let Some(alias) = name.single().filter(|s| s.kind == KindOfType::External) else {
            return Err(format!("expected a named type definition, got {name:?}"));
        };
        let mut bound = Vec::new();
        for arg in &alias.generics {
            let Some(param) = arg
                .single()
                .filter(|s| s.kind.is_generic() && s.generics.is_empty())
            else {
                return Err(format!("expected a type parameter, got {arg:?}"));
            };
            bound.push(param.name.0.as_ref());
        }
        write!(out, "export type {} = ", render_type(name)?).unwrap();
        match definition {
            TypeGenerator::Enum(en) => {
                if en.variants.is_empty() {
                    return Err(format!("empty enum {}", en.name));
                }
                let values: Vec<_> = en.variants.iter().map(|name| literal(name)).collect();
                writeln!(out, "{}", values.join(" | ")).unwrap();
            }
            TypeGenerator::Record(record) => {
                #[cfg(feature = "mlua_luau")]
                if record.luau_deny_unknown_fields
                    && record
                        .implements
                        .iter()
                        .any(|base| matches!(base, Type::Map(_) | Type::Array(_) | Type::ReadOnly(_)))
                {
                    return Err(format!(
                        "{} denies unknown fields but has an indexer",
                        alias.name.0
                    ));
                }
                // Luau checks sparse literals against one table with both
                // named fields and a read indexer. A map intersection can
                // instead require the literal to supply an indexer itself.
                let map: Option<&crate::MapRepresentation> = match record.implements.as_slice() {
                    #[cfg(feature = "mlua_luau")]
                    [Type::ReadOnly(base)] => match base.as_ref() {
                        Type::Map(map) => Some(map),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(map) = map {
                    writeln!(
                        out,
                        "{{\n    read [{}]: {},",
                        render_value(&map.key, &bound, indexer)?,
                        render_value(&map.value, &bound, indexer)?
                    )
                    .unwrap();
                } else {
                    for base in &record.implements {
                        write!(out, "{} & ", render_type(base)?).unwrap();
                    }
                    out.push_str("{\n");
                }
                #[cfg(feature = "mlua_luau")]
                if record.luau_deny_unknown_fields {
                    writeln!(out, "    {access}[never]: never,").unwrap();
                }
                let mut fields = BTreeMap::new();
                for field in record.fields.iter().chain(&record.static_fields) {
                    let key = render_property(&field.name);
                    let value = render_value(&field.ty, &bound, indexer)?;
                    if let Some(old) = fields.insert(key.clone(), value.clone()) {
                        if old != value {
                            return Err(format!("conflicting types for property {key}"));
                        }
                    }
                }
                for method in record.all_functions().filter(|f| !f.is_meta_method) {
                    let key = render_property(&method.name);
                    let value = render(&method.into_type(), &bound)?;
                    if fields.insert(key.clone(), value).is_some() {
                        return Err(format!("duplicate method {key}"));
                    }
                }
                for (key, value) in fields {
                    writeln!(out, "    {access}{key}: {value},").unwrap();
                }
                out.push_str("}\n");
            }
        }
    }
    for global in &walker.global_instances_off {
        writeln!(
            out,
            "declare {}: {}",
            identifier(&global.name)?,
            render_type(&global.ty)?
        )
        .unwrap();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EnumGenerator, ExportedFunction, Field, FunctionParam, GlobalInstance, RecordGenerator, ToTypename,
    };

    struct Actor;

    impl ToTypename for Actor {
        fn to_typename() -> Type {
            Type::new_single("Actor", KindOfType::External)
        }
    }

    #[test]
    fn signatures_use_luau_numbers_and_packs() {
        assert_eq!(render_function::<(), ()>().unwrap(), "() -> ()");
        assert_eq!(
            render_function::<(u32, Vec<Actor>), (bool, BTreeMap<String, f32>)>().unwrap(),
            if cfg!(feature = "mlua_luau") {
                "(number, {read Actor}) -> (boolean, {[string]: number})"
            } else {
                "(number, {Actor}) -> (boolean, {[string]: number})"
            }
        );
        let t = Type::new_single("T", KindOfType::Generic);
        let callback = Type::Function(FunctionRepresentation {
            params: vec![FunctionParam {
                param_name: Some("item".into()),
                ty: t.clone(),
            }],
            returns: vec![t],
        });
        let optional = Type::Or(vec![callback, Type::new_single("nil", KindOfType::Builtin)]);
        assert_eq!(render_type(&optional).unwrap(), "(<T>(item: T) -> T)?");
    }

    #[cfg(feature = "mlua_luau")]
    #[test]
    fn real_mlua_types_retain_option_and_varargs() {
        use crate::mlu::TypedFunction;

        type Query = TypedFunction<Option<u32>, (bool, String)>;
        type Resolve = TypedFunction<(), f32>;
        assert_eq!(
            render_function::<(Query, u32, mlua::Variadic<String>), Option<Resolve>>().unwrap(),
            "((number?) -> (boolean, string), number, ...string) -> (() -> number)?"
        );
        assert_eq!(
            render_function::<mlua::AnyUserData, mlua::Buffer>().unwrap(),
            "(userdata) -> buffer"
        );
        assert_eq!(
            render_function::<(Option<u64>, mlua::Variadic<bool>), mlua::Variadic<String>>().unwrap(),
            "(number?, ...boolean) -> ...string"
        );
        assert_eq!(
            render_type(&mlua::Function::to_typename()).unwrap(),
            "(...any) -> ...any"
        );
        assert!(render_function::<(mlua::Variadic<i32>, String), ()>().is_err());
    }

    #[test]
    fn generic_methods_share_the_record_parameter() {
        let t = Type::new_single("T", KindOfType::Generic);
        let mut record = RecordGenerator::new::<Actor>(false);
        record.ty = Type::new_single_with_generics("Cell", KindOfType::External, vec![t.clone()]);
        let mut method = ExportedFunction::new::<(), (), _>("get", false, Some(record.ty.clone()));
        assert_eq!(
            render_type(&method.into_type()).unwrap(),
            "<T>(self: Cell<T>) -> ()"
        );
        method.returns.push(t);
        record.methods.push(method);
        let mut walker = TypeWalker::new();
        walker.given_types.push(record.into());
        assert_eq!(
            render_declarations(&walker).unwrap(),
            "export type Cell<T> = {\n    get: (self: Cell<T>) -> T,\n}\n"
        );
    }

    #[cfg(feature = "mlua_luau")]
    #[test]
    fn walker_json_preserves_read_access_and_teal_spelling() {
        type Groups = BTreeMap<String, Vec<u32>>;
        let mut walker = TypeWalker::new();
        walker.global_instances_off.push(GlobalInstance {
            name: "count".into(),
            ty: ExportedFunction::new::<Groups, u32, _>("count", false, None).into_type(),
            doc: String::new(),
        });
        let json = walker.to_json().unwrap();
        assert!(json.contains(r#""ReadOnly""#));
        let restored: TypeWalker = serde_json::from_str(&json).unwrap();
        let Type::Function(count) = &restored.global_instances_off[0].ty else {
            panic!("expected count to remain a function");
        };
        let input = &count.params[0].ty;
        assert_eq!(render_type(input).unwrap(), "{read [string]: {read number}}");
        assert_eq!(
            crate::type_to_string(input, false),
            crate::type_to_string(&Groups::to_typename(), false)
        );
    }

    #[cfg(feature = "mlua_luau")]
    #[test]
    fn single_read_map_shares_the_record_with_named_fields() {
        let mut walker = TypeWalker::new();
        let mut actor = RecordGenerator::new::<Actor>(false);
        actor.fields.push(Field::new::<u32>("id"));
        let map = BTreeMap::<u32, Option<Vec<bool>>>::to_typename();
        actor.implements.push(Type::ReadOnly(Box::new(map)));
        walker.given_types.push(actor.into());
        assert_eq!(
            render_declarations(&walker).unwrap(),
            "export type Actor = {\n    read [number]: {boolean}?,\n    id: number,\n}\n"
        );
        assert_eq!(
            render_frozen_declarations(&walker).unwrap(),
            "export type Actor = {\n    read [number]: {read boolean}?,\n    read id: number,\n}\n"
        );
    }

    #[test]
    fn other_record_bases_keep_their_intersections() {
        let render = |bases| {
            let mut walker = TypeWalker::new();
            let mut actor = RecordGenerator::new::<Actor>(false);
            actor.implements = bases;
            actor.fields.push(Field::new::<u32>("id"));
            walker.given_types.push(actor.into());
            render_declarations(&walker).unwrap()
        };
        let base = Type::new_single("Entity", KindOfType::External);
        let map = BTreeMap::<u32, bool>::to_typename();
        assert_eq!(
            render(vec![base.clone()]),
            "export type Actor = Entity & {\n    id: number,\n}\n"
        );
        assert_eq!(
            render(vec![map.clone()]),
            "export type Actor = {[number]: boolean} & {\n    id: number,\n}\n"
        );
        #[cfg(feature = "mlua_luau")]
        assert_eq!(
            render(vec![base, Type::ReadOnly(Box::new(map))]),
            "export type Actor = Entity & {read [number]: boolean} & {\n    id: number,\n}\n"
        );
    }

    #[test]
    fn table_property_syntax_preserves_serialized_names() {
        assert_eq!(render_property(b"castSpin"), "castSpin");
        assert_eq!(render_property(b"end"), r#"["end"]"#);
        assert_eq!(render_property(b"cast-spin"), r#"["cast-spin"]"#);
        assert_eq!(render_property(b"a\"b\\c"), r#"["a\"b\\c"]"#);
        assert_eq!(render_property(b"\n\xff"), r#"["\x0a\xff"]"#);
    }

    #[test]
    fn walker_exports_records_enums_and_globals() {
        let mut walker = TypeWalker::new();
        let mut actor = RecordGenerator::new::<Actor>(false);
        actor.fields.push(Field::new::<u32>("end"));
        actor.methods.push(ExportedFunction::new::<u32, bool, _>(
            "hit",
            false,
            Some(Actor::to_typename()),
        ));
        walker.given_types.push(actor.into());
        walker.given_types.push(
            EnumGenerator {
                ty: Type::new_single("Action", KindOfType::External),
                name: "Action".into(),
                variants: vec![b"run".to_vec().into(), b"a\"b".to_vec().into()],
                type_doc: String::new(),
            }
            .into(),
        );
        walker.global_instances_off.push(GlobalInstance {
            name: "player".into(),
            ty: Actor::to_typename(),
            doc: String::new(),
        });
        assert_eq!(
            render_declarations(&walker).unwrap(),
            concat!(
                "export type Actor = {\n",
                "    [\"end\"]: number,\n",
                "    hit: (self: Actor, number) -> boolean,\n",
                "}\n",
                "export type Action = \"run\" | \"a\\\"b\"\n",
                "declare player: Actor\n"
            )
        );
    }

    #[test]
    fn reject_invalid_metadata() {
        assert!(render_type(&Type::new_single("X\nexport type A", KindOfType::External)).is_err());
        assert!(render_type(&Type::Or(vec![])).is_err());
        assert!(render_type(&Type::Tuple(vec![u32::to_typename()])).is_err());
    }
}
