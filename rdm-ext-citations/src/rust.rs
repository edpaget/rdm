//! Rust, as data.
//!
//! Its items are functions, structs, enums and their variants, unions, named
//! fields, traits, `impl` blocks, type aliases and associated types,
//! constants, statics, modules, `macro_rules!` definitions, and macro calls
//! where an item could stand.
//!
//! An `impl` is named by its type without generic arguments, a trait's and
//! the type's own alike, so a method is `Type::method` in both. What a macro
//! call holds is tokens to the grammar, so no item is found in one.

use crate::tree_sitter::{Definition, Grammar};

/// Rust.
#[must_use]
pub fn language() -> Grammar {
    Grammar::new(Definition {
        name: "Rust",
        extensions: &["rs"],
        grammar: tree_sitter_rust::LANGUAGE,
        query: QUERY,
        line_comments: &["//", "///", "//!"],
        block_comments: &[("/*", "*/"), ("/**", "*/"), ("/*!", "*/")],
        separator: "::",
    })
}

/// Picks Rust's comments, attributes and items out of a syntax tree.
const QUERY: &str = "
(line_comment) @comment
(block_comment) @comment
(line_comment inner: (_)) @comment.inner
(block_comment inner: (_)) @comment.inner

(attribute_item) @attached

(function_item name: (_) @name) @item.function
(function_signature_item name: (_) @name) @item.function
(struct_item name: (_) @name) @item.struct
(enum_item name: (_) @name) @item.enum
(enum_variant name: (_) @name) @item.variant
(union_item name: (_) @name) @item.union
(field_declaration name: (_) @name) @item.field
(trait_item name: (_) @name) @item.trait
(type_item name: (_) @name) @item.type
(associated_type name: (_) @name) @item.type
(const_item name: (_) @name) @item.const
(static_item name: (_) @name) @item.static
(mod_item name: (_) @name) @item.module
(macro_definition name: (_) @name) @item.macro

(impl_item type: (generic_type type: (_) @name)) @item.impl
(impl_item type: (reference_type type: (generic_type type: (_) @name))) @item.impl
(impl_item type: (reference_type type: (_) @name)) @item.impl
(impl_item type: (_) @name) @item.impl

(source_file (macro_invocation macro: (_) @name) @item.macro-call)
(source_file (expression_statement (macro_invocation macro: (_) @name) @item.macro-call))
(declaration_list (macro_invocation macro: (_) @name) @item.macro-call)
";
