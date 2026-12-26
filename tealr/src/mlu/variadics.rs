use crate::ToTypename;

// Untyped mlua multi-values are a pack of arbitrary values, including an empty pack.
impl ToTypename for mlua::MultiValue {
    fn to_typename() -> crate::Type {
        mlua::Variadic::<mlua::Value>::to_typename()
    }

    fn to_function_param() -> Vec<crate::FunctionParam> {
        mlua::Variadic::<mlua::Value>::to_function_param()
    }
}

impl<T: ToTypename> ToTypename for mlua::Variadic<T> {
    fn to_typename() -> crate::Type {
        crate::Type::Variadic(Box::new(T::to_typename()))
    }
    #[cfg(feature = "mlua_luau")]
    fn luau_input() -> Option<crate::Type> {
        Some(crate::Type::Variadic(Box::new(T::luau_input()?)))
    }
    fn to_function_param() -> Vec<crate::FunctionParam> {
        vec![crate::FunctionParam {
            param_name: Some(crate::Name::from("...")),
            ty: Self::to_typename(),
        }]
    }
}
