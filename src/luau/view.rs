//! Reading values where they lie on the VM's stack.

use std::marker::PhantomData;
use std::os::raw::{c_int, c_void};

use crate::error::Result;
use crate::state::{Lua, RawLua};
use crate::table::Table;
use crate::traits::IntoLua;
use crate::types::Integer;
use crate::util::{StackGuard, check_stack};
use crate::value::Value;
use crate::vector::Vector;

/// What a [`View`] looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewKind {
    /// `nil`
    Nil,
    /// `true` or `false`
    Boolean,
    /// A pointer without a type
    LightUserData,
    /// A number, with or without a fractional part
    Number,
    /// A vector of single precision numbers
    Vector,
    /// A string of bytes
    String,
    /// A table
    Table,
    /// A Luau buffer
    Buffer,
    /// A function, a thread, a userdata
    Other,
}

/// A value that is borrowed from the stack of the VM.
///
/// Reading a table through handles creates a reference for each table, string or buffer in it
/// and a copy for each key. A view creates nothing. It exists only within the function that
/// [`Lua::view`] or [`Table::view`] calls, and all reads are raw: no metamethod runs.
///
/// Views do not run scripts and do not allocate in the VM. The function may still use other
/// handles of the same Lua instance, call scripts and look at further values with `view`: every
/// level of views has a stack of its own. If it changes a table while a cursor walks over it, the
/// cursor may skip entries or meet them twice, as `next` does.
///
/// # Examples
///
/// ```
/// # use mlua::{Lua, Result, Table};
/// # fn main() -> Result<()> {
/// let lua = Lua::new();
/// let points: Table = lua.load("{ {x = 1, y = 2}, {x = 3, y = 4} }").eval()?;
/// let mut sum = 0.0;
/// points.view(|mut points| {
///     let mut items = points.items()?;
///     while let Some(mut point) = items.next() {
///         let mut fields = point.entries()?;
///         while fields.advance() {
///             if fields.key().as_bytes() == Some(b"y") {
///                 sum += fields.value().as_number().unwrap_or(0.0);
///             }
///         }
///     }
///     Ok::<_, mlua::Error>(())
/// })??;
/// assert_eq!(sum, 6.0);
/// # Ok(())
/// # }
/// ```
///
/// An element cannot be kept while its cursor goes on:
///
/// ```compile_fail
/// # let lua = mlua::Lua::new();
/// lua.create_table().unwrap().view(|mut table| {
///     let mut items = table.items().unwrap();
///     let first = items.next();
///     let second = items.next();
///     first.unwrap().is_nil();
/// });
/// ```
pub struct View<'a> {
    lua: &'a RawLua,
    state: *mut ffi::lua_State,
    index: c_int,
    // A child borrows its cursor mutably, and a cursor its view: what lies higher on the stack
    // is gone before anything below it moves.
    _marker: PhantomData<&'a mut ()>,
}

// The stack that the views of one call lie on. No script and no callback ever runs on it, so
// nothing moves it. A call within a call has the next one: whatever is done there with the views
// of the outer call, the stacks do not meet.
struct ViewStack<'a> {
    lua: &'a RawLua,
    state: *mut ffi::lua_State,
}

impl<'a> ViewStack<'a> {
    unsafe fn new(lua: &'a RawLua) -> Result<Self> {
        let extra = lua.extra();
        let level = (*extra).view_level;
        // Short borrows: the VM is called in between.
        let known = (&(*extra).view_threads).get(level).copied();
        let state = if let Some(state) = known {
            state
        } else {
            let state = lua.state();
            let _sg = StackGuard::new(state);
            check_stack(state, 3)?;
            // This is no coroutine of the user, nobody has to hear of it.
            let callbacks = ffi::lua_callbacks(lua.main_state());
            let userthread = (*callbacks).userthread.take();
            let thread = protect_lua!(state, 0, 0, |state| {
                let thread = ffi::lua_newthread(state);
                ffi::luaL_ref(state, ffi::LUA_REGISTRYINDEX);
                thread
            });
            (*callbacks).userthread = userthread;
            let thread = thread?;
            (&mut (*extra).view_threads).push(thread);
            thread
        };
        (*extra).view_level += 1;
        Ok(ViewStack { lua, state })
    }
}

impl Drop for ViewStack<'_> {
    fn drop(&mut self) {
        unsafe {
            ffi::lua_settop(self.state, 0);
            (*self.lua.extra()).view_level -= 1;
        }
    }
}

impl Lua {
    /// Calls the function with a borrowed [`View`] of the value.
    pub fn view<R>(&self, value: impl IntoLua, f: impl FnOnce(View<'_>) -> R) -> Result<R> {
        let lua = self.lock();
        let state = lua.state();
        unsafe {
            {
                let _sg = StackGuard::new(state);
                check_stack(state, 2)?;
                value.push_into_stack(&lua)?;
                let stack = ViewStack::new(&lua)?;
                ffi::lua_xpush(state, stack.state, -1);
                // Out of the braces with it, the value lies safe on its own stack.
                stack
            }
            .lend(f)
        }
    }
}

impl Table {
    /// Calls the function with a borrowed [`View`] of this table.
    ///
    /// See [`View`] for an example.
    pub fn view<R>(&self, f: impl FnOnce(View<'_>) -> R) -> Result<R> {
        let lua = self.0.lua.lock();
        unsafe {
            let stack = ViewStack::new(&lua)?;
            ffi::lua_xpush(lua.ref_thread(), stack.state, self.0.index);
            stack.lend(f)
        }
    }
}

impl ViewStack<'_> {
    fn lend<R>(self, f: impl FnOnce(View<'_>) -> R) -> Result<R> {
        Ok(f(View::new(self.lua, self.state, 1)))
    }
}

// SAFETY of the calls below: `index` lies below the top of a stack that only the views of one call
// use, for as long as the view exists. None of these functions raises an error once the stack has
// the room, runs a script or collects garbage.
impl<'a> View<'a> {
    #[inline(always)]
    fn new(lua: &'a RawLua, state: *mut ffi::lua_State, index: c_int) -> Self {
        View {
            lua,
            state,
            index,
            _marker: PhantomData,
        }
    }

    #[inline(always)]
    fn lua_type(&self) -> c_int {
        unsafe { ffi::lua_type(self.state, self.index) }
    }

    /// Returns what kind of value this is.
    #[inline]
    pub fn kind(&self) -> ViewKind {
        match self.lua_type() {
            ffi::LUA_TNIL => ViewKind::Nil,
            ffi::LUA_TBOOLEAN => ViewKind::Boolean,
            ffi::LUA_TLIGHTUSERDATA => ViewKind::LightUserData,
            ffi::LUA_TNUMBER => ViewKind::Number,
            ffi::LUA_TVECTOR => ViewKind::Vector,
            ffi::LUA_TSTRING => ViewKind::String,
            ffi::LUA_TTABLE => ViewKind::Table,
            ffi::LUA_TBUFFER => ViewKind::Buffer,
            _ => ViewKind::Other,
        }
    }

    /// Returns `true` for `nil`.
    #[inline]
    pub fn is_nil(&self) -> bool {
        self.lua_type() == ffi::LUA_TNIL
    }

    /// Returns the value if it is a boolean.
    #[inline]
    pub fn as_boolean(&self) -> Option<bool> {
        (self.lua_type() == ffi::LUA_TBOOLEAN)
            .then(|| unsafe { ffi::lua_toboolean(self.state, self.index) != 0 })
    }

    /// Returns the value if it is a number. A string is not converted.
    #[inline]
    pub fn as_number(&self) -> Option<f64> {
        (self.lua_type() == ffi::LUA_TNUMBER).then(|| unsafe { ffi::lua_tonumber(self.state, self.index) })
    }

    /// Returns the value if it is a number that [`Value`] holds as an integer: one without a
    /// fractional part, in the range of the type.
    #[inline]
    pub fn as_integer(&self) -> Option<Integer> {
        unsafe {
            if self.lua_type() != ffi::LUA_TNUMBER || ffi::lua_isinteger(self.state, self.index) == 0 {
                return None;
            }
            Some(ffi::lua_tointeger(self.state, self.index))
        }
    }

    /// Returns the pointer if it is a light userdata.
    #[inline]
    pub fn as_light_userdata(&self) -> Option<*mut c_void> {
        (self.lua_type() == ffi::LUA_TLIGHTUSERDATA)
            .then(|| unsafe { ffi::lua_touserdata(self.state, self.index) })
    }

    /// Returns the value if it is a vector.
    #[inline]
    pub fn as_vector(&self) -> Option<Vector> {
        if self.lua_type() != ffi::LUA_TVECTOR {
            return None;
        }
        let v = unsafe { ffi::lua_tovector(self.state, self.index) };
        Some(Vector(std::array::from_fn(|i| unsafe { *v.add(i) })))
    }

    /// Returns the bytes if it is a string. A number is not converted.
    #[inline]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        // Other types would be converted in their place.
        if self.lua_type() != ffi::LUA_TSTRING {
            return None;
        }
        unsafe {
            let mut len = 0;
            let data = ffi::lua_tolstring(self.state, self.index, &mut len);
            Some(std::slice::from_raw_parts(data as *const u8, len))
        }
    }

    /// Returns the text if it is a string of valid UTF-8.
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        self.as_bytes().and_then(|bytes| std::str::from_utf8(bytes).ok())
    }

    #[inline]
    fn raw_buffer(&self) -> Option<(*const u8, usize)> {
        if self.lua_type() != ffi::LUA_TBUFFER {
            return None;
        }
        let mut len = 0;
        let data = unsafe { ffi::lua_tobuffer(self.state, self.index, &mut len) };
        Some((data as *const u8, len))
    }

    /// Returns the length of a table by `#`, without its metamethod, or the size in bytes of a
    /// string or a buffer. Zero for everything else.
    #[inline]
    pub fn raw_len(&self) -> usize {
        match self.lua_type() {
            ffi::LUA_TTABLE | ffi::LUA_TSTRING | ffi::LUA_TBUFFER => unsafe {
                ffi::lua_objlen(self.state, self.index)
            },
            _ => 0,
        }
    }

    /// Copies bytes of a buffer from the given offset on.
    ///
    /// Returns `false`, and copies nothing, if this is no buffer or the range goes past its end.
    #[inline]
    pub fn read_buffer(&self, offset: usize, bytes: &mut [u8]) -> bool {
        let Some((data, len)) = self.raw_buffer() else {
            return false;
        };
        if offset > len || bytes.len() > len - offset {
            return false;
        }
        // The destination is exclusive, so it cannot be the memory of the buffer.
        unsafe { std::ptr::copy_nonoverlapping(data.add(offset), bytes.as_mut_ptr(), bytes.len()) };
        true
    }

    /// Returns the bytes of a buffer without a copy.
    ///
    /// # Safety
    ///
    /// Nothing may write to the buffer while the slice exists, no script and no other handle.
    #[inline]
    pub unsafe fn as_buffer(&self) -> Option<&[u8]> {
        self.raw_buffer().map(|(data, len)| match len {
            0 => &[][..],
            _ => unsafe { std::slice::from_raw_parts(data, len) },
        })
    }

    /// Returns a handle to the value, which may outlive the view.
    pub fn to_value(&self) -> Result<Value> {
        let state = self.lua.state();
        unsafe {
            let _sg = StackGuard::new(state);
            check_stack(state, 1)?;
            ffi::lua_xpush(self.state, state, self.index);
            self.lua.try_stack_value(-1, None)
        }
    }

    /// Goes over all entries of a table, in the order of `next`.
    ///
    /// Any other value has none.
    #[inline]
    pub fn entries(&mut self) -> Result<Entries<'_>> {
        unsafe { check_stack(self.state, 4)? };
        Ok(Entries {
            lua: self.lua,
            state: self.state,
            table: self.index,
            top: unsafe { ffi::lua_gettop(self.state) },
            iter: if self.lua_type() == ffi::LUA_TTABLE { 0 } else { -1 },
            _marker: PhantomData,
        })
    }

    /// Goes over the elements 1 to [`raw_len`] of a table, holes included.
    ///
    /// Any other value has none.
    ///
    /// [`raw_len`]: View::raw_len
    #[inline]
    pub fn items(&mut self) -> Result<Items<'_>> {
        unsafe { check_stack(self.state, 4)? };
        let is_table = self.lua_type() == ffi::LUA_TTABLE;
        Ok(Items {
            lua: self.lua,
            state: self.state,
            table: self.index,
            top: unsafe { ffi::lua_gettop(self.state) },
            next: 1,
            len: if is_table { self.raw_len() } else { 0 },
            _marker: PhantomData,
        })
    }
}

/// Cursor over the entries of a table, see [`View::entries`].
pub struct Entries<'a> {
    lua: &'a RawLua,
    state: *mut ffi::lua_State,
    table: c_int,
    // The key of the present entry lies one above, its value two.
    top: c_int,
    // Negative once there is no entry any more.
    iter: c_int,
    _marker: PhantomData<&'a mut ()>,
}

impl Entries<'_> {
    /// Goes to the next entry, or to the first. Returns `false` when there is none.
    #[inline]
    pub fn advance(&mut self) -> bool {
        unsafe {
            ffi::lua_settop(self.state, self.top);
            if self.iter >= 0 {
                self.iter = ffi::lua_rawiter(self.state, self.table, self.iter);
            }
            if self.iter < 0 {
                // `key` and `value` have to find something.
                ffi::lua_settop(self.state, self.top + 2);
            }
        }
        self.iter >= 0
    }

    /// Returns the key of the present entry, `nil` if there is none.
    #[inline]
    pub fn key(&mut self) -> View<'_> {
        self.at(1)
    }

    /// Returns the value of the present entry, `nil` if there is none.
    #[inline]
    pub fn value(&mut self) -> View<'_> {
        self.at(2)
    }

    #[inline]
    fn at(&mut self, offset: c_int) -> View<'_> {
        unsafe {
            // Before the first `advance`.
            if ffi::lua_gettop(self.state) < self.top + 2 {
                ffi::lua_settop(self.state, self.top + 2);
            }
        }
        View::new(self.lua, self.state, self.top + offset)
    }
}

impl Drop for Entries<'_> {
    #[inline]
    fn drop(&mut self) {
        unsafe { ffi::lua_settop(self.state, self.top) };
    }
}

/// Cursor over the elements of a table, see [`View::items`].
pub struct Items<'a> {
    lua: &'a RawLua,
    state: *mut ffi::lua_State,
    table: c_int,
    top: c_int,
    next: usize,
    len: usize,
    _marker: PhantomData<&'a mut ()>,
}

impl Items<'_> {
    /// Returns the next element. A hole in the table is a `nil`.
    // Not an iterator: an element borrows the cursor.
    #[allow(clippy::should_implement_trait)]
    #[inline]
    pub fn next(&mut self) -> Option<View<'_>> {
        if self.next > self.len {
            return None;
        }
        unsafe {
            ffi::lua_settop(self.state, self.top);
            ffi::lua_rawgeti(self.state, self.table, self.next as ffi::lua_Integer);
        }
        self.next += 1;
        Some(View::new(self.lua, self.state, self.top + 1))
    }

    /// Returns how many elements are left.
    #[inline]
    pub fn remaining(&self) -> usize {
        self.len + 1 - self.next
    }
}

impl Drop for Items<'_> {
    #[inline]
    fn drop(&mut self) {
        unsafe { ffi::lua_settop(self.state, self.top) };
    }
}
