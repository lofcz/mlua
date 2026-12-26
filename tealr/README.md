# tealr for mlua

This fork integrates [tealr 0.11.0](https://github.com/lenscas/tealr/tree/9e345dbeeabf61c7b860d86a5248f1df0c1f9d2b)
by Lenscas (MIT OR Apache-2.0) with the adjacent mlua crate. The library source
comes from the crates.io release with SHA-256
`7ae74ae074fc298bcf3e553b37b58badb8b42746c5a573f74c99a47b85e3964b`.

Use the type descriptions in a generator or test to keep metadata out of the
game loop. Enable `mlua_luau` to describe native bindings using this workspace's
Luau VM. Teal compiler downloads and procedural macros are disabled by default.

Use the same path or Git revision for both crates. In a tool build, pass
`&tealr::bindings::Bindings::new(&lua)` to the installer in place of `&lua`.
Keep that binding alive to call `signature(&function)` on its exports.
`create_function` and `create_function_mut` infer the argument and return
packs from the Rust callback. In the game build, use `mlua::Lua` directly.

For userdata, share the registration body with `tealr::declare_userdata!`.
Call `DeclareUserData::declaration()` for each type after declaring the base
with `declare extern type userdata with end`. The output is a Luau definition
file for static analysis. The game loads ordinary `.luau` source.

Enable `luau_records` in the tool build to derive `tealr::LuauRecord` on
concrete structs with named fields. Register each nested record with
`TypeWalker::process_type`. Use `tealr::luau::render_readonly_declarations`
for catalog records or `render_declarations` for editable records.
`TypedTable<MyRecord>` gives callbacks the same type while preserving the
identity of the original mlua table.

Use `tealr::LuauEnum` on unit enums serialized as strings. Each variant
becomes a string literal, including Serde's renamed variants. For immutable
snapshots, register the related types on one walker and use
`render_frozen_declarations`. It marks nested array and map indexers as
read-only as well. The host still owns freezing the runtime tables.

The derive recognizes serde field names, defaults, skipped fields and
`skip_serializing_if`. Use `#[luau(name = "Room")]` to choose a public name.
Field overrides include `#[luau(as_type = "Vec<u8>")]`, `#[luau(optional)]`
and `#[luau(skip)]`. The derive reports unsupported serde representations
at compile time. See `tests/luau_records.rs` for a complete example.
