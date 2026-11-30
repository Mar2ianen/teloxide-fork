#[path = "utf16_offset.rs"]
mod utf16_offset;

lean_rust::lean! {
    #[lean(imports = ["Spec.AeneasLookup"])]
    pub mod utf16_spec;
    r#"
    open Aeneas Aeneas.Std

    def byte_offset
        (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
        Option Std.Usize :=
      Teloxide.Utf16.byteOffset boundaries utf16

    def byte_range
        (boundaries : Slice (Std.Usize × Std.Usize))
        (offset length : Std.Usize) : Option (Std.Usize × Std.Usize) :=
      Teloxide.Utf16.byteRange boundaries offset length
    "#
}

#[lean_rust::model(
    refines = utf16_spec::byte_offset,
    requires = "Teloxide.Utf16.strictlyIncreasing",
    check = false
)]
pub fn model_byte_offset_in(
    boundaries: &[(usize, usize)],
    utf16: usize,
) -> Option<usize> {
    utf16_offset::byte_offset_in(boundaries, utf16)
}

#[lean_rust::model(
    refines = utf16_spec::byte_range,
    requires = "Teloxide.Utf16.strictlyIncreasingRange",
    check = false
)]
pub fn model_byte_range_in(
    boundaries: &[(usize, usize)],
    offset: usize,
    length: usize,
) -> Option<(usize, usize)> {
    utf16_offset::byte_range_in(boundaries, offset, length)
}
