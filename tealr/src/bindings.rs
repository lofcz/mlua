//! Collect signatures while installing an ordinary mlua module in a tooling VM.
//! Use a type alias to `mlua::Lua` instead in builds that don't need metadata.

use crate::luau::{identifier, render_function, render_type};
use crate::{ExportedFunction, TealMultiValue, ToTypename};
use mlua::{
    Error, FromLua, FromLuaMulti, Function, IntoLua, IntoLuaMulti, Lua, MaybeSend, Result, Table, Value,
};
use std::{cell::RefCell, fmt::Write, marker::PhantomData, ops::Deref};

/// A value with a declared script-side shape, e.g. a particular kind of
/// `AnyUserData`. Conversion is delegated to the original mlua type. The shape
/// is metadata and adds no validation, allocation or storage at runtime.
#[repr(transparent)]
pub struct TypedValue<T, Shape>(T, PhantomData<fn() -> Shape>);

/// An mlua table with a declared script-side shape.
///
/// Use this for an existing table whose fields are read or written in place.
/// `Shape` supplies the type to the declaration writer. Conversion only checks
/// that the input is a table, exactly like [Table]. It never walks the fields,
/// creates a proxy, or deserializes a Rust collection.
pub type TypedTable<Shape> = TypedValue<Table, Shape>;

impl<T, Shape: ToTypename> ToTypename for TypedValue<T, Shape> {
    fn to_typename() -> crate::Type {
        Shape::to_typename()
    }
}

impl<T, Shape> From<T> for TypedValue<T, Shape> {
    fn from(value: T) -> Self {
        Self(value, PhantomData)
    }
}

impl<T, Shape> TypedValue<T, Shape> {
    /// Recover the original value without conversion.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: Clone, Shape> Clone for TypedValue<T, Shape> {
    fn clone(&self) -> Self {
        Self::from(self.0.clone())
    }
}

impl<T, Shape> Deref for TypedValue<T, Shape> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: FromLua, Shape> FromLua for TypedValue<T, Shape> {
    #[inline]
    fn from_lua(value: Value, lua: &Lua) -> Result<Self> {
        T::from_lua(value, lua).map(Self::from)
    }
}

impl<T: IntoLua, Shape> IntoLua for TypedValue<T, Shape> {
    #[inline]
    fn into_lua(self, lua: &Lua) -> Result<Value> {
        self.0.into_lua(lua)
    }
}

/// A short-lived view of a VM for a single registration pass.
/// The functions themselves are unwrapped mlua callbacks.
pub struct Bindings<'a> {
    lua: &'a Lua,
    // Keep handles alive until the export table is inspected. No VM pointers
    // or type metadata survive the registration pass.
    signatures: RefCell<Vec<(Function, String)>>,
}

impl Deref for Bindings<'_> {
    type Target = Lua;
    fn deref(&self) -> &Lua {
        self.lua
    }
}

impl<'a> Bindings<'a> {
    /// Begin collecting signatures without modifying globals or app data.
    pub fn new(lua: &'a Lua) -> Self {
        Self {
            lua,
            signatures: RefCell::default(),
        }
    }

    fn record<A: TealMultiValue, R: TealMultiValue>(&self, f: Function) -> Result<Function> {
        let signature = render_function::<A, R>().map_err(Error::runtime)?;
        self.signatures.borrow_mut().push((f.clone(), signature));
        Ok(f)
    }

    /// As in mlua, with parameter and result types inferred from the callback.
    pub fn create_function<F, A, R>(&self, f: F) -> Result<Function>
    where
        F: Fn(&Lua, A) -> Result<R> + MaybeSend + 'static,
        A: FromLuaMulti + TealMultiValue,
        R: IntoLuaMulti + TealMultiValue,
    {
        self.record::<A, R>(self.lua.create_function(f)?)
    }

    /// Mutable counterpart of [Self::create_function].
    pub fn create_function_mut<F, A, R>(&self, f: F) -> Result<Function>
    where
        F: FnMut(&Lua, A) -> Result<R> + MaybeSend + 'static,
        A: FromLuaMulti + TealMultiValue,
        R: IntoLuaMulti + TealMultiValue,
    {
        self.record::<A, R>(self.lua.create_function_mut(f)?)
    }

    /// Find a signature by function identity, including re-exports and aliases.
    pub fn signature(&self, function: &Function) -> Option<String> {
        self.signatures
            .borrow()
            .iter()
            .find(|(f, _)| f == function)
            .map(|(_, ty)| ty.clone())
    }
}

/// Luau metadata for an opaque or method-bearing userdata type.
pub trait DeclareUserData: ToTypename + Sized {
    /// Register the same methods as the runtime.
    fn describe(methods: &mut Methods<Self>);

    /// Emit an extern type derived from the host's opaque `userdata` type.
    fn declaration() -> Result<String> {
        let mut methods = Methods::new();
        Self::describe(&mut methods);
        methods.declaration_extending("userdata")
    }
}

/// Implement [ToTypename] and [DeclareUserData] for an existing mlua binding.
/// Share the method body with runtime registration. Omit it for an opaque type.
///
/// ```
/// use tealr::bindings::DeclareUserData;
/// struct Counter(u32);
/// macro_rules! register {
///     (|$m:ident| $body:block) => {
///         impl mlua::UserData for Counter {
///             fn add_methods<M: mlua::UserDataMethods<Self>>($m: &mut M) $body
///         }
///         tealr::declare_userdata!(Counter, "Counter", |$m| $body);
///     };
/// }
/// register!(|methods| { methods.add_method("value", |_, this, ()| Ok(this.0)); });
/// assert!(Counter::declaration()?.contains("value: (self: Counter) -> number"));
/// # mlua::Result::Ok(())
/// ```
#[macro_export]
macro_rules! declare_userdata {
    ($ty:ty, $name:expr $(,)?) => {
        $crate::declare_userdata!($ty, $name, |_methods| {});
    };
    ($ty:ty, $name:expr, |$methods:ident| $body:block $(,)?) => {
        impl $crate::ToTypename for $ty {
            fn to_typename() -> $crate::Type {
                $crate::Type::new_single($name, $crate::KindOfType::External)
            }
        }
        impl $crate::bindings::DeclareUserData for $ty {
            fn describe($methods: &mut $crate::bindings::Methods<Self>) $body
        }
    };
}

/// Collect a userdata API in a tooling pass. The callbacks have the same bounds
/// as mlua's registration methods, plus type metadata. No callback is retained.
pub struct Methods<T: ToTypename> {
    methods: Vec<ExportedFunction>,
    marker: PhantomData<fn() -> T>,
}

impl<T: ToTypename> Default for Methods<T> {
    fn default() -> Self {
        Self {
            methods: Vec::new(),
            marker: PhantomData,
        }
    }
}

impl<T: ToTypename> Methods<T> {
    /// Begin collecting methods for a named userdata type.
    pub fn new() -> Self {
        Self::default()
    }

    fn record<A: TealMultiValue, R: TealMultiValue>(&mut self, name: String) {
        self.methods.push(ExportedFunction::new::<A, R, _>(
            name,
            false,
            Some(T::to_typename()),
        ));
    }

    /// Infer the argument and result types of a shared method.
    pub fn add_method<M, A, R>(&mut self, name: impl Into<String>, _method: M)
    where
        M: Fn(&Lua, &T, A) -> Result<R> + MaybeSend + 'static,
        A: FromLuaMulti + TealMultiValue,
        R: IntoLuaMulti + TealMultiValue,
    {
        self.record::<A, R>(name.into());
    }

    /// Infer the argument and result types of a mutable method.
    pub fn add_method_mut<M, A, R>(&mut self, name: impl Into<String>, _method: M)
    where
        M: FnMut(&Lua, &mut T, A) -> Result<R> + MaybeSend + 'static,
        A: FromLuaMulti + TealMultiValue,
        R: IntoLuaMulti + TealMultiValue,
    {
        self.record::<A, R>(name.into());
    }

    /// Emit a standalone Luau extern type.
    pub fn declaration(&self) -> Result<String> {
        self.render(None)
    }

    /// Emit a Luau extern type inheriting from an existing extern type.
    pub fn declaration_extending(&self, parent: &str) -> Result<String> {
        self.render(Some(parent))
    }

    fn render(&self, parent: Option<&str>) -> Result<String> {
        let name = render_type(&T::to_typename()).map_err(Error::runtime)?;
        let mut out = format!(
            "declare extern type {}",
            identifier(&name).map_err(Error::runtime)?
        );
        if let Some(parent) = parent {
            write!(out, " extends {}", identifier(parent).map_err(Error::runtime)?).unwrap();
        }
        out.push_str(" with\n");
        for method in &self.methods {
            let key = method.name.to_string();
            let signature = render_type(&method.into_type()).map_err(Error::runtime)?;
            writeln!(
                out,
                "    read {}: {signature}",
                identifier(&key).map_err(Error::runtime)?
            )
            .unwrap();
        }
        out.push_str("end\n");
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userdata_signatures_include_receiver_without_running_methods() -> Result<()> {
        struct Handle;
        crate::declare_userdata!(Handle, concat!("Native", "Handle"));
        assert_eq!(
            <Handle as DeclareUserData>::declaration()?,
            "declare extern type NativeHandle extends userdata with\nend\n"
        );
        struct Counter(u32);
        crate::declare_userdata!(Counter, "Counter", |methods| {
            methods.add_method("value", |_, this, ()| Ok(this.0));
            methods.add_method_mut("set", |_, this, value: Option<u32>| {
                this.0 = value.unwrap_or_default();
                Ok(())
            });
            methods.add_method("echo", |_, _, values: Vec<u32>| Ok(values));
        });
        let mut methods = Methods::<Counter>::new();
        Counter::describe(&mut methods);
        let body = concat!(
            " with\n",
            "    read value: (self: Counter) -> number\n",
            "    read set: (self: Counter, number?) -> ()\n",
            "    read echo: (self: Counter, {read number}) -> {number}\n",
            "end\n"
        );
        assert_eq!(
            methods.declaration()?,
            format!("declare extern type Counter{body}")
        );
        assert_eq!(
            <Counter as DeclareUserData>::declaration()?,
            format!("declare extern type Counter extends userdata{body}")
        );
        assert!(methods.declaration_extending("bad name").is_err());
        Ok(())
    }

    #[test]
    fn callbacks_outlive_registration() -> Result<()> {
        let lua = Lua::new();
        let bindings = Bindings::new(&lua);
        let mut count = 0;
        let step = bindings.create_function_mut(move |_, n: u32| {
            count += n;
            Ok((count, count > 2))
        })?;
        let other = bindings.create_function(|_, ()| Ok(()))?;
        assert_eq!(
            bindings.signature(&step.clone()).unwrap(),
            "(number) -> (number, boolean)"
        );
        assert_eq!(bindings.signature(&other).unwrap(), "() -> ()");
        assert_eq!(bindings.signature(&lua.create_function(|_, ()| Ok(()))?), None);
        drop(bindings);
        assert_eq!(step.call::<(u32, bool)>(2)?, (2, false));
        assert_eq!(step.call::<(u32, bool)>(1)?, (3, true));
        Ok(())
    }
}
