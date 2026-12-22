//! `#[get]` and `#[post]`: a struct whose fields are everything a request to one path says. A field the path names is
//! read from it; the rest are the query of a GET, or the form of a POST.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::ext::IdentExt as _;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Error, Expr, Field, Fields, Ident, ItemStruct, LitStr, Meta, Result, Token, Type,
    Visibility, parse_quote,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Method {
    Get,
    Post,
}

/// A path in the pieces that write it: what is fixed, and the names between.
struct Path {
    fixed: Vec<String>,
    params: Vec<String>,
}

/// The struct's fields by where they are read from.
struct Shape {
    /// In the order the path gives them, which is the order `at` takes them in.
    params: Vec<(Ident, Type)>,
    /// The others, each with the expression that makes its default.
    rest: Vec<(Ident, Type, TokenStream)>,
    /// A function for each `#[default(…)]`, which serde calls by name.
    defaults: Vec<TokenStream>,
}

pub fn expand(method: Method, path: &LitStr, mut item: ItemStruct) -> Result<TokenStream> {
    if !item.generics.params.is_empty() {
        return Err(Error::new_spanned(
            &item.generics,
            "a route is a plain struct: its fields own what the address says",
        ));
    }
    let Path { fixed, params } = parse(path)?;
    let shape = shape(method, path, &params, &mut item)?;

    let keys = shape
        .rest
        .iter()
        .map(|(ident, ..)| ident.unraw().to_string());
    let (filter, derives, own) = match method {
        Method::Get => (
            quote!(GET),
            quote!(
                ::core::clone::Clone,
                ::askamastar::__private::serde::Serialize,
            ),
            address(path, &fixed, &shape, &item),
        ),
        Method::Post => (quote!(POST), quote!(), action(path, &fixed, &shape, &item)),
    };
    let extract = extract(
        &item,
        &shape,
        method == Method::Post && !shape.rest.is_empty(),
    );
    // serde reads a unit struct from nothing alone, and an address may carry a query nobody asked for.
    if matches!(item.fields, Fields::Unit) {
        item.fields = Fields::Named(parse_quote!({}));
        item.semi_token = None;
    }
    let name = &item.ident;
    Ok(quote! {
        #[derive(#derives ::askamastar::__private::serde::Deserialize)]
        #[serde(crate = "::askamastar::__private::serde")]
        #item

        impl ::askamastar::Route for #name {
            const PATH: &'static str = #path;
            const METHOD: ::askamastar::__private::axum::routing::MethodFilter =
                ::askamastar::__private::axum::routing::MethodFilter::#filter;
            const KEYS: &'static [&'static str] = &[#(#keys),*];
        }

        #own
        #extract
    })
}

fn shape(method: Method, path: &LitStr, params: &[String], item: &mut ItemStruct) -> Result<Shape> {
    let name = &item.ident;
    let mut shape = Shape {
        params: Vec::new(),
        rest: Vec::new(),
        defaults: Vec::new(),
    };
    refuse_renames(&item.attrs)?;
    if let Fields::Unnamed(fields) = &item.fields {
        return Err(Error::new_spanned(
            fields,
            "a route's fields are named, as the address names them",
        ));
    }
    for field in &mut item.fields {
        refuse_renames(&field.attrs)?;
        let default = take_default(field)?;
        let ident = field.ident.clone().expect("the fields are named");
        let ty = field.ty.clone();
        if ident == "at" {
            let why = "`at` is the function that makes the address, so no field can have its name";
            return Err(Error::new_spanned(ident, why));
        }
        let is_param = params.contains(&ident.unraw().to_string());
        let methods = ["link", "form", "live_form", "redirect"];
        if method == Method::Get && !is_param && methods.iter().any(|name| ident == name) {
            let why = format!(
                "`{ident}` is a method every address has, and a field of its search would hide it"
            );
            return Err(Error::new_spanned(ident, why));
        }
        if method == Method::Get && is_one_of(&ty, &["HashSet"]) {
            let why =
                "a `HashSet` is in no order, so a page would have many addresses: use a `BTreeSet`";
            return Err(Error::new_spanned(ty, why));
        }
        if is_param {
            if let Some(default) = default {
                return Err(Error::new_spanned(
                    default,
                    format!("`{ident}` is in the path, so every address gives it"),
                ));
            }
            shape.params.push((ident, ty));
        } else if let Some(expr) = default {
            if method == Method::Get && is_one_of(&ty, &ABSENT) {
                let why = "an address says nothing for `None` or an empty list, so that has to be the default";
                return Err(Error::new_spanned(expr, why));
            }
            let default = format_ident!("__default_{}", ident.unraw());
            let at = format!("{name}::{default}");
            field.attrs.push(parse_quote!(#[serde(default = #at)]));
            shape
                .defaults
                .push(quote!(#[doc(hidden)] fn #default() -> #ty { #expr }));
            shape.rest.push((ident, ty, quote!(Self::#default())));
        } else {
            // An address may leave out any of its search. A form says everything it was asked for, or is refused.
            if method == Method::Get {
                field.attrs.push(parse_quote!(#[serde(default)]));
            }
            let default = quote!(::core::default::Default::default());
            shape.rest.push((ident, ty, default));
        }
    }
    for param in params {
        if !shape.params.iter().any(|(ident, _)| ident.unraw() == param) {
            return Err(Error::new(
                path.span(),
                format!("`{{{param}}}` is not a field of `{name}`"),
            ));
        }
    }
    shape
        .params
        .sort_by_key(|(ident, _)| params.iter().position(|param| ident.unraw() == param));
    Ok(shape)
}

/// Whether a type is one of `names`, however its path is written.
fn is_one_of(ty: &Type, names: &[&str]) -> bool {
    let Type::Path(ty) = ty else { return false };
    let last = ty.path.segments.last();
    last.is_some_and(|last| names.iter().any(|name| last.ident == name))
}

/// The types that can hold a value written as nothing at all, which reads back as the default.
const ABSENT: [&str; 4] = ["Option", "Vec", "VecDeque", "BTreeSet"];

/// The path and the search are read by the fields' names, so a name serde alone knew of would never be read or written.
fn refuse_renames(attrs: &[Attribute]) -> Result<()> {
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("serde")) {
        for meta in attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)? {
            let refused = ["rename", "rename_all", "alias", "flatten"];
            if refused.iter().any(|name| meta.path().is_ident(name)) {
                let why = "a field is in the address under its own name: rename the field";
                return Err(Error::new_spanned(meta, why));
            }
        }
    }
    Ok(())
}

/// What a page's address has: itself from its parameters, itself with a field changed, and itself written out.
fn address(path: &LitStr, fixed: &[String], shape: &Shape, item: &ItemStruct) -> TokenStream {
    let (name, vis) = (&item.ident, &item.vis);
    let (idents, args, consts) = (shape.idents(), shape.args(), shape.consts(vis));
    let defaults = &shape.defaults;
    let write = write_path(fixed, &idents, |ident| quote!(&self.#ident));
    let plain = shape
        .rest
        .iter()
        .map(|(ident, _, default)| quote!(#ident: #default));
    let plain = plain.collect::<Vec<_>>();
    let setters = shape.rest.iter().map(|(ident, ty, _)| {
        let doc = format!("The same address with another `{}`.", ident.unraw());
        quote! {
            #[doc = #doc]
            #[must_use]
            #vis fn #ident(&self, #ident: impl ::askamastar::Arg<#ty>) -> Self {
                Self { #ident: ::askamastar::Arg::arg(#ident), ..::core::clone::Clone::clone(self) }
            }
        }
    });
    let doc = format!("The address `{}`.", path.value());
    quote! {
        #[allow(dead_code, clippy::needless_update)]
        impl #name {
            #[doc = #doc]
            #[must_use]
            #vis fn at(#(#args),*) -> Self {
                Self { #(#idents: ::askamastar::Arg::arg(#idents),)* #(#plain,)* }
            }
            #(#setters)*
            #(#consts)*
            #(#defaults)*
        }

        impl ::askamastar::Address for #name {
            fn path(&self) -> ::std::string::String { #write }
            fn plain(&self) -> Self {
                Self { #(#idents: ::core::clone::Clone::clone(&self.#idents),)* #(#plain,)* }
            }
        }

        impl ::core::fmt::Display for #name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(&::askamastar::__private::address(self))
            }
        }
    }
}

/// What an action has: where to post, from its parameters. The rest of it is the form's to say.
fn action(path: &LitStr, fixed: &[String], shape: &Shape, item: &ItemStruct) -> TokenStream {
    let (name, vis) = (&item.ident, &item.vis);
    let (idents, args, consts) = (shape.idents(), shape.args(), shape.consts(vis));
    let defaults = &shape.defaults;
    let types = shape.params.iter().map(|(_, ty)| ty);
    let write = write_path(fixed, &idents, |ident| quote!(&#ident));
    let doc = format!("The address `{}`.", path.value());
    quote! {
        #[allow(dead_code)]
        impl #name {
            #[doc = #doc]
            #[must_use]
            #vis fn at(#(#args),*) -> ::askamastar::Action {
                #(let #idents: #types = ::askamastar::Arg::arg(#idents);)*
                ::askamastar::__private::action(#write)
            }
            #(#consts)*
            #(#defaults)*
        }
    }
}

/// The extractor. Only a route that reads a body has to be its handler's last argument.
fn extract(item: &ItemStruct, shape: &Shape, reads_form: bool) -> TokenStream {
    let name = &item.ident;
    let axum = quote!(::askamastar::__private::axum);
    if reads_form {
        // The path is read alone first: one that does not parse is a place that is not there, whatever the form says.
        let params = item.fields.iter().filter(|field| {
            let names = |(ident, _): &(Ident, Type)| Some(ident) == field.ident.as_ref();
            shape.params.iter().any(names)
        });
        quote! {
            const _: () = {
                #[allow(dead_code)]
                #[derive(::askamastar::__private::serde::Deserialize)]
                #[serde(crate = "::askamastar::__private::serde")]
                struct __Path { #(#params),* }

                impl<__S: ::core::marker::Send + ::core::marker::Sync> #axum::extract::FromRequest<__S> for #name {
                    type Rejection = ::askamastar::Refused;
                    async fn from_request(
                        request: #axum::extract::Request,
                        _: &__S,
                    ) -> ::core::result::Result<Self, Self::Rejection> {
                        ::askamastar::__private::from_form::<Self, __Path>(request).await
                    }
                }
            };
        }
    } else {
        quote! {
            impl<__S: ::core::marker::Send + ::core::marker::Sync> #axum::extract::FromRequestParts<__S> for #name {
                type Rejection = ::askamastar::Refused;
                async fn from_request_parts(
                    parts: &mut #axum::http::request::Parts,
                    _: &__S,
                ) -> ::core::result::Result<Self, Self::Rejection> {
                    ::askamastar::__private::from_address(parts).await
                }
            }
        }
    }
}

impl Shape {
    fn idents(&self) -> Vec<&Ident> {
        self.params.iter().map(|(ident, _)| ident).collect()
    }

    /// The arguments of `at`.
    fn args(&self) -> Vec<TokenStream> {
        let args = self.params.iter();
        args.map(|(ident, ty)| quote!(#ident: impl ::askamastar::Arg<#ty>))
            .collect()
    }

    /// The names the other fields are sent under.
    fn consts(&self, vis: &Visibility) -> Vec<TokenStream> {
        let consts = self.rest.iter().map(|(ident, ..)| {
            let key = ident.unraw().to_string();
            let name = Ident::new(&key.to_uppercase(), ident.span());
            let doc = format!("The name `{key}` is sent under, for a form's field.");
            quote!(#[doc = #doc] #vis const #name: &'static str = #key;)
        });
        consts.collect()
    }
}

/// The expression that writes the path, each parameter encoded where the path names it.
fn write_path(
    fixed: &[String],
    params: &[&Ident],
    value: impl Fn(&Ident) -> TokenStream,
) -> TokenStream {
    let mut pieces = Vec::new();
    for (i, text) in fixed.iter().enumerate() {
        pieces.push(quote!(__path.push_str(#text);));
        if let Some(param) = params.get(i) {
            let value = value(param);
            pieces.push(quote!(::askamastar::__private::segment(&mut __path, #value);));
        }
    }
    quote!({ let mut __path = ::std::string::String::new(); #(#pieces)* __path })
}

/// The `#[default(…)]` of `field`, taken off it.
fn take_default(field: &mut Field) -> Result<Option<Expr>> {
    let mut default = None;
    for attr in &field.attrs {
        if attr.path().is_ident("default") {
            default = Some(attr.parse_args()?);
        }
    }
    field.attrs.retain(|attr| !attr.path().is_ident("default"));
    Ok(default)
}

fn parse(path: &LitStr) -> Result<Path> {
    let text = path.value();
    let wrong = |why: &str| Err(Error::new(path.span(), why));
    let Some(segments) = text.strip_prefix('/') else {
        return wrong("a path starts with `/`");
    };
    let mut fixed = vec![String::new()];
    let mut params = Vec::new();
    for (i, segment) in segments.split('/').enumerate() {
        fixed.last_mut().expect("it starts with one").push('/');
        if let Some(param) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if syn::parse_str::<Ident>(param).is_err() {
                return wrong(
                    "a parameter is a field's name in braces, and a whole segment of the path",
                );
            }
            if params.iter().any(|seen| seen == param) {
                return wrong("the path names a parameter twice");
            }
            params.push(param.to_owned());
            fixed.push(String::new());
        } else if segment.is_empty() && (i > 0 || segments.len() > 1) {
            return wrong("a path has no empty segment, and none at its end");
        } else if segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        {
            fixed
                .last_mut()
                .expect("it starts with one")
                .push_str(segment);
        } else {
            return wrong(
                "a segment is a `{parameter}`, or letters, digits, `-`, `.`, `_` and `~`",
            );
        }
    }
    Ok(Path { fixed, params })
}

#[cfg(test)]
mod tests {
    use syn::{ItemStruct, LitStr, parse_quote};

    use super::{Method, expand};

    fn refusal(path: &str, item: ItemStruct) -> String {
        let path = LitStr::new(path, proc_macro2::Span::call_site());
        let refused = expand(Method::Get, &path, item).expect_err("it should not compile");
        refused.to_string()
    }

    #[test]
    fn a_struct_that_does_not_fit_its_path_says_why() {
        let id = || {
            parse_quote!(
                struct A {
                    id: u32,
                }
            )
        };
        for (path, why) in [
            ("/a/{ident}", "`{ident}` is not a field of `A`"),
            ("a", "a path starts with `/`"),
            ("/a/", "a path has no empty segment, and none at its end"),
            (
                "/a//{id}",
                "a path has no empty segment, and none at its end",
            ),
            ("/{id}/{id}", "the path names a parameter twice"),
            (
                "/a/{*id}",
                "a parameter is a field's name in braces, and a whole segment of the path",
            ),
            (
                "/a?id={id}",
                "a segment is a `{parameter}`, or letters, digits, `-`, `.`, `_` and `~`",
            ),
        ] {
            assert_eq!(refusal(path, id()), why, "{path}");
        }
    }

    #[test]
    fn a_field_the_address_could_not_carry_says_why() {
        let items: [(ItemStruct, &str); 9] = [
            (
                parse_quote!(
                    struct A {
                        id: u32,
                        #[default(Some(3))]
                        near: Option<u32>,
                    }
                ),
                "has to be the default",
            ),
            (
                parse_quote!(
                    struct A {
                        id: u32,
                        #[default(vec![1])]
                        tags: std::vec::Vec<u32>,
                    }
                ),
                "has to be the default",
            ),
            (
                parse_quote!(
                    struct A {
                        id: u32,
                        tags: std::collections::HashSet<u32>,
                    }
                ),
                "use a `BTreeSet`",
            ),
            (
                parse_quote!(
                    struct A {
                        id: u32,
                        link: String,
                    }
                ),
                "`link` is a method every address has",
            ),
            (
                parse_quote!(
                    struct A(u32);
                ),
                "a route's fields are named",
            ),
            (
                parse_quote!(
                    struct A {
                        #[default(1)]
                        id: u32,
                    }
                ),
                "`id` is in the path",
            ),
            (
                parse_quote!(
                    struct A {
                        id: u32,
                        at: u32,
                    }
                ),
                "`at` is the function",
            ),
            (
                parse_quote!(
                    struct A {
                        id: u32,
                        #[serde(rename = "p")]
                        page: u32,
                    }
                ),
                "rename the field",
            ),
            (
                parse_quote!(
                    #[serde(rename_all = "camelCase")]
                    struct A {
                        id: u32,
                    }
                ),
                "rename the field",
            ),
        ];
        for (item, why) in items {
            let refused = refusal("/a/{id}", item);
            assert!(refused.contains(why), "{refused}");
        }
    }
}
