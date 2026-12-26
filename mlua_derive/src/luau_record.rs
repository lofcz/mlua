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
    rename_all: Option<LitStr>,
    optional: bool,
    defaulted: bool,
    skip_serializing_if: bool,
    deny_unknown_fields: bool,
    output: bool,
    skip: bool,
    as_type: Option<Type>,
}

// Serde field names start in snake_case. A field-level name always wins.
fn field_name(rule: Option<&LitStr>, name: String) -> Result<String> {
    let Some(rule) = rule else { return Ok(name) };
    let case = rule.value();
    Ok(match case.as_str() {
        "lowercase" | "snake_case" => name,
        "UPPERCASE" | "SCREAMING_SNAKE_CASE" => name.to_ascii_uppercase(),
        "kebab-case" => name.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => name.replace('_', "-").to_ascii_uppercase(),
        "PascalCase" | "camelCase" => {
            let mut out = String::new();
            let mut upper = true;
            for c in name.chars() {
                if c == '_' {
                    upper = true;
                    continue;
                }
                out.push(if upper { c.to_ascii_uppercase() } else { c });
                upper = false;
            }
            if case == "camelCase" {
                if let Some(first) = out.get_mut(..1) {
                    first.make_ascii_lowercase();
                }
            }
            out
        }
        _ => return Err(Error::new_spanned(rule, "unknown serde field convention")),
    })
}

fn literal(meta: &Meta) -> Result<LitStr> {
    syn::parse2(quote::ToTokens::to_token_stream(
        &meta.require_name_value()?.value,
    ))
}

// Unlike struct fields, Serde starts with a PascalCase identifier for a variant.
fn variant_name(rule: Option<&LitStr>, mut name: String) -> Result<String> {
    let Some(rule) = rule else { return Ok(name) };
    let case = rule.value();
    Ok(match case.as_str() {
        "PascalCase" => name,
        "lowercase" => name.to_ascii_lowercase(),
        "UPPERCASE" => name.to_ascii_uppercase(),
        "camelCase" => {
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_lowercase();
            }
            name
        }
        "snake_case" | "SCREAMING_SNAKE_CASE" | "kebab-case" | "SCREAMING-KEBAB-CASE" => {
            let separator = if case.contains('-') { '-' } else { '_' };
            let mut out = String::new();
            for c in name.chars() {
                if !out.is_empty() && c.is_uppercase() {
                    out.push(separator);
                }
                out.push(if case.starts_with("SCREAMING") {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                });
            }
            out
        }
        _ => return Err(Error::new_spanned(rule, "unknown serde variant convention")),
    })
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
            } else if container && serde && key.is_ident("rename_all") {
                result.rename_all = Some(literal(&item)?);
            } else if container && !serde && key.is_ident("output") {
                result.output = true;
            } else if serde && key.is_ident("default") {
                result.defaulted = true;
            } else if !container && serde && key.is_ident("skip_serializing_if") {
                result.skip_serializing_if = true;
            } else if !serde && key.is_ident("optional") {
                result.optional = true;
            } else if !container && key.is_ident("skip") {
                result.skip = true;
            } else if !container && !serde && key.is_ident("as_type") {
                result.as_type = Some(literal(&item)?.parse()?);
            } else if container && serde && key.is_ident("deny_unknown_fields") {
                result.deny_unknown_fields = true;
            } else if serde && key.is_ident("alias") {
                // Luau authors use canonical names even if older data used aliases.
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
        let label = match settings.name {
            Some(label) => label,
            None => field_name(record.rename_all.as_ref(), key.unraw().to_string())?,
        };
        if !names.insert(label.clone()) {
            return Err(Error::new_spanned(key, "duplicate Luau field name"));
        }
        let ty = settings.as_type.unwrap_or(field.ty);
        // Defaults admit missing input. Conditional serialization only affects output.
        let optional = record.optional
            || settings.optional
            || if record.output {
                settings.skip_serializing_if
            } else {
                record.defaulted || settings.defaulted
            };
        members.push(quote! {
            record.fields.push(::tealr::luau::field::<#ty>(#label, #optional));
        });
    }
    let closed = record.deny_unknown_fields && !record.output;
    definition(
        ident,
        name,
        quote! {
            let mut record = ::tealr::RecordGenerator::new::<Self>(false);
            record.luau_deny_unknown_fields = #closed;
            #(#members)*
            record.into()
        },
    )
}

pub(super) fn expand_enum(input: DeriveInput) -> Result<TokenStream> {
    let Data::Enum(body) = input.data else {
        return Err(Error::new_spanned(input.ident, "LuauEnum needs an enum"));
    };
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(
            input.generics,
            "LuauEnum needs a concrete enum",
        ));
    }
    let record = options(&input.attrs, true)?;
    let ident = input.ident;
    let name = record.name.unwrap_or_else(|| ident.unraw().to_string());
    let mut labels = Vec::new();
    for variant in body.variants {
        let settings = options(&variant.attrs, false)?;
        if settings.skip {
            continue;
        }
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new_spanned(variant.fields, "LuauEnum needs unit variants"));
        }
        if settings.as_type.is_some()
            || settings.optional
            || settings.defaulted
            || settings.skip_serializing_if
        {
            return Err(Error::new_spanned(variant.ident, "expected a string variant"));
        }
        let label = match settings.name {
            Some(label) => label,
            None => variant_name(record.rename_all.as_ref(), variant.ident.unraw().to_string())?,
        };
        if labels.contains(&label) {
            return Err(Error::new_spanned(variant.ident, "duplicate Luau variant name"));
        }
        labels.push(label);
    }
    if labels.is_empty() {
        return Err(Error::new_spanned(ident, "LuauEnum needs at least one variant"));
    }
    definition(
        ident,
        name,
        quote! {
            let mut values = ::tealr::EnumGenerator::new::<Self>();
            #(values.variants.push(::std::borrow::Cow::Borrowed(#labels).into());)*
            values.into()
        },
    )
}

fn definition(ident: syn::Ident, name: String, body: TokenStream) -> Result<TokenStream> {
    Ok(quote! {
        impl ::tealr::ToTypename for #ident {
            fn to_typename() -> ::tealr::Type {
                ::tealr::Type::new_single(#name, ::tealr::KindOfType::External)
            }
        }
        impl ::tealr::TypeBody for #ident {
            fn get_type_body() -> ::tealr::TypeGenerator {
                #body
            }
        }
    })
}
