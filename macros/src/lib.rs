mod ddls;
mod entity;

use proc_macro::TokenStream;

#[proc_macro]
pub fn ddls(input: TokenStream) -> TokenStream {
    ddls::ddls(input)
}

#[proc_macro_derive(
    Entity,
    attributes(
        entity,
        primary_key,
        transient,
        column,
        index,
        relationship,
        unique,
        default,
        autoincrement
    )
)]
pub fn derive_entity(input: TokenStream) -> TokenStream {
    entity::derive_entity(input)
}

#[proc_macro_derive(View, attributes(view, column, transient, index, unique, relationship))]
pub fn derive_view(input: TokenStream) -> TokenStream {
    entity::derive_view(input)
}
