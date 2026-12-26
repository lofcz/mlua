#![cfg(feature = "mlua_luau")]

use std::mem::size_of;

use mlua::{AnyUserData, Buffer, Function, Lua, MultiValue, Value, Vector};
use tealr::{mlu::TypedFunction, KindOfType, ToTypename, Type};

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
