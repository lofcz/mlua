#![cfg(feature = "luau_records")]

use serde::Deserialize;
use std::collections::BTreeMap;
use tealr::{bindings::TypedTable, luau, LuauRecord, TypeWalker};

#[test]
fn frozen_snapshot_matches_serialized_keys_and_values() {
    #[derive(serde::Serialize, tealr::LuauEnum)]
    #[serde(rename_all = "kebab-case")]
    #[luau(name = "Device")]
    enum Controller {
        GamePad,
        #[serde(rename = "USB/Keyboard")]
        Keyboard,
        Mouse,
    }

    #[derive(serde::Serialize, LuauRecord)]
    struct Input {
        device: Option<Controller>,
        buttons: BTreeMap<u16, Vec<[u8; 2]>>,
    }

    let types = TypeWalker::new()
        .process_type::<Controller>()
        .process_type::<Input>();
    let variants = [Controller::GamePad, Controller::Keyboard, Controller::Mouse]
        .map(|v| serde_json::to_string(&v).unwrap())
        .join(" | ");
    assert_eq!(
        luau::render_frozen_declarations(&types).unwrap(),
        format!("export type Device = {variants}\nexport type Input = {{\n    read buttons: {{read [number]: {{read {{read number}}}}}},\n    read device: Device?,\n}}\n")
    );
    assert!(luau::render_readonly_declarations(&types)
        .unwrap()
        .contains("read buttons: {[number]: {{number}}}"));
}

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
fn conditional_output_does_not_make_input_optional() {
    #[derive(serde::Serialize, Deserialize, LuauRecord)]
    struct Loadout {
        #[serde(skip_serializing_if = "Vec::is_empty")]
        gear: Vec<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        runes: Vec<u32>,
    }

    let data: Loadout = serde_json::from_str(r#"{"gear":[]}"#).unwrap();
    let saved = serde_json::to_value(data).unwrap();
    assert_eq!(saved, serde_json::json!({}));
    assert!(serde_json::from_value::<Loadout>(saved).is_err());

    let types = TypeWalker::new().process_type::<Loadout>();
    assert_eq!(
        luau::render_declarations(&types).unwrap(),
        "export type Loadout = {\n    gear: {number},\n    runes: {number}?,\n}\n"
    );
}

#[test]
fn strict_input_uses_canonical_keys_and_round_trips() {
    #[derive(Debug, Default, Deserialize, LuauRecord)]
    #[serde(default, rename_all = "camelCase", deny_unknown_fields)]
    struct Loadout {
        gear_on: bool,
        #[serde(rename = "classXP", alias = "xp")]
        class_xp: u32,
    }

    let data: Loadout = serde_json::from_str(r#"{"gearOn":true,"xp":12}"#).unwrap();
    assert!(data.gear_on);
    assert_eq!(data.class_xp, 12);
    assert!(serde_json::from_str::<Loadout>(r#"{"classXp":12}"#).is_err());

    let types = TypeWalker::new().process_type::<Loadout>();
    let json = types.to_json().unwrap();
    assert!(json.contains(r#""luau_deny_unknown_fields":true"#));
    let decoded: TypeWalker = serde_json::from_str(&json).unwrap();
    let tealr::TypeGenerator::Record(record) = &decoded.given_types[0] else {
        panic!("expected a record");
    };
    assert!(record.implements.is_empty());
    assert_eq!(tealr::type_to_string(&record.ty, false), "Loadout");
    let expected =
        "export type Loadout = {\n    [never]: never,\n    classXP: number?,\n    gearOn: boolean?,\n}\n";
    assert_eq!(luau::render_declarations(&decoded).unwrap(), expected);
    assert_eq!(
        luau::render_frozen_declarations(&decoded).unwrap(),
        expected.replace("    ", "    read ")
    );
}

#[test]
fn strict_input_rejects_conflicting_indexers() {
    use tealr::{ToTypename, Type, TypeGenerator};

    #[derive(LuauRecord)]
    #[serde(deny_unknown_fields)]
    struct Strict {}

    let map = BTreeMap::<String, u32>::to_typename();
    for base in [
        Type::ReadOnly(Box::new(map.clone())),
        map,
        Vec::<u32>::to_typename(),
    ] {
        let mut types = TypeWalker::new().process_type::<Strict>();
        let TypeGenerator::Record(record) = &mut types.given_types[0] else {
            panic!("expected a record");
        };
        record.implements.push(base);
        assert!(luau::render_declarations(&types).unwrap_err().contains("indexer"));
    }
}

#[test]
fn field_names_and_optional_values_follow_serialized_output() {
    #[derive(serde::Serialize, Default, LuauRecord)]
    #[serde(rename_all = "camelCase", default, deny_unknown_fields)]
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
    let json = types.to_json().unwrap();
    assert!(!json.contains("luau_deny_unknown_fields"));
    let types: TypeWalker = serde_json::from_str(&json).unwrap();
    assert_eq!(
        luau::render_declarations(&types).unwrap(),
        "export type Progress = {\n    classXP: number,\n    firstTimeGoldReceived: boolean,\n    lastShop: string?,\n    newItems: {number}?,\n}\n"
    );
}
