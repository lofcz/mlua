#![cfg(feature = "luau_records")]

use serde::Deserialize;
use std::collections::BTreeMap;
use tealr::{bindings::TypedTable, luau, LuauRecord, TypeWalker};

// These fields are read through serde. There is deliberately no mlua
// conversion or independent list of the fields for the type writer.
#[allow(dead_code)]
#[derive(Default, Deserialize, LuauRecord)]
#[luau(name = "Point")]
#[serde(default)]
struct Coordinates {
    x: f32,
    y: Option<f32>,
}

#[allow(dead_code)]
#[derive(Deserialize, LuauRecord)]
struct Room {
    #[serde(rename = "spawn")]
    start: Coordinates,
    #[serde(default)]
    enemies: Vec<u32>,
    costs: BTreeMap<String, f64>,
    #[serde(skip)]
    transient: usize,
    #[luau(as_type = "Vec<u8>")]
    bytes: serde::de::IgnoredAny,
    r#type: String,
}

#[test]
fn declarations_and_callback_share_the_import_type() {
    let types = TypeWalker::new()
        .process_type::<Coordinates>()
        .process_type::<Room>();
    let writable = luau::render_declarations(&types).unwrap();
    assert_eq!(
        writable,
        "export type Point = {\n    x: number?,\n    y: number?,\n}\n\
         export type Room = {\n    bytes: {number},\n    costs: {[string]: number},\n    enemies: {number}?,\n    spawn: Point,\n    type: string,\n}\n"
    );
    let readonly = luau::render_readonly_declarations(&types).unwrap();
    assert_eq!(readonly, writable.replace("    ", "    read "));
    assert_eq!(
        luau::render_function::<TypedTable<Room>, Option<TypedTable<Coordinates>>>().unwrap(),
        "(Room) -> Point?"
    );
}
