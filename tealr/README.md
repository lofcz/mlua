# tealr for mlua

This fork integrates [tealr 0.11.0](https://github.com/lenscas/tealr/tree/9e345dbeeabf61c7b860d86a5248f1df0c1f9d2b)
by Lenscas (MIT OR Apache-2.0) with the adjacent mlua crate. The library source
comes from the crates.io release with SHA-256
`7ae74ae074fc298bcf3e553b37b58badb8b42746c5a573f74c99a47b85e3964b`.

## Luau bindings

Use the same checkout or Git revision for both crates. Keep `tealr` optional
and enable it only in a generator or test. OpenRL's `luau-types` feature does
this. Normal builds use `mlua::Lua` directly and compile no Tealr metadata.
Teal compiler downloads and procedural macros are disabled by default.

Enable Tealr's `mlua_luau` feature and pass a `&Bindings` to the installer
in the tool build. Its `create_function` and `create_function_mut` infer
signatures from Rust callbacks. Keep the bindings alive to query the exports.

```rust
use tealr::bindings::{Bindings, TypedTable};
use tealr::mlu::mlua;

fn main() -> mlua::Result<()> {
    let lua = mlua::Lua::new();
    let bindings = Bindings::new(&lua);
    type Args = (Vec<u32>, TypedTable<Vec<u32>>);
    let copy = bindings.create_function(|_, (values, counts): Args| {
        counts.raw_set(1, values.len())?;
        Ok(values)
    })?;
    assert_eq!(
        bindings.signature(&copy).as_deref(),
        Some("({read number}, {number}) -> {number}")
    );
    Ok(())
}
```

mlua copies owned vectors, arrays and maps from the input, so their indexers
can be read-only. Returning the vector creates a writable table.
With `mlua_luau`, `TypeWalker` JSON can wrap collection inputs in `ReadOnly`,
which older readers may reject even though the Teal type spelling is unchanged.

`TypedTable<Shape>` is an alias for `TypedValue<mlua::Table, Shape>`.
Dereferencing the wrapper borrows the original handle, so writing to
`counts` updates the caller's table. `Shape` supplies metadata only.
The wrapper delegates conversion to mlua without extra field validation.

For userdata, share the registration body with `tealr::declare_userdata!`.
Call `DeclareUserData::declaration()` for each type after declaring the base
with `declare extern type userdata with end`. The output is a Luau definition
file for static analysis. The game loads ordinary `.luau` source.

## Serde records

Enable `luau_records` (includes `mlua_luau`) to derive `tealr::LuauRecord` on
concrete structs with named fields. Register each nested record with
`TypeWalker::process_type`. Use `tealr::luau::render_readonly_declarations`
for catalog records or `render_declarations` for editable records.

Use `tealr::LuauEnum` on unit enums serialized as strings. Each variant
becomes a string literal, including Serde's renamed variants. For immutable
snapshots, register the related types on one walker and use
`render_frozen_declarations`. It marks nested array and map indexers as
read-only as well. The host still owns freezing the runtime tables.

The derive respects Serde field names and skipped fields. A Serde default
allows missing input. For input records with `#[serde(deny_unknown_fields)]`,
Luau checks table literals against the canonical keys. Serde aliases remain
available to the Rust deserializer. With `#[luau(name = "Room", output)]`, defaulted fields
are required on output unless optional, for example through `Option<T>` or
`skip_serializing_if`.

Field overrides include `#[luau(as_type = "Vec<u8>")]`, `#[luau(optional)]`
and `#[luau(skip)]`. The derive reports unsupported serde representations
at compile time. See `tests/luau_records.rs` for a complete example.
