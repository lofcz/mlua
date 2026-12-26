mod extendable;
///this module holds some pre made types that can be used to create generics.
pub mod generics;
mod named_parameters;
mod picker_macro;
pub(crate) mod teal_data;
mod teal_data_fields;
pub(crate) mod teal_data_macros;
pub(crate) mod teal_data_methods;
mod typed_function;
/// Module containing functionality to do with user data proxies
pub mod user_data_proxy;
pub(crate) mod user_data_wrapper;
mod variadics;
use std::borrow::Cow;

pub use self::{
    extendable::{BackMerger, Extend, Extendable, Extender},
    picker_macro::FromLuaExact,
    teal_data::TealData,
    teal_data_methods::{set_global_env, ExportInstances, InstanceCollector, TealDataMethods},
    typed_function::TypedFunction,
    user_data_proxy::UserDataProxy,
    user_data_wrapper::UserDataWrapper,
};
pub use crate::{
    create_generic_mlua as create_generic, create_union_mlua as create_union,
    mlua_create_named_parameters as create_named_parameters,
};
use crate::{ToTypename, Type};
pub use mlua;
use mlua::{UserDataRef, UserDataRefMut};
pub use teal_data_fields::TealDataFields;

pub(crate) fn get_meta_name(name: mlua::MetaMethod) -> Cow<'static, str> {
    Cow::Borrowed(name.name())
}

// Use the linked mlua's actual feature selection, including feature unification.
pub use mlua::MaybeSend;

#[doc = include_str!("mlu/to_from_macro_doc.md")]
#[cfg(feature = "derive")]
pub use tealr_derive::MluaFromToLua as FromToLua;

///Implement both [mlua::UserData](mlua::UserData) and [TypeName](crate::ToTypename).
///
///Look at [tealr_derive::MluaUserData](tealr_derive::MluaUserData) and [tealr_derive::TypeName](tealr_derive::TypeName)
///for more information on how the implemented traits will behave.
#[cfg(feature = "derive")]
pub use tealr_derive::MluaTealDerive as TealDerive;

///Implements [UserData](mlua::UserData) and [TypeBody](crate::TypeBody)
///
///It wraps the [mlua::UserDataMethods](mlua::UserDataMethods) into [UserDataWrapper](crate::mlu::UserDataWrapper)
///and then passes it to `crate::TealData::add_methods`.
///
///Type body is implemented in a similar way, where it uses the [TealData](crate::mlu::TealData) implementation to get the types
#[cfg(feature = "derive")]
pub use tealr_derive::MluaUserData as UserData;

impl<T: ToTypename> ToTypename for UserDataRef<T> {
    fn to_typename() -> Type {
        T::to_typename()
    }
    fn to_function_param() -> Vec<crate::FunctionParam> {
        T::to_function_param()
    }
}

impl<T: ToTypename> ToTypename for UserDataRefMut<T> {
    fn to_typename() -> Type {
        T::to_typename()
    }
    fn to_function_param() -> Vec<crate::FunctionParam> {
        T::to_function_param()
    }
}
