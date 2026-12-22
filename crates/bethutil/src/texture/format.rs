use ::dds::header::DxgiFormat;

pub use ::dds::Format;

/// Properties that `dds::Format` does not provide.
pub trait FormatExt {
    fn has_alpha(self) -> bool;
    fn is_compressed(&self) -> bool;
    fn is_bc6(&self) -> bool;
}

impl FormatExt for Format {
    fn has_alpha(self) -> bool {
        DxgiFormat::try_from(self).is_ok_and(DxgiFormat::has_alpha)
    }

    fn is_compressed(&self) -> bool {
        use Format as F;

        matches!(
            *self,
            F::BC1_UNORM
                | F::BC2_UNORM
                | F::BC3_UNORM
                | F::BC4_UNORM
                | F::BC4_SNORM
                | F::BC5_UNORM
                | F::BC5_SNORM
                | F::BC6H_UF16
                | F::BC6H_SF16
                | F::BC7_UNORM
                | F::ASTC_4X4_UNORM
                | F::ASTC_5X4_UNORM
                | F::ASTC_5X5_UNORM
                | F::ASTC_6X5_UNORM
                | F::ASTC_6X6_UNORM
                | F::ASTC_8X5_UNORM
                | F::ASTC_8X6_UNORM
                | F::ASTC_8X8_UNORM
                | F::ASTC_10X5_UNORM
                | F::ASTC_10X6_UNORM
                | F::ASTC_10X8_UNORM
                | F::ASTC_10X10_UNORM
                | F::ASTC_12X10_UNORM
                | F::ASTC_12X12_UNORM
        )
    }

    fn is_bc6(&self) -> bool {
        matches!(*self, Format::BC6H_UF16 | Format::BC6H_SF16)
    }
}

pub(crate) const fn from_dxgi(format: DxgiFormat) -> Option<Format> {
    if let DxgiFormat::R8G8_TYPELESS = format {
        // `dds` currently omits this typeless form, though it is processable as UNORM.
        return Some(Format::R8G8_UNORM);
    }

    Format::from_dxgi(format)
}

pub(crate) fn to_dxgi(format: Format) -> Option<DxgiFormat> {
    DxgiFormat::try_from(format).ok()
}

/// DDS formats accepted by the texture pipeline. Output encoding supports a
/// narrower set of formats selected by the game optimization profiles.
pub(crate) fn processable_format(format: Format) -> Option<Format> {
    use Format as F;

    matches!(
        format,
        F::R32G32B32A32_FLOAT
            | F::R32G32B32_FLOAT
            | F::R16G16B16A16_FLOAT
            | F::R16G16B16A16_UNORM
            | F::R16G16B16A16_SNORM
            | F::R32G32_FLOAT
            | F::R8G8B8A8_UNORM
            | F::R8G8B8A8_SNORM
            | F::R16G16_UNORM
            | F::R16G16_FLOAT
            | F::R16G16_SNORM
            | F::R32_FLOAT
            | F::R8G8_UNORM
            | F::R8G8_SNORM
            | F::R16_UNORM
            | F::R16_FLOAT
            | F::R16_SNORM
            | F::R8_UNORM
            | F::R8_SNORM
            | F::A8_UNORM
            | F::BC1_UNORM
            | F::BC2_UNORM
            | F::BC3_UNORM
            | F::BC4_UNORM
            | F::BC4_SNORM
            | F::BC5_UNORM
            | F::BC5_SNORM
            | F::B5G5R5A1_UNORM
            | F::B8G8R8A8_UNORM
            | F::BC6H_UF16
            | F::BC6H_SF16
            | F::BC7_UNORM
            | F::B4G4R4A4_UNORM
    )
    .then_some(format)
}

#[cfg(test)]
mod tests {
    use super::{Format, FormatExt, from_dxgi, processable_format};
    use ::dds::header::DxgiFormat;

    #[test]
    fn format_properties_are_typed() {
        assert!(Format::BC1_UNORM.is_compressed());
        assert!(Format::BC7_UNORM.is_compressed());
        assert!(!Format::R8G8B8A8_UNORM.is_compressed());
        assert!(Format::R8G8B8A8_UNORM.has_alpha());
        assert!(Format::AYUV.has_alpha());
        assert!(!Format::B8G8R8X8_UNORM.has_alpha());
    }

    #[test]
    fn dxgi_typeless_and_srgb_variants_normalize_to_dds_formats() {
        for (dxgi, expected) in [
            (DxgiFormat::BC1_TYPELESS, Format::BC1_UNORM),
            (DxgiFormat::BC1_UNORM_SRGB, Format::BC1_UNORM),
            (DxgiFormat::R8G8B8A8_TYPELESS, Format::R8G8B8A8_UNORM),
            (DxgiFormat::R8G8B8A8_UNORM_SRGB, Format::R8G8B8A8_UNORM),
        ] {
            let format = from_dxgi(dxgi);

            assert_eq!(format, Some(expected));
        }

        // dds does not map this typeless format yet; the pipeline treats it as RG8 UNORM.
        assert_eq!(
            from_dxgi(DxgiFormat::R8G8_TYPELESS),
            Some(Format::R8G8_UNORM)
        );
    }

    #[test]
    fn processing_support_is_narrower_than_dds_format_mapping() {
        assert_eq!(
            processable_format(Format::BC1_UNORM),
            Some(Format::BC1_UNORM)
        );
        assert_eq!(processable_format(Format::R8_UNORM), Some(Format::R8_UNORM));
        assert_eq!(
            processable_format(Format::R32G32B32_FLOAT),
            Some(Format::R32G32B32_FLOAT)
        );
        assert_eq!(processable_format(Format::B8G8R8X8_UNORM), None);
    }

    #[test]
    fn unsupported_dxgi_values_have_no_dds_format() {
        assert_eq!(from_dxgi(DxgiFormat::R8G8B8A8_UINT), None);
    }
}
