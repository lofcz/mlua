#![cfg(feature = "mlua_luau")]

use std::mem::size_of;

use mlua::{AnyUserData, Buffer, Function, Lua, MultiValue, Value, Vector};
use tealr::{bindings::Bindings, mlu::TypedFunction, KindOfType, ToTypename, Type};

#[test]
fn shaped_userdata_uses_the_same_opaque_handle() -> mlua::Result<()> {
    use tealr::bindings::TypedValue;

    struct Scratch(Vec<u32>);
    tealr::declare_userdata!(Scratch, "Scratch");
    type Handle = TypedValue<AnyUserData, Scratch>;
    assert_eq!(size_of::<Handle>(), size_of::<AnyUserData>());
    let lua = Lua::new();
    let bindings = Bindings::new(&lua);
    let append = bindings.create_function(|_, (handle, n): (Handle, u32)| {
        handle.borrow_mut::<Scratch>()?.0.push(n);
        Ok(handle)
    })?;
    assert_eq!(
        bindings.signature(&append).unwrap(),
        "(Scratch, number) -> Scratch"
    );
    let data = lua.create_any_userdata(Scratch(Vec::new()))?;
    let result: Handle = append.call((data.clone(), 42))?;
    assert_eq!(result.borrow::<Scratch>()?.0, [42]);
    assert_eq!(result.into_inner(), data);
    Ok(())
}

#[test]
fn shaped_tables_keep_identity_and_follow_mlua_conversions() -> mlua::Result<()> {
    use tealr::bindings::TypedTable;

    struct Settings;
    impl ToTypename for Settings {
        fn to_typename() -> Type {
            Type::new_single("Settings", KindOfType::External)
        }
    }
    type Config = TypedTable<Settings>;
    type Samples = TypedTable<Vec<f64>>;
    assert_eq!(size_of::<Config>(), size_of::<mlua::Table>());
    let lua = Lua::new();
    let bindings = Bindings::new(&lua);
    let update = bindings.create_function(|_, (config, samples): (Config, Option<Samples>)| {
        if let Some(samples) = samples {
            config.raw_set("value", samples.raw_get::<f64>(1)?)?;
        }
        Ok(config)
    })?;
    assert_eq!(
        bindings.signature(&update).unwrap(),
        "(Settings, {number}?) -> Settings"
    );
    lua.globals().set("update", update)?;
    lua.load(
        r#"
        local t = {}
        assert(rawequal(t, update(t, {42})) and t.value == 42)
        assert(rawequal(t, update(t)))
        assert(not pcall(update, 42))
        assert(not pcall(update, t, false))
    "#,
    )
    .exec()
}

#[test]
fn arrays_and_optional_callbacks_match_luau_values() -> mlua::Result<()> {
    type Args = (Vec<Vector>, Vec<f64>, u8, bool, Option<Function>);
    let lua = Lua::new();
    let bindings = Bindings::new(&lua);
    let query = bindings.create_function(|_, (points, offsets, index, enabled, callback): Args| {
        let value = f64::from(points[0].x()) + offsets[usize::from(index)];
        let seen = callback.map(|f| f.call::<bool>((enabled, value))).transpose()?;
        Ok((value, seen))
    })?;
    assert_eq!(
        bindings.signature(&query).unwrap(),
        "({read vector}, {read number}, number, boolean, ((...any) -> ...any)?) -> (number, boolean?)"
    );
    lua.globals().set("query", query)?;
    lua.load(
        r#"
        local points = {vector.create(2, 0, 0)}
        local value, seen = query(points, {4, 8}, 1, true)
        assert(value == 10 and seen == nil)
        local _, result = query(points, {4}, 0, false, function(on, x) return on or x ~= 6 end)
        assert(result == false)
        assert(not pcall(query, points, {4}, 0.5, true))
        assert(not pcall(query, points, {4}, 256, true))
    "#,
    )
    .exec()
}

#[test]
fn custom_hashers_and_borrowed_variadics_keep_their_types() -> mlua::Result<()> {
    use std::collections::{BTreeMap, HashMap};
    use std::hash::{BuildHasherDefault, DefaultHasher};

    struct Item(u32);
    impl mlua::UserData for Item {}
    tealr::declare_userdata!(Item, "Item");

    type Flags = HashMap<String, bool, BuildHasherDefault<DefaultHasher>>;
    type Items = mlua::Variadic<mlua::UserDataRef<Item>>;
    let lua = Lua::new();
    let bindings = Bindings::new(&lua);
    let collect = bindings.create_function(|_, (flags, items): (Flags, Items)| {
        let mut totals = BTreeMap::new();
        if flags.get("sum") == Some(&true) {
            totals.insert("sum", items.iter().map(|item| item.0).sum::<u32>());
        }
        Ok(totals)
    })?;
    assert_eq!(
        bindings.signature(&collect).unwrap(),
        "({read [string]: boolean}, ...Item) -> {[string]: number}"
    );
    lua.globals().set("collectItems", collect)?;
    lua.globals().set("item", Item(4))?;
    lua.load("assert(collectItems({sum=true}, item, item).sum == 8)")
        .exec()
}

#[test]
fn nested_callback_parameters_are_not_arguments_to_the_host() {
    type Callback = TypedFunction<mlua::Variadic<Vec<u32>>, Vec<u32>>;
    type Args = (Vec<Callback>, mlua::Variadic<Vec<u32>>);
    assert_eq!(
        tealr::luau::render_function::<Args, Callback>().unwrap(),
        "({read (...{number}) -> {number}}, ...{read number}) -> (...{number}) -> {number}"
    );
}

#[test]
fn named_parameter_metadata_preserves_read_access() -> mlua::Result<()> {
    tealr::mlua_create_named_parameters!(
        Search with
        samples: Vec<u32>,
        index: usize,
    );
    let lua = Lua::new();
    let bindings = Bindings::new(&lua);
    let search = bindings.create_function(|_, args: Search| Ok(args.samples[args.index]))?;
    assert_eq!(
        bindings.signature(&search).unwrap(),
        "(samples: {read number}, index: number) -> number"
    );
    lua.globals().set("search", search)?;
    lua.load("assert(search(table.freeze({4, 8}), 1) == 8)").exec()
}

#[test]
fn copying_collections_does_not_freeze_borrowed_handles_or_results() -> mlua::Result<()> {
    use std::collections::BTreeMap;
    use tealr::bindings::TypedTable;

    type Inputs = BTreeMap<String, [u32; 2]>;
    type Rows = Vec<TypedTable<Vec<f64>>>;
    type Args = (Option<Inputs>, Rows, mlua::Variadic<Vec<u32>>);
    let lua = Lua::new();
    let bindings = Bindings::new(&lua);
    let query = bindings.create_function(|_, (points, rows, extra): Args| {
        rows[0].raw_set(1, extra[0][0])?;
        Ok(points)
    })?;
    assert_eq!(
        bindings.signature(&query).unwrap(),
        "({read [string]: {read number}}?, {read {number}}, ...{read number}) -> {[string]: {number}}?"
    );
    lua.globals().set("query", query)?;
    lua.load(
        r#"
        local row = {0}
        local p = table.freeze({xy = table.freeze({3, 5})})
        local result = query(p, table.freeze({row}), table.freeze({8}))
        result.xy[1] = 9
        assert(row[1] == 8 and p.xy[1] == 3 and result.xy[1] == 9)
    "#,
    )
    .exec()
}

#[test]
fn callback_uses_original_luau_function_and_preserves_nil() -> mlua::Result<()> {
    type Callback = TypedFunction<(Buffer, Option<u8>), (u8, Option<u8>)>;
    assert_eq!(size_of::<Callback>(), size_of::<Function>());
    let lua = Lua::new();
    let raw: Function = lua
        .load("return function(b: buffer, x: number?) return buffer.readu8(b, 0), x end")
        .eval()?;
    let callback: Callback = lua.unpack(Value::Function(raw.clone()))?;
    let buffer = lua.create_buffer([17])?;
    assert_eq!(callback.call((buffer.clone(), None))?, (17, None));
    assert_eq!(callback.call((buffer, Some(8)))?, (17, Some(8)));
    assert_eq!(Function::from(callback), raw);

    let Type::Function(signature) = Callback::to_typename() else {
        panic!("missing callback metadata")
    };
    let optional = Type::Or(vec![
        u8::to_typename(),
        Type::new_single("nil", KindOfType::Builtin),
    ]);
    assert_eq!(signature.params[1].ty, optional);
    assert_eq!(signature.returns[1], optional);
    Ok(())
}

#[test]
fn native_types_and_untyped_packs() {
    for (ty, name) in [
        (Buffer::to_typename(), "buffer"),
        (Vector::to_typename(), "vector"),
        (AnyUserData::to_typename(), "userdata"),
    ] {
        assert_eq!(ty, Type::new_single(name, KindOfType::Builtin));
    }
    let Type::Function(signature) = Function::to_typename() else {
        panic!("missing function metadata")
    };
    let pack = Type::Variadic(Box::new(Value::to_typename()));
    assert_eq!(MultiValue::to_typename(), pack);
    assert_eq!(signature.params[0].ty, pack);
    assert_eq!(signature.returns, [pack]);
}
