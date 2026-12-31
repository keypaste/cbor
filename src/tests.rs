use crate::{Decoder, Encoder, Error, Result};

#[test]
fn borrow_strings_across_reads_and_recover_from_a_type_mismatch() -> Result<()> {
    let input = [0x82, 0x42, 0xff, 0, 0x63, 0xe6, 0xb0, 0xb4];
    let mut d = Decoder::new(&input);
    d.array()?;
    assert_eq!(d.text(), Err(Error::UnexpectedType));
    let bytes = d.bytes()?;
    let text = d.text()?;
    d.finish()?;
    assert!(core::ptr::eq(bytes, &input[2..4]));
    assert!(core::ptr::eq(text.as_bytes(), &input[5..]));
    Ok(())
}

#[test]
fn reject_nonminimal_arguments_and_invalid_headers() {
    for input in [
        &[0x18, 23][..],
        &[0x19, 0, 255],
        &[0x1a, 0, 0, 255, 255],
        &[0x1b, 0, 0, 0, 0, 255, 255, 255, 255],
    ] {
        assert_eq!(Decoder::new(input).uint(), Err(Error::NonMinimal));
    }
    for first in 0x1c..=0x1f {
        assert_eq!(Decoder::new(&[first]).uint(), Err(Error::InvalidHead));
    }
    assert_eq!(Decoder::new(&[0x5f, 0xff]).bytes(), Err(Error::InvalidHead));
    assert_eq!(Decoder::new(&[0x7f, 0xff]).text(), Err(Error::InvalidHead));
    assert_eq!(Decoder::new(&[0x9f, 0xff]).array(), Err(Error::InvalidHead));
}

#[test]
fn unsupported_types_are_never_consumed() {
    for first in [0x20, 0xa0, 0xc0, 0xf7, 0xf8, 0xf9, 0xfa, 0xfb, 0xff] {
        let input = [first, 0x16, 0, 0, 0, 0, 0, 0, 0];
        let mut d = Decoder::new(&input);
        assert!(d.array().is_err());
        assert!(d.bytes().is_err());
        assert!(d.text().is_err());
        assert!(d.uint().is_err());
        assert!(d.boolean().is_err());
        assert!(d.null().is_err());
        assert_eq!(d.finish(), Err(Error::Incomplete));
    }
}

#[test]
fn lengths_must_leave_room_for_siblings() -> Result<()> {
    let mut d = Decoder::new(&[0x82, 0x81, 0]);
    d.array()?;
    assert_eq!(d.array(), Err(Error::Truncated));

    assert_eq!(
        Encoder::sizing().array(usize::MAX),
        Err(Error::LengthOverflow)
    );

    let mut tiny = [0xcc; 2];
    assert_eq!(
        Encoder::new(&mut tiny).uint(256),
        Err(Error::OutputTooSmall)
    );
    assert_eq!(tiny, [0xcc; 2]);

    let mut buf = [0xcc; 4];
    let mut e = Encoder::new(&mut buf);
    e.array(2)?;
    assert_eq!(e.bytes(&[0, 1]), Err(Error::OutputTooSmall));
    e.array(0)?;
    e.null()?;
    assert_eq!(e.finish()?, 3);
    assert_eq!(buf, [0x82, 0x80, 0xf6, 0xcc]);
    Ok(())
}

#[test]
fn require_exactly_one_complete_item() -> Result<()> {
    assert_eq!(Encoder::sizing().finish(), Err(Error::Incomplete));
    assert_eq!(Decoder::new(&[]).finish(), Err(Error::Incomplete));
    let mut e = Encoder::sizing();
    e.array(1)?;
    assert_eq!(e.finish(), Err(Error::Incomplete));
    let mut d = Decoder::new(&[0x81, 0]);
    d.array()?;
    assert_eq!(d.finish(), Err(Error::Incomplete));

    let mut e = Encoder::sizing();
    e.array(0)?;
    assert_eq!(e.null(), Err(Error::TrailingData));
    let mut d = Decoder::new(&[0x80, 0xf6]);
    d.array()?;
    assert_eq!(d.null(), Err(Error::TrailingData));
    assert_eq!(d.finish(), Err(Error::TrailingData));
    Ok(())
}

#[test]
fn depth_includes_empty_arrays_and_unwinds_after_the_last_element() -> Result<()> {
    let mut input = [0x81; 16 + 2];
    input[0] = 0x82;
    input[16] = 0x80;
    input[16 + 1] = 0x80;
    let mut d = Decoder::new(&input);
    let mut e = Encoder::sizing();
    for _ in 0..16 {
        e.array(d.array()?)?;
    }
    assert_eq!(d.array(), Err(Error::DepthLimit));
    assert_eq!(e.array(0), Err(Error::DepthLimit));

    input[16] = 0x00;
    let mut d = Decoder::new(&input);
    for _ in 0..16 {
        d.array()?;
    }
    e.uint(d.uint()?)?;
    e.array(d.array()?)?;
    d.finish()?;
    assert_eq!(e.finish()?, input.len());
    Ok(())
}

#[test]
fn empty_leaf_releases_its_parent_before_a_deep_sibling() -> Result<()> {
    let mut input = [0x81; 18];
    input[13..].copy_from_slice(&[0x82, 0x81, 0x80, 0x81, 0x80]);
    let mut out = [0; 18];
    let mut d = Decoder::new(&input);
    let mut e = Encoder::new(&mut out);
    for byte in input {
        let count = usize::from(byte - 0x80);
        assert_eq!(d.array()?, count);
        e.array(count)?;
    }
    d.finish()?;
    assert_eq!(e.finish()?, input.len());
    assert_eq!(out, input);
    Ok(())
}
