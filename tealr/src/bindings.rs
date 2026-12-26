//! Collect signatures while installing an ordinary mlua module in a tooling VM.
//! Use a type alias to `mlua::Lua` instead in builds that don't need metadata.

use crate::{luau::render_function, TealMultiValue};
use mlua::{Error, FromLuaMulti, Function, IntoLuaMulti, Lua, MaybeSend, Result};
use std::{cell::RefCell, ops::Deref};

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

#[cfg(test)]
mod tests {
    use super::*;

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
