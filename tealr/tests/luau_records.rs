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

#[test]
fn field_names_and_optional_values_follow_serialized_output() {
    #[derive(serde::Serialize, Default, LuauRecord)]
    #[serde(rename_all = "camelCase", default)]
    #[luau(output)]
    struct Progress {
        #[serde(default)]
        first_time_gold_received: bool,
        #[serde(rename = "classXP")]
        class_xp: u32,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        new_items: Vec<u32>,
        last_shop: Option<String>,
    }

    let value = serde_json::to_value(Progress::default()).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"firstTimeGoldReceived":false, "classXP":0, "lastShop":null})
    );
    let types = TypeWalker::new().process_type::<Progress>();
    assert_eq!(
        luau::render_declarations(&types).unwrap(),
        "export type Progress = {\n    classXP: number,\n    firstTimeGoldReceived: boolean,\n    lastShop: string?,\n    newItems: {number}?,\n}\n"
    );
}
