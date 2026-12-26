#[allow(unused_imports)]
use crate::{MapRepresentation, SingleType, ToTypename, Type};
#[allow(unused_macros)]
macro_rules! impl_type_name_life_time {
    ($teal_type:literal $current_type:ty) => {
        impl ToTypename for $current_type {
            fn to_typename() -> Type {
                Type::Single(SingleType {
                    name: $teal_type.into(),
                    kind: KindOfType::Builtin,
                    generics: vec![],
                })
            }
        }
    };
}

macro_rules! impl_type_name {
    ($teal_type:literal $current_type:ty) => {
        impl ToTypename for $current_type {
            fn to_typename() -> Type {
                Type::Single(SingleType {
                    name: $teal_type.into(),
                    kind: KindOfType::Builtin,
                    generics: vec![],
                })
            }
        }
    };
    ($teal_type:literal $current_type:ty,$($types:ty),*) => {
        impl_type_name!($teal_type $current_type);
        impl_type_name!($teal_type $($types),+);
    };
}

///Keeps track of any special treatment a type needs to get
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(
    feature = "self_to_lua",
    derive(crate::mlu::FromToLua, crate::ToTypename)
)]
#[cfg_attr(
    feature = "self_to_lua",
    tealr(tealr_name = crate)
)]
#[derive(Default)]
pub enum KindOfType {
    ///The type is build in to teal.
    ///
    ///Never do anything special in this case.
    Builtin,
    ///The type come from a library (including this one).
    ///
    ///In the future it might be possible that tealr generates the correct `require` statements in this case
    #[default]
    External,
    ///The type represent a generic type parameter.
    ///
    ///When used it turns the method/function into a generic method/function.
    Generic,
}
impl KindOfType {
    ///```
    ///# use tealr::KindOfType;
    ///assert!(KindOfType::Generic.is_generic());
    ///```
    pub fn is_generic(&self) -> bool {
        self == &Self::Generic
    }
    ///```
    ///# use tealr::KindOfType;
    ///assert!(KindOfType::Builtin.is_builtin());
    ///```
    pub fn is_builtin(&self) -> bool {
        self == &Self::Builtin
    }
    ///```
    ///# use tealr::KindOfType;
    ///assert!(KindOfType::External.is_external());
    ///```
    pub fn is_external(&self) -> bool {
        self == &Self::External
    }
}
#[macro_export]
///An easy way to implement [TypeName::get_type_parts](crate::ToTypename#tymethod.get_type_parts) if it only needs to return a single type without generics.
/// ```rust
/// # use std::borrow::Cow;
/// # use tealr::TealType;
/// let name =  tealr::new_type!(Example, External);
/// assert_eq!(name,Cow::Borrowed(&[tealr::NamePart::Type(tealr::TealType{
///     name: Cow::Borrowed("Example"),
///     type_kind: tealr::KindOfType::External,
///     generics:None
/// })]))
///```
macro_rules! new_type {
    ($type_name:ident,BuiltIn) => {
        ::std::borrow::Cow::Borrowed(&[$crate::NamePart::Type($crate::TealType {
            name: ::std::borrow::Cow::Borrowed(stringify!($type_name)),
            type_kind: $crate::KindOfType::Builtin,
            generics: None,
        })])
    };
    ($type_name:ident,External) => {
        ::std::borrow::Cow::Borrowed(&[$crate::NamePart::Type($crate::TealType {
            name: ::std::borrow::Cow::Borrowed(stringify!($type_name)),
            type_kind: $crate::KindOfType::External,
            generics: None,
        })])
    };

    ($type_name:ident) => {
        new_type!($type_name, External)
    };
    ($type_name:ident,Generic) => {
        ::std::borrow::Cow::Borrowed(&[$crate::NamePart::Type($crate::TealType {
            name: ::std::borrow::Cow::Borrowed(stringify!($type_name)),
            type_kind: $crate::KindOfType::Generic,
            generics: None,
        })])
    };
}
#[derive(Debug, Clone, PartialEq, Hash, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(
    feature = "self_to_lua",
    derive(crate::mlu::FromToLua, crate::ToTypename)
)]
#[cfg_attr(
    feature = "self_to_lua",
    tealr(tealr_name = crate)
)]
///The parts that a name consists of
pub enum NamePart {
    ///A piece of normal text that is part of the type.
    ///An example could be the `function(` part inside `function(integer):string`
    Symbol(
        #[cfg_attr(
            feature = "self_to_lua",
        tealr(remote =  String))]
        Cow<'static, str>,
    ),
    ///A piece of the type that is actually a full type.
    ///An example could be the part `integer` part inside of `function(integer):string`
    Type(TealType),
    //Appended(Cow<'static, [NamePart]>),
}

impl NamePart {
    /// an easier way to create a [NamePart::Symbol], which does the Cow wrapping for you.
    pub fn symbol(symbol: impl Into<Cow<'static, str>>) -> Self {
        Self::Symbol(symbol.into())
    }
}

impl Display for NamePart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_ref_str())
    }
}

impl NamePart {
    ///Turn a NamePart into a `Cow<'static, str>`
    pub fn as_ref_str(&self) -> &Cow<'static, str> {
        match self {
            NamePart::Symbol(x) => x,
            NamePart::Type(x) => &x.name,
        }
    }
    ///checks if `&self` is of the `Symbol(_)` variant
    pub fn is_symbol(&self) -> bool {
        matches!(&self, NamePart::Symbol(_))
    }
}

impl From<String> for NamePart {
    fn from(x: String) -> Self {
        NamePart::Symbol(Cow::Owned(x))
    }
}

impl From<&'static str> for NamePart {
    fn from(x: &'static str) -> Self {
        NamePart::Symbol(Cow::Borrowed(x))
    }
}

impl From<NamePart> for Cow<'static, str> {
    fn from(x: NamePart) -> Self {
        match x {
            NamePart::Symbol(x) => x,
            NamePart::Type(x) => x.name,
        }
    }
}

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    fmt::Display,
};

use crate::{TealType, TypeGenerator};

impl_type_name!("boolean" bool);
impl_type_name!("string" String,std::ffi::CString,bstr::BString ,&str,&std::ffi::CStr,&bstr::BStr, std::path::PathBuf);
impl_type_name!("number" f32,f64);
impl_type_name!("integer" i8,u8,u16,i16,u32,i32,u64,i64,u128,i128,isize,usize);
#[cfg(feature = "mlua")]
impl_type_name_life_time!("thread" mlua::Thread);
#[cfg(feature = "mlua_luau")]
impl_type_name!("buffer" mlua::Buffer);
#[cfg(feature = "mlua_luau")]
impl_type_name!("vector" mlua::Vector);
#[cfg(feature = "mlua")]
impl_type_name!("userdata" mlua::AnyUserData);

#[cfg(feature = "mlua_async")]
impl<R> ToTypename for mlua::thread::AsyncThread<R> {
    fn to_typename() -> Type {
        Type::new_single("thread", KindOfType::Builtin)
    }
}
#[cfg(feature = "mlua")]
impl_type_name_life_time!("any" mlua::Value);
#[cfg(feature = "mlua")]
use mlua::{Table as TableM, Value as ValueM};
#[cfg(feature = "mlua")]
impl ToTypename for TableM {
    fn to_typename() -> Type {
        Type::Map(crate::MapRepresentation {
            key: ValueM::to_typename().into(),
            value: ValueM::to_typename().into(),
        })
    }
}
#[cfg(feature = "mlua")]
impl_type_name_life_time!("string" mlua::LuaString);
#[cfg(feature = "mlua")]
use mlua::Function as FunctionM;
#[cfg(feature = "mlua")]
impl ToTypename for FunctionM {
    fn to_typename() -> Type {
        Type::Function(crate::FunctionRepresentation {
            params: mlua::MultiValue::to_function_param(),
            returns: vec![mlua::MultiValue::to_typename()],
        })
    }
}

#[cfg(feature = "mlua_luau")]
fn input<T: ToTypename>() -> Type {
    T::luau_input().unwrap_or_else(T::to_typename)
}

impl<T: ToTypename> ToTypename for Vec<T> {
    fn to_typename() -> Type {
        Type::Array(T::to_typename().into())
    }

    #[cfg(feature = "mlua_luau")]
    fn luau_input() -> Option<Type> {
        Some(Type::ReadOnly(Type::Array(input::<T>().into()).into()))
    }
}

impl<T: ToTypename, const N: usize> ToTypename for [T; N] {
    fn to_typename() -> Type {
        Vec::<T>::to_typename()
    }

    #[cfg(feature = "mlua_luau")]
    fn luau_input() -> Option<Type> {
        Vec::<T>::luau_input()
    }
}

impl<T: ToTypename> ToTypename for Option<T> {
    fn to_typename() -> Type {
        // Luau requires explicit nullability, unlike Teal's implicit nil.
        #[cfg(feature = "mlua_luau")]
        {
            Type::Or(vec![T::to_typename(), Type::new_single("nil", KindOfType::Builtin)])
        }
        #[cfg(not(feature = "mlua_luau"))]
        T::to_typename()
    }

    #[cfg(feature = "mlua_luau")]
    fn luau_input() -> Option<Type> {
        Some(Type::Or(vec![
            T::luau_input()?,
            Type::new_single("nil", KindOfType::Builtin),
        ]))
    }
}

impl<K: ToTypename, V: ToTypename, S> ToTypename for HashMap<K, V, S> {
    fn to_typename() -> Type {
        Type::Map(crate::MapRepresentation {
            key: K::to_typename().into(),
            value: V::to_typename().into(),
        })
    }

    #[cfg(feature = "mlua_luau")]
    fn luau_input() -> Option<Type> {
        BTreeMap::<K, V>::luau_input()
    }
}

impl<K: ToTypename, V: ToTypename> ToTypename for BTreeMap<K, V> {
    fn to_typename() -> Type {
        Type::Map(MapRepresentation {
            key: K::to_typename().into(),
            value: V::to_typename().into(),
        })
    }

    #[cfg(feature = "mlua_luau")]
    fn luau_input() -> Option<Type> {
        Some(Type::ReadOnly(Box::new(Type::Map(MapRepresentation {
            key: input::<K>().into(),
            value: input::<V>().into(),
        }))))
    }
}
///Creates the body of the type, so the functions and fields it exposes.
pub trait TypeBody {
    ///Fills in the TypeGenerator so a .d.tl file can be constructed.
    fn get_type_body() -> TypeGenerator;
}
