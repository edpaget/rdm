//! The typed read: the YAML library's deserializer, with a string read as a
//! number or a boolean where the type asks for one.
//!
//! Since 3.0 the library refuses a quoted or block scalar in a number or
//! boolean field, and under rdm's options a spelling it leaves as text
//! (`1_000`). The files rdm reads hold both, written by hand, and earlier
//! versions of rdm load them. Only the type can tell: the same `"3"` is text
//! in a field that holds text. So [`Typed`] wraps the deserializer, asks it
//! to guess wherever the type wants a number or a boolean, and reads the
//! text it is handed the way the library reads a tagged one.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};

/// A deserializer, or a part of the exchange with one, whose number and
/// boolean fields also take a string that spells one.
pub(super) struct Typed<T>(pub(super) T);

/// `text` read as a `T` by the library's own rule for a scalar with the
/// standard tag `tag`, or `None` when it does not spell one.
///
/// Quoted, so nothing in `text` is read as anything but the scalar's text.
pub(super) fn spelled<T: DeserializeOwned>(tag: &str, text: &str) -> Option<T> {
    let tagged = format!("!!{tag} '{}'", text.replace('\'', "''"));
    // The other defaults take the numbers `options` leaves as text.
    let options = serde_saphyr::options! { strict_booleans: true };
    serde_saphyr::from_str_with_options(&tagged, options).ok()
}

/// Hands on a value the type asked for as a `T`, or refuses it.
///
/// The refusal carries no more than its message, so the library places it at
/// the scalar; serde's own wording would be placed at the mapping around it.
struct Wanted<V, T>(V, PhantomData<T>);

fn invalid<E: Error>(name: &str) -> E {
    E::custom(format_args!("invalid {name}"))
}

macro_rules! wanted {
    ($($wanted:ident $visit:ident $tag:literal $name:literal
        { $($from:ident($source:ident) $convert:expr;)* })*) => {$(
        impl<'de, V: Visitor<'de>> Visitor<'de> for Wanted<V, $wanted> {
            type Value = V::Value;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str($name)
            }

            fn visit_str<E: Error>(self, text: &str) -> Result<V::Value, E> {
                let value = spelled($tag, text).ok_or_else(|| invalid($name))?;
                self.0.$visit(value)
            }

            fn visit_unit<E: Error>(self) -> Result<V::Value, E> {
                Err(invalid($name))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<V::Value, A::Error> {
                Err(invalid($name))
            }

            fn visit_map<A: MapAccess<'de>>(self, _: A) -> Result<V::Value, A::Error> {
                Err(invalid($name))
            }

            $(fn $from<E: Error>(self, value: $source) -> Result<V::Value, E> {
                let convert: fn($source) -> Option<$wanted> = $convert;
                self.0.$visit(convert(value).ok_or_else(|| invalid($name))?)
            })*
        }
    )*};
}

macro_rules! wanted_integers {
    ($($wanted:ident $visit:ident $name:literal)*) => {wanted! {$(
        $wanted $visit "int" $name {
            visit_bool(bool) |_| None;
            visit_i64(i64) |value| value.try_into().ok();
            visit_u64(u64) |value| value.try_into().ok();
            visit_i128(i128) |value| value.try_into().ok();
            visit_u128(u128) |value| value.try_into().ok();
            visit_f64(f64) |_| None;
        }
    )*}};
}

macro_rules! wanted_floats {
    ($($wanted:ident $visit:ident)*) => {wanted! {$(
        $wanted $visit "float" "floating point" {
            visit_bool(bool) |_| None;
            visit_i64(i64) |value| Some(value as $wanted);
            visit_u64(u64) |value| Some(value as $wanted);
            visit_i128(i128) |value| Some(value as $wanted);
            visit_u128(u128) |value| Some(value as $wanted);
            visit_f64(f64) |value| Some(value as $wanted);
        }
    )*}};
}

wanted! {
    bool visit_bool "bool" "boolean (true or false expected)" {
        visit_bool(bool) Some;
        visit_i64(i64) |_| None;
        visit_u64(u64) |_| None;
        visit_i128(i128) |_| None;
        visit_u128(u128) |_| None;
        visit_f64(f64) |_| None;
    }
}
wanted_integers! {
    i8 visit_i8 "i8" i16 visit_i16 "i16" i32 visit_i32 "i32" i64 visit_i64 "i64"
    i128 visit_i128 "i128"
    u8 visit_u8 "u8" u16 visit_u16 "u16" u32 visit_u32 "u32" u64 visit_u64 "u64"
    u128 visit_u128 "u128"
}
wanted_floats! { f32 visit_f32 f64 visit_f64 }

macro_rules! ask_for_wanted {
    ($($method:ident $wanted:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
            self.0.deserialize_any(Wanted(visitor, PhantomData::<$wanted>))
        }
    )*};
}

macro_rules! ask_as_is {
    ($($method:ident($($arg:ident: $ty:ty),*))*) => {$(
        fn $method<V: Visitor<'de>>(self, $($arg: $ty,)* visitor: V) -> Result<V::Value, D::Error> {
            self.0.$method($($arg,)* Typed(visitor))
        }
    )*};
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Typed<D> {
    type Error = D::Error;

    ask_for_wanted! {
        deserialize_bool bool
        deserialize_i8 i8 deserialize_i16 i16 deserialize_i32 i32 deserialize_i64 i64
        deserialize_i128 i128
        deserialize_u8 u8 deserialize_u16 u16 deserialize_u32 u32 deserialize_u64 u64
        deserialize_u128 u128
        deserialize_f32 f32 deserialize_f64 f64
    }

    ask_as_is! {
        deserialize_any()
        deserialize_char()
        deserialize_str()
        deserialize_string()
        deserialize_bytes()
        deserialize_byte_buf()
        deserialize_option()
        deserialize_unit()
        deserialize_seq()
        deserialize_map()
        deserialize_identifier()
        deserialize_ignored_any()
        deserialize_unit_struct(name: &'static str)
        deserialize_newtype_struct(name: &'static str)
        deserialize_tuple(len: usize)
        deserialize_tuple_struct(name: &'static str, len: usize)
        deserialize_struct(name: &'static str, fields: &'static [&'static str])
        deserialize_enum(name: &'static str, variants: &'static [&'static str])
    }

    fn is_human_readable(&self) -> bool {
        self.0.is_human_readable()
    }
}

macro_rules! hand_on {
    ($($method:ident $ty:ty)*) => {$(
        fn $method<E: Error>(self, value: $ty) -> Result<V::Value, E> {
            self.0.$method(value)
        }
    )*};
}

macro_rules! hand_on_wrapped {
    ($($method:ident $access:ident)*) => {$(
        fn $method<A: $access<'de>>(self, inner: A) -> Result<V::Value, A::Error> {
            self.0.$method(Typed(inner))
        }
    )*};
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Typed<V> {
    type Value = V::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.expecting(formatter)
    }

    hand_on! {
        visit_bool bool visit_i64 i64 visit_u64 u64 visit_f64 f64 visit_char char
        visit_str &str visit_borrowed_str &'de str visit_string String
        visit_bytes &[u8] visit_borrowed_bytes &'de [u8] visit_byte_buf Vec<u8>
    }

    // An integer past 64 bits is guessed as a float, as it always was: few
    // visitors take more.
    fn visit_i128<E: Error>(self, value: i128) -> Result<V::Value, E> {
        self.0.visit_f64(value as f64)
    }

    fn visit_u128<E: Error>(self, value: u128) -> Result<V::Value, E> {
        self.0.visit_f64(value as f64)
    }

    fn visit_unit<E: Error>(self) -> Result<V::Value, E> {
        self.0.visit_unit()
    }

    fn visit_none<E: Error>(self) -> Result<V::Value, E> {
        self.0.visit_none()
    }

    hand_on_wrapped! {
        visit_some Deserializer
        visit_newtype_struct Deserializer
        visit_seq SeqAccess
        visit_map MapAccess
        visit_enum EnumAccess
    }
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Typed<S> {
    type Value = S::Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<S::Value, D::Error> {
        self.0.deserialize(Typed(deserializer))
    }
}

impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Typed<A> {
    type Error = A::Error;

    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, A::Error> {
        self.0.next_element_seed(Typed(seed))
    }

    fn size_hint(&self) -> Option<usize> {
        self.0.size_hint()
    }
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Typed<A> {
    type Error = A::Error;

    fn next_key_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, A::Error> {
        self.0.next_key_seed(Typed(seed))
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, A::Error> {
        self.0.next_value_seed(Typed(seed))
    }

    fn size_hint(&self) -> Option<usize> {
        self.0.size_hint()
    }
}

impl<'de, A: EnumAccess<'de>> EnumAccess<'de> for Typed<A> {
    type Error = A::Error;
    type Variant = Typed<A::Variant>;

    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Self::Variant), A::Error> {
        let (value, variant) = self.0.variant_seed(Typed(seed))?;
        Ok((value, Typed(variant)))
    }
}

impl<'de, A: VariantAccess<'de>> VariantAccess<'de> for Typed<A> {
    type Error = A::Error;

    fn unit_variant(self) -> Result<(), A::Error> {
        self.0.unit_variant()
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, A::Error> {
        self.0.newtype_variant_seed(Typed(seed))
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, A::Error> {
        self.0.tuple_variant(len, Typed(visitor))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, A::Error> {
        self.0.struct_variant(fields, Typed(visitor))
    }
}
