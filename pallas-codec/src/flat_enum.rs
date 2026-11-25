//! Decoding of enums encoded as one array holding the variant index followed
//! by the fields of the variant, such as `[0, addr_keyhash]`.
//!
//! The ledger reads such an array in its definite and its indefinite length
//! form, and the decoder that `minicbor` derives for `#[cbor(flat)]` refuses
//! the indefinite one. [`impl_flat_enum_decode!`](crate::impl_flat_enum_decode)
//! implements `Decode` over [`FlatEnumDecoder`], which reads both forms.

use minicbor::{Decode, Decoder, data::Type, decode::Error};

/// Reader of the array of an enum variant, in definite or indefinite length form.
pub struct FlatEnumDecoder {
    remaining_fields: Option<u64>,
    next_field_index: i64,
}

impl FlatEnumDecoder {
    /// Reads the array header and the variant index.
    pub fn begin(d: &mut Decoder<'_>) -> Result<(Self, i64), Error> {
        let position = d.position();
        let length = d.array()?;
        if length == Some(0) {
            return Err(Error::message("flat enum requires non-empty array").at(position));
        }
        let variant = d.i64()?;
        let flat_enum_decoder = Self {
            remaining_fields: length.map(|length| length - 1),
            next_field_index: 0,
        };

        Ok((flat_enum_decoder, variant))
    }

    /// Reads the next field of the variant.
    ///
    /// A field missing at the end of the array takes its nil value when its type has one.
    pub fn field<'b, C, T: Decode<'b, C>>(
        &mut self,
        d: &mut Decoder<'b>,
        ctx: &mut C,
    ) -> Result<T, Error> {
        let index = self.next_field_index;
        self.next_field_index += 1;
        if self.is_exhausted(d)? {
            return T::nil().ok_or_else(|| Error::missing_value(index).at(d.position()));
        }
        if let Some(remaining_fields) = self.remaining_fields.as_mut() {
            *remaining_fields -= 1;
        }

        d.decode_with(ctx)
    }

    /// Skips the fields left unread and closes the array.
    pub fn end(mut self, d: &mut Decoder<'_>) -> Result<(), Error> {
        while !self.is_exhausted(d)? {
            if let Some(remaining_fields) = self.remaining_fields.as_mut() {
                *remaining_fields -= 1;
            }
            d.skip()?;
        }
        if self.remaining_fields.is_none() {
            d.skip()?;
        }

        Ok(())
    }

    fn is_exhausted(&self, d: &mut Decoder<'_>) -> Result<bool, Error> {
        match self.remaining_fields {
            Some(remaining_fields) => Ok(remaining_fields == 0),
            None => Ok(d.datatype()? == Type::Break),
        }
    }
}

/// Implements `minicbor::Decode` for an enum encoded as one array holding the
/// variant index followed by the fields of the variant, in definite or
/// indefinite length form.
///
/// Each variant is listed with its index and its fields in encoding order.
/// The names given to the fields of a tuple variant are only placeholders.
#[macro_export]
macro_rules! impl_flat_enum_decode {
    (
        $enum_name:ident < $lifetime:lifetime > {
            $( $index:literal => $variant:ident $( ( $( $tuple_field:ident ),* $(,)? ) )? $( { $( $struct_field:ident ),* $(,)? } )? ),* $(,)?
        }
    ) => {
        impl<$lifetime, C> $crate::minicbor::Decode<$lifetime, C> for $enum_name<$lifetime> {
            $crate::impl_flat_enum_decode!(@decode $lifetime, $enum_name, $( $index => $variant $( ( $( $tuple_field ),* ) )? $( { $( $struct_field ),* } )? ),*);
        }
    };
    (
        $enum_name:ident {
            $( $index:literal => $variant:ident $( ( $( $tuple_field:ident ),* $(,)? ) )? $( { $( $struct_field:ident ),* $(,)? } )? ),* $(,)?
        }
    ) => {
        impl<'__b, C> $crate::minicbor::Decode<'__b, C> for $enum_name {
            $crate::impl_flat_enum_decode!(@decode '__b, $enum_name, $( $index => $variant $( ( $( $tuple_field ),* ) )? $( { $( $struct_field ),* } )? ),*);
        }
    };
    (
        @decode $lifetime:lifetime, $enum_name:ident,
        $( $index:literal => $variant:ident $( ( $( $tuple_field:ident ),* ) )? $( { $( $struct_field:ident ),* } )? ),*
    ) => {
        fn decode(
            d: &mut $crate::minicbor::Decoder<$lifetime>,
            ctx: &mut C,
        ) -> Result<Self, $crate::minicbor::decode::Error> {
            let variant_position = d.position();
            let (mut flat_enum_decoder, variant) =
                $crate::flat_enum::FlatEnumDecoder::begin(d)?;
            let value = match variant {
                $(
                    $index => $enum_name::$variant
                        $( ( $( { let $tuple_field = flat_enum_decoder.field(d, ctx)?; $tuple_field } ),* ) )?
                        $( { $( $struct_field: flat_enum_decoder.field(d, ctx)? ),* } )?,
                )*
                unknown => {
                    return Err($crate::minicbor::decode::Error::unknown_variant(unknown)
                        .at(variant_position));
                }
            };
            flat_enum_decoder.end(d)?;

            Ok(value)
        }
    };
}

#[cfg(test)]
mod tests {
    use minicbor::{Decode, Encode};

    #[derive(Encode, Debug, PartialEq)]
    #[cbor(flat)]
    enum Shape<'b> {
        #[n(0)]
        Named(#[b(0)] &'b str),
        #[n(1)]
        Rectangle {
            #[n(0)]
            width: u64,
            #[n(1)]
            label: Option<u64>,
        },
        #[n(2)]
        Point,
    }

    impl_flat_enum_decode! {
        Shape<'b> {
            0 => Named(name),
            1 => Rectangle { width, label },
            2 => Point,
        }
    }

    #[derive(Encode, Debug, PartialEq)]
    #[cbor(flat)]
    enum Side {
        #[n(0)]
        Left(#[n(0)] u64, #[n(1)] u64),
    }

    impl_flat_enum_decode! {
        Side {
            0 => Left(first, second),
        }
    }

    fn decode<'b, T: Decode<'b, ()>>(hex_bytes: &'b [u8]) -> Result<T, minicbor::decode::Error> {
        minicbor::decode(hex_bytes)
    }

    #[test]
    fn decodes_what_the_derived_encoder_writes() {
        for shape in [
            Shape::Named("a"),
            Shape::Rectangle {
                width: 3,
                label: Some(4),
            },
            Shape::Point,
        ] {
            let bytes = minicbor::to_vec(&shape).unwrap();

            assert_eq!(decode::<Shape>(&bytes).unwrap(), shape);
        }
    }

    #[test]
    fn decodes_an_indefinite_length_array() {
        let bytes = hex::decode("9f000102ff").unwrap();

        assert_eq!(decode::<Side>(&bytes).unwrap(), Side::Left(1, 2));
    }

    #[test]
    fn decodes_an_indefinite_length_array_of_a_variant_without_field() {
        let bytes = hex::decode("9f02ff").unwrap();

        assert_eq!(decode::<Shape>(&bytes).unwrap(), Shape::Point);
    }

    #[test]
    fn gives_a_missing_last_field_its_nil_value() {
        for hex_bytes in ["820103", "9f0103ff"] {
            let bytes = hex::decode(hex_bytes).unwrap();

            assert_eq!(
                decode::<Shape>(&bytes).unwrap(),
                Shape::Rectangle {
                    width: 3,
                    label: None
                }
            );
        }
    }

    #[test]
    fn skips_the_fields_after_the_last_known_one() {
        for hex_bytes in ["8400010203", "9f00010203ff"] {
            let bytes = hex::decode(hex_bytes).unwrap();

            assert_eq!(decode::<Side>(&bytes).unwrap(), Side::Left(1, 2));
        }
    }

    #[test]
    fn fails_on_a_missing_field_without_nil_value() {
        for hex_bytes in ["820001", "9f0001ff"] {
            let bytes = hex::decode(hex_bytes).unwrap();

            decode::<Side>(&bytes).expect_err("should fail on a missing field");
        }
    }

    #[test]
    fn fails_on_an_empty_array() {
        let bytes = hex::decode("80").unwrap();

        decode::<Side>(&bytes).expect_err("should fail on an empty array");
    }

    #[test]
    fn fails_on_an_unknown_variant() {
        let bytes = hex::decode("820701").unwrap();

        decode::<Side>(&bytes).expect_err("should fail on an unknown variant");
    }

    #[test]
    fn fails_on_an_indefinite_length_array_without_break() {
        let bytes = hex::decode("9f000102").unwrap();

        decode::<Side>(&bytes).expect_err("should fail without the break");
    }
}
