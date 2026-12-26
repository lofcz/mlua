# tealr for mlua

This fork integrates [tealr 0.11.0](https://github.com/lenscas/tealr/tree/9e345dbeeabf61c7b860d86a5248f1df0c1f9d2b)
by Lenscas (MIT OR Apache-2.0) with the adjacent mlua crate. The library source
comes from the crates.io release with SHA-256
`7ae74ae074fc298bcf3e553b37b58badb8b42746c5a573f74c99a47b85e3964b`.

Use the type descriptions in a generator or test to keep metadata out of the
game loop. Enable `mlua_luau` to describe native bindings using this workspace's
Luau VM. Teal compiler downloads and procedural macros are disabled by default.
