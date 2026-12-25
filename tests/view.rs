#![cfg(feature = "luau")]

use mlua::luau::ViewKind;
use mlua::{Lua, Result, Table, Value};

#[test]
fn test_view_scalars() -> Result<()> {
    let lua = Lua::new();
    let value = |code: &str| lua.load(code).eval::<Value>();

    lua.view(value("nil")?, |v| {
        assert!(v.is_nil() && v.kind() == ViewKind::Nil);
        assert_eq!((v.as_boolean(), v.as_number(), v.as_bytes()), (None, None, None));
    })?;
    lua.view(value("true")?, |v| assert_eq!(v.as_boolean(), Some(true)))?;
    lua.view(value("2.5")?, |v| {
        assert_eq!((v.as_number(), v.as_integer()), (Some(2.5), None))
    })?;
    lua.view(value("-7")?, |v| {
        assert_eq!((v.as_number(), v.as_integer()), (Some(-7.0), Some(-7)))
    })?;
    lua.view(value("vector.create(1, 2, 3)")?, |v| {
        assert_eq!(v.kind(), ViewKind::Vector);
        assert_eq!(v.as_vector().unwrap().x(), 1.0);
        assert_eq!(v.as_vector().unwrap().z(), 3.0);
    })?;
    // Neither way does a view convert.
    lua.view(value("'12'")?, |v| {
        assert_eq!((v.as_str(), v.as_number(), v.raw_len()), (Some("12"), None, 2));
    })?;
    lua.view(value("12")?, |v| {
        assert_eq!((v.as_str(), v.raw_len()), (None, 0));
        assert_eq!(v.kind(), ViewKind::Number);
    })?;
    lua.view(value("'a\\0\\255'")?, |v| {
        assert_eq!((v.as_bytes(), v.as_str()), (Some(&b"a\0\xff"[..]), None));
    })?;
    lua.view(Value::NULL, |v| assert!(v.as_light_userdata().unwrap().is_null()))?;
    lua.view(value("print")?, |mut v| {
        assert_eq!(v.kind(), ViewKind::Other);
        assert!(!v.entries().unwrap().advance() && v.items().unwrap().next().is_none());
        assert!(matches!(v.to_value(), Ok(Value::Function(_))));
    })
}

#[test]
fn test_view_buffer() -> Result<()> {
    let lua = Lua::new();
    let buffer = lua.create_buffer([1, 2, 3, 4])?;
    lua.view(&buffer, |v| {
        let mut two = [0; 2];
        assert!(v.read_buffer(1, &mut two) && two == [2, 3]);
        assert!(!v.read_buffer(3, &mut two) && !v.read_buffer(usize::MAX, &mut two) && two == [2, 3]);
        assert!(v.read_buffer(4, &mut []) && !v.read_buffer(5, &mut []));
        assert_eq!((v.raw_len(), v.kind()), (4, ViewKind::Buffer));
        assert_eq!(unsafe { v.as_buffer() }, Some(&[1, 2, 3, 4][..]));
    })?;
    lua.view(lua.create_buffer([])?, |v| {
        assert_eq!(unsafe { v.as_buffer() }, Some(&[][..]))
    })?;
    lua.view("text", |v| {
        assert!(!v.read_buffer(0, &mut []) && unsafe { v.as_buffer() }.is_none())
    })
}

#[test]
fn test_view_table() -> Result<()> {
    let lua = Lua::new();
    let table: Table = lua
        .load("return {10, nil, 30, name = 'x', [2.5] = true, inner = {1, {a = {b = 'deep'}}}}")
        .eval()?;
    // The same entries in the same order as by handles
    let mut by_handles = Vec::new();
    table.for_each(|k: Value, v: Value| {
        by_handles.push((k, v));
        Ok(())
    })?;
    assert_eq!(by_handles.len(), 5);
    table.view(|mut t| {
        assert_eq!((t.kind(), t.raw_len()), (ViewKind::Table, 3));
        let mut entries = t.entries()?;
        let mut n = 0;
        while entries.advance() {
            assert_eq!(
                (entries.key().to_value()?, entries.value().to_value()?),
                by_handles[n]
            );
            // Whatever a child left on the stack does not disturb its cursor.
            let mut value = entries.value();
            let mut items = value.items()?;
            items.next();
            n += 1;
        }
        assert_eq!(n, by_handles.len());
        assert!(!entries.advance() && entries.key().is_nil() && entries.value().is_nil());
        drop(entries);

        let mut items = t.items()?;
        assert_eq!(items.remaining(), 3);
        assert_eq!(items.next().unwrap().as_number(), Some(10.0));
        assert!(items.next().unwrap().is_nil());
        assert_eq!(items.next().unwrap().as_number(), Some(30.0));
        assert!(items.next().is_none() && items.remaining() == 0);
        drop(items);

        // Before the first entry there is none.
        assert!(t.entries()?.value().is_nil());
        Ok::<_, mlua::Error>(())
    })??;
    // Reads are raw.
    let proxy: Table = lua
        .load("setmetatable({}, {__index = error, __iter = error, __len = error})")
        .eval()?;
    proxy.view(|mut t| assert!(t.raw_len() == 0 && !t.entries().unwrap().advance()))
}

#[test]
fn test_view_nested_deeply() -> Result<()> {
    let lua = Lua::new();
    let table: Table = lua
        .load("local t = {} for i = 1, 500 do t = {t, i} end return t")
        .eval()?;
    fn depth(mut view: mlua::luau::View) -> Result<usize> {
        let mut items = view.items()?;
        items.next().map_or(Ok(0), |inner| Ok(1 + depth(inner)?))
    }
    assert_eq!(table.view(depth)??, 500);
    // The stack is as it was.
    assert_eq!(lua.load("return 1 + 1").eval::<i32>()?, 2);
    Ok(())
}

#[test]
fn test_view_while_scripts_run() -> Result<()> {
    let lua = Lua::new();
    let table: Table = lua
        .load("local t = {} for i = 1, 100 do t['k' .. i] = 'v' .. i end return t")
        .eval()?;
    let empty = lua
        .load("table.clear((...)) for i = 1, 1000 do local _ = {tostring(i)} end")
        .into_function()?;
    table.view(|mut t| {
        let mut entries = t.entries()?;
        assert!(entries.advance());
        // The table lets go of the entry, the stack does not.
        empty.call::<()>(&table)?;
        lua.gc_collect()?;
        let key = entries.key().as_str().unwrap().replace('k', "v");
        assert_eq!(entries.value().as_str(), Some(&*key));
        assert!(!entries.advance());
        Ok::<_, mlua::Error>(())
    })?
}

#[test]
fn test_view_panic() -> Result<()> {
    let lua = Lua::new();
    let table: Table = lua.load("{1, 2, 3}").eval()?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        table.view(|mut t| {
            let mut items = t.items().unwrap();
            items.next();
            panic!("oops")
        })
    }));
    assert!(matches!(result, Err(e) if e.downcast_ref::<&str>() == Some(&"oops")));
    assert_eq!(table.view(|t| t.raw_len())?, 3);
    Ok(())
}

// An outer cursor is used, and dropped, while an inner view lies above it.
#[test]
fn test_view_within_view() -> Result<()> {
    let lua = Lua::new();
    let outer: Table = lua.load("{1, 2, 3}").eval()?;
    let inner: Table = lua.load("{'a' .. 'b', {'c' .. 'd'}}").eval()?;
    let lua = &lua;
    outer.view(|mut outer| {
        let mut items = outer.items()?;
        assert_eq!(items.next().unwrap().as_number(), Some(1.0));
        inner.view(move |mut inner| {
            let mut inner = inner.items()?;
            let first = inner.next().unwrap();
            let text = first.as_bytes().unwrap();
            assert_eq!(items.next().unwrap().as_number(), Some(2.0));
            assert_eq!(items.next().unwrap().as_number(), Some(3.0));
            drop(items);
            lua.gc_collect()?;
            assert_eq!(text, b"ab");
            let mut second = inner.next().unwrap();
            assert_eq!(second.items()?.next().unwrap().as_str(), Some("cd"));
            Ok::<_, mlua::Error>(())
        })?
    })?
}

// The stack of the caller is another one within a callback.
#[test]
fn test_view_within_callback() -> Result<()> {
    let lua = Lua::new();
    let table: Table = lua.load("{'a' .. 'b', 2}").eval()?;
    table.view(|mut table| {
        let items = std::cell::RefCell::new(table.items()?);
        lua.scope(|scope| {
            let callback = scope.create_function(|lua, (a, b): (i32, i32)| {
                let mut items = items.borrow_mut();
                let item = items.next().unwrap();
                lua.gc_collect()?;
                assert_eq!(lua.view(a + b, |v| v.as_number())?, Some(f64::from(a + b)));
                Ok(item.to_value()?)
            })?;
            assert_eq!(callback.call::<String>((1, 2))?, "ab");
            // From a coroutine, and at another depth of its stack
            let deep = lua.load("local f = ... return coroutine.wrap(function() return (f(3, 4)) end)()");
            assert_eq!(deep.call::<i32>(callback)?, 2);
            Ok(())
        })
    })?
}

// The order has to be that of `next`, also where the array and the hash part take turns.
#[test]
fn test_view_order() -> Result<()> {
    let lua = Lua::new();
    let table: Table = lua
        .load(
            r#"
            local t = {1, 2, 3, nil, 5, x = 1, y = 2}
            for i = 40, 1, -3 do t[i] = i t["k" .. i] = i end
            for i = 1, 40, 4 do t[i] = nil end
            t[1.5], t[true], t[-1] = "a", "b", "c"
            return t
        "#,
        )
        .eval()?;
    let keys: Vec<String> = lua
        .load("local k = {} local i = next((...)) while i ~= nil do k[#k + 1] = tostring(i) i = next(..., i) end return k")
        .call(&table)?;
    let mut seen = Vec::new();
    table.view(|mut t| {
        let mut entries = t.entries()?;
        while entries.advance() {
            seen.push(match entries.key().to_value()? {
                Value::Boolean(b) => b.to_string(),
                Value::Number(n) => n.to_string(),
                Value::Integer(n) => n.to_string(),
                Value::String(s) => s.to_str()?.to_string(),
                key => panic!("{key:?}"),
            });
        }
        Ok::<_, mlua::Error>(())
    })??;
    assert!(keys.len() > 20);
    assert_eq!(seen, keys);
    Ok(())
}

#[test]
fn test_view_is_no_user_thread() -> Result<()> {
    let lua = Lua::new();
    lua.set_thread_event_callback(mlua::thread::ThreadTriggers::ON_CREATE, |_, _| {
        Err(mlua::Error::runtime("no threads"))
    });
    assert_eq!(lua.view(5, |v| v.as_number())?, Some(5.0));
    assert!(lua.create_thread(lua.load("return 1").into_function()?).is_err());
    Ok(())
}
