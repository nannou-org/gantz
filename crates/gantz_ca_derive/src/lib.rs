//! Derive macro for the `CaHash` trait.
//!
//! ```ignore
//! use gantz_ca::CaHash;
//!
//! #[derive(CaHash)]
//! #[cahash("my.type")]
//! pub struct MyType {
//!     field: String,
//!     #[cahash(skip)]
//!     cached: Option<usize>,
//! }
//! ```
//!
//! See the [`CaHash`](derive.CaHash.html) macro documentation for details.

use proc_macro::TokenStream;
use quote::{format_ident, quote};
use std::collections::HashSet;
use syn::{
    Attribute, Data, DeriveInput, Fields, Ident, LitStr, Member, TypePath,
    ext::IdentExt,
    parse_macro_input,
    visit::{self, Visit},
};

#[derive(Default)]
struct UsedTypes(HashSet<Ident>);

impl<'ast> Visit<'ast> for UsedTypes {
    fn visit_type_path(&mut self, ty: &'ast TypePath) {
        // Only a relative path can start with a parameter, as in T::Item.
        if ty.qself.is_none()
            && ty.path.leading_colon.is_none()
            && let Some(first) = ty.path.segments.first()
        {
            self.0.insert(first.ident.unraw());
        }
        visit::visit_type_path(self, ty);
    }
}

/// Derive macro for `CaHash`.
///
/// Implements content-addressable hashing for structs and enums. The
/// generated impl hashes the optional discriminator, then each field that is
/// not skipped, in declaration order.
///
/// # Attributes
///
/// - `#[cahash("discriminator")]` on the type. A unique string prefix for
///   this type's hash. Use dotted lowercase names like `gantz.my-type`. When
///   omitted, only the fields are hashed. This suits wrapper types.
///
/// - `#[cahash(skip)]` on a field. Excludes the field from hashing. This
///   suits `PhantomData`, cached values and UI-only state.
///
/// # Generated Code Examples
///
/// ## Structs
///
/// ```ignore
/// #[derive(CaHash)]
/// #[cahash("gantz.expr")]
/// pub struct Expr {
///     src: String,
/// }
/// ```
///
/// Generates:
///
/// ```ignore
/// impl gantz_ca::CaHash for Expr {
///     fn hash(&self, hasher: &mut gantz_ca::Hasher) {
///         hasher.update("gantz.expr".as_bytes());
///         gantz_ca::CaHash::hash(&self.src, hasher);
///     }
/// }
/// ```
///
/// Tuple struct fields are hashed by index in the same way. A unit struct
/// hashes only its discriminator.
///
/// ## Generic Types and Skipped Fields
///
/// Type parameters used in non-skipped fields receive a `CaHash` bound.
/// Skipped fields do not contribute to the bounds.
///
/// ```ignore
/// #[derive(CaHash)]
/// #[cahash("gantz.state")]
/// pub struct State<Env, N, S> {
///     #[cahash(skip)]
///     pub env: PhantomData<Env>,
///     pub node: N,
///     #[cahash(skip)]
///     pub state: PhantomData<S>,
/// }
/// ```
///
/// Generates:
///
/// ```ignore
/// // Note: Only `N` gets a CaHash bound since Env and S are in skipped fields.
/// impl<Env, N: gantz_ca::CaHash, S> gantz_ca::CaHash for State<Env, N, S> {
///     fn hash(&self, hasher: &mut gantz_ca::Hasher) {
///         hasher.update("gantz.state".as_bytes());
///         gantz_ca::CaHash::hash(&self.node, hasher);
///     }
/// }
/// ```
///
/// ## Enums
///
/// Variants are tagged with sequential `u8` values starting from 0. Named
/// variant fields are hashed in declaration order in the same way.
///
/// ```ignore
/// #[derive(CaHash)]
/// #[cahash("gantz.eval-conf")]
/// pub enum EvalConf {
///     All,           // tag = 0
///     Set(Conns),    // tag = 1
/// }
/// ```
///
/// Generates:
///
/// ```ignore
/// impl gantz_ca::CaHash for EvalConf {
///     fn hash(&self, hasher: &mut gantz_ca::Hasher) {
///         hasher.update("gantz.eval-conf".as_bytes());
///         match self {
///             Self::All => {
///                 hasher.update(&[0u8]);
///             }
///             Self::Set(f0) => {
///                 hasher.update(&[1u8]);
///                 gantz_ca::CaHash::hash(f0, hasher);
///             }
///         }
///     }
/// }
/// ```
///
/// # Errors
///
/// Compilation fails for unions and for invalid or duplicate `cahash` attributes.
#[proc_macro_derive(CaHash, attributes(cahash))]
pub fn derive_ca_hash(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match derive_ca_hash_impl(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn derive_ca_hash_impl(mut input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let discriminator = find_discriminator(&input)?;
    let mut used = UsedTypes::default();
    let hash_body = match &input.data {
        Data::Struct(data) => {
            let members = hashed_fields(&data.fields, &mut used)?;
            quote! { #(gantz_ca::CaHash::hash(&self.#members, hasher);)* }
        }
        Data::Enum(data) => generate_enum_hash(data, &mut used)?,
        Data::Union(_) => {
            return Err(syn::Error::new_spanned(
                input,
                "CaHash cannot be derived for unions",
            ));
        }
    };

    for param in input.generics.type_params_mut() {
        if used.0.contains(&param.ident.unraw()) {
            param.bounds.push(syn::parse_quote!(gantz_ca::CaHash));
        }
    }
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let discriminator_hash = discriminator.map(|d| {
        quote! { hasher.update(#d.as_bytes()); }
    });

    Ok(quote! {
        impl #impl_generics gantz_ca::CaHash for #name #ty_generics #where_clause {
            fn hash(&self, hasher: &mut gantz_ca::Hasher) {
                #discriminator_hash
                #hash_body
            }
        }
    })
}

fn cahash_attr(attrs: &[Attribute]) -> syn::Result<Option<&Attribute>> {
    let mut attrs = attrs.iter().filter(|attr| attr.path().is_ident("cahash"));
    let first = attrs.next();
    if let Some(duplicate) = attrs.next() {
        return Err(syn::Error::new_spanned(
            duplicate,
            "duplicate `cahash` attribute",
        ));
    }
    Ok(first)
}

fn find_discriminator(input: &DeriveInput) -> syn::Result<Option<LitStr>> {
    let Some(attr) = cahash_attr(&input.attrs)? else {
        return Ok(None);
    };
    match attr.parse_args::<LitStr>() {
        Ok(lit) if lit.suffix().is_empty() => Ok(Some(lit)),
        _ => Err(syn::Error::new_spanned(
            attr,
            r#"expected `#[cahash("discriminator")]` on a type"#,
        )),
    }
}

fn hashed_fields(fields: &Fields, used: &mut UsedTypes) -> syn::Result<Vec<Member>> {
    let mut members = Vec::new();
    for (field, member) in fields.iter().zip(fields.members()) {
        if let Some(attr) = cahash_attr(&field.attrs)? {
            if attr
                .parse_args::<Ident>()
                .is_ok_and(|ident| ident == "skip")
            {
                continue;
            }
            return Err(syn::Error::new_spanned(
                attr,
                "expected `#[cahash(skip)]` on a field",
            ));
        }
        used.visit_type(&field.ty);
        members.push(member);
    }
    Ok(members)
}

fn generate_enum_hash(
    data: &syn::DataEnum,
    used: &mut UsedTypes,
) -> syn::Result<proc_macro2::TokenStream> {
    let mut arms = Vec::new();
    for (i, variant) in data.variants.iter().enumerate() {
        if let Some(attr) = cahash_attr(&variant.attrs)? {
            return Err(syn::Error::new_spanned(
                attr,
                "`cahash` is not supported on enum variants",
            ));
        }
        let name = &variant.ident;
        let tag = i as u8;
        let members = hashed_fields(&variant.fields, used)?;
        let bindings: Vec<_> = (0..members.len()).map(|i| format_ident!("f{i}")).collect();
        arms.push(quote! {
            Self::#name { #(#members: #bindings,)* .. } => {
                hasher.update(&[#tag]);
                #(gantz_ca::CaHash::hash(#bindings, hasher);)*
            }
        });
    }
    Ok(quote! {
        match self {
            #(#arms)*
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn bounds_ignore_field_names_and_attributes() {
        let input = parse_quote! {
            struct Record<T, U, V> {
                #[doc = "T"]
                U: V,
                #[cahash(skip)]
                cache: (T, U),
            }
        };
        let tokens = derive_ca_hash_impl(input).unwrap();
        let output: syn::ItemImpl = syn::parse2(tokens).unwrap();
        let bounded: Vec<_> = output
            .generics
            .type_params()
            .filter(|param| !param.bounds.is_empty())
            .map(|param| param.ident.to_string())
            .collect();
        assert_eq!(bounded, ["V"]);
    }

    #[test]
    fn rejects_invalid_attributes() {
        let cases = [
            (parse_quote! { #[cahash(123)] struct A; }, "discriminator"),
            (parse_quote! { #[cahash] struct A; }, "discriminator"),
            (
                parse_quote! { #[cahash("a")] #[cahash("b")] struct A; },
                "duplicate",
            ),
            (
                parse_quote! { struct A { #[cahash(sikp)] x: u8 } },
                "#[cahash(skip)]",
            ),
            (
                parse_quote! { struct A(#[cahash(skip)] #[cahash(skip)] u8); },
                "duplicate",
            ),
            (
                parse_quote! { enum A { B(#[cahash(skip, extra)] u8) } },
                "#[cahash(skip)]",
            ),
            (
                parse_quote! { enum A { #[cahash(skip)] B } },
                "enum variants",
            ),
        ];
        for (input, expected) in cases {
            let error = derive_ca_hash_impl(input).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
