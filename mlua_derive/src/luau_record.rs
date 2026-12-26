//! Metadata only. Neither userdata nor a second serde implementation is needed.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, LitStr, Meta, Result, Token, Type, ext::IdentExt,
    punctuated::Punctuated,
};

#[derive(Default)]
struct Options {
    name: Option<String>,
    optional: bool,
    skip: bool,
    as_type: Option<Type>,
}

fn literal(meta: &Meta) -> Result<LitStr> {
    syn::parse2(quote::ToTokens::to_token_stream(
        &meta.require_name_value()?.value,
    ))
}

fn options(attrs: &[Attribute], container: bool) -> Result<Options> {
    let mut result = Options::default();
    for attr in attrs {
        let serde = attr.path().is_ident("serde");
        if !serde && !attr.path().is_ident("luau") {
            continue;
        }
        let items = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
        for item in items {
            let key = item.path();
            if !serde && key.is_ident("name") {
                result.name = Some(literal(&item)?.value());
            } else if serde && key.is_ident("rename") {
                result.name.get_or_insert(literal(&item)?.value());
            } else if serde && key.is_ident("default")
                || !container && serde && key.is_ident("skip_serializing_if")
                || !serde && key.is_ident("optional")
            {
                result.optional = true;
            } else if !container && key.is_ident("skip") {
                result.skip = true;
            } else if !container && !serde && key.is_ident("as_type") {
                result.as_type = Some(literal(&item)?.parse()?);
            } else if serde && (key.is_ident("deny_unknown_fields") || key.is_ident("alias")) {
                // Neither changes the canonical field names.
            } else {
                return Err(Error::new_spanned(item, "unsupported Luau record attribute"));
            }
        }
    }
    Ok(result)
}

pub(super) fn expand(input: DeriveInput) -> Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(
            input.generics,
            "LuauRecord needs a concrete struct",
        ));
    }
    let Data::Struct(body) = input.data else {
        return Err(Error::new_spanned(input.ident, "LuauRecord needs a struct"));
    };
    let Fields::Named(fields) = body.fields else {
        return Err(Error::new_spanned(body.fields, "LuauRecord needs named fields"));
    };
    let record = options(&input.attrs, true)?;
    let ident = input.ident;
    let name = record.name.unwrap_or_else(|| ident.unraw().to_string());
    let mut members = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for field in fields.named {
        let settings = options(&field.attrs, false)?;
        if settings.skip {
            continue;
        }
        let key = field.ident.unwrap();
        let label = settings.name.unwrap_or_else(|| key.unraw().to_string());
        if !names.insert(label.clone()) {
            return Err(Error::new_spanned(key, "duplicate Luau field name"));
        }
        let ty = settings.as_type.unwrap_or(field.ty);
        let optional = record.optional || settings.optional;
        members.push(quote! {
            record.fields.push(::tealr::luau::field::<#ty>(#label, #optional));
        });
    }
    Ok(quote! {
        impl ::tealr::ToTypename for #ident {
            fn to_typename() -> ::tealr::Type {
                ::tealr::Type::new_single(#name, ::tealr::KindOfType::External)
            }
        }
        impl ::tealr::TypeBody for #ident {
            fn get_type_body() -> ::tealr::TypeGenerator {
                let mut record = ::tealr::RecordGenerator::new::<Self>(false);
                #(#members)*
                record.into()
            }
        }
    })
}
