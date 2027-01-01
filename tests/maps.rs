// Maps with unsigned integer keys, RFC 8949 §4.2.1 and Appendix A.
use keypaste_cbor::{Decoder, Encoder, Error, MAX_DEPTH, Result};

// Re-encodes the next value through the typed calls. A failed read consumes nothing.
fn copy(d: &mut Decoder<'_>, e: &mut Encoder<'_>) -> Result<()> {
    match d.uint() {
        Ok(v) => return e.uint(v),
        Err(Error::UnexpectedType) => {}
        Err(other) => return Err(other),
    }
    if let Ok(v) = d.bytes() {
        e.bytes(v)
    } else if let Ok(v) = d.text() {
        e.text(v)
    } else if let Ok(v) = d.boolean() {
        e.boolean(v)
    } else if d.null().is_ok() {
        e.null()
    } else if let Ok(count) = d.array() {
        e.array(count)?;
        (0..count).try_for_each(|_| copy(d, e))
    } else {
        let count = d.map()?;
        e.map(count)?;
        (0..count * 2).try_for_each(|_| copy(d, e))
    }
}

fn skip_all(input: &[u8]) -> Result<()> {
    let mut d = Decoder::new(input);
    let value = d.skip()?;
    d.finish()?;
    assert_eq!(value, input);
    Ok(())
}

fn round_trip(wire: &[u8]) {
    let mut out = vec![0; wire.len()];
    let mut d = Decoder::new(wire);
    let mut e = Encoder::new(&mut out);
    copy(&mut d, &mut e).unwrap();
    d.finish().unwrap();
    assert_eq!(e.finish().unwrap(), wire.len());
    assert_eq!(out, wire);
    skip_all(wire).unwrap();
}

// Puts `inner` under `levels` containers, alternating arrays and one-pair maps.
fn wrap(levels: usize, inner: &[u8]) -> Vec<u8> {
    let mut wire = Vec::new();
    for level in 0..levels {
        if level % 2 == 0 {
            wire.push(0x81);
        } else {
            wire.extend([0xa1, 0x00]);
        }
    }
    wire.extend(inner);
    wire
}

fn open(e: &mut Encoder<'_>, levels: usize) {
    for level in 0..levels {
        if level % 2 == 0 {
            e.array(1).unwrap();
        } else {
            e.map(1).unwrap();
            e.uint(0).unwrap();
        }
    }
}

#[test]
fn rfc_examples() {
    round_trip(&[0xa0]);
    round_trip(&[0xa2, 0x01, 0x02, 0x03, 0x04]);
    let mut d = Decoder::new(&[0xa2, 0x01, 0x02, 0x03, 0x04]);
    assert_eq!(d.map(), Ok(2));
    for expected in 1..=4 {
        assert_eq!(d.uint(), Ok(expected));
    }
    d.finish().unwrap();
    // Appendix A maps with text keys are outside the subset.
    for wire in [
        &b"\xa2\x61a\x01\x61b\x82\x02\x03"[..],
        b"\x82\x61a\xa1\x61b\x61c",
        b"\xbf\x61a\x01\xff",
    ] {
        assert!(skip_all(wire).is_err(), "{wire:x?}");
    }
}

#[test]
fn keys_must_increase_at_every_level() {
    for levels in 0..MAX_DEPTH {
        for second in [0u8, 1] {
            let wire = wrap(levels, &[0xa2, 0x01, 0x00, second, 0x00]);
            assert_eq!(skip_all(&wire), Err(Error::KeyOrder), "{levels}");

            let mut e = Encoder::sizing();
            open(&mut e, levels);
            e.map(2).unwrap();
            e.uint(1).unwrap();
            e.uint(0).unwrap();
            assert_eq!(e.uint(second.into()), Err(Error::KeyOrder), "{levels}");
            // The refused key changed nothing.
            e.uint(2).unwrap();
            e.uint(0).unwrap();
            assert_eq!(e.finish(), Ok(wire.len()));
        }
    }
}

#[test]
fn each_map_has_its_own_order() {
    // A nested map may use keys below or above its parent's.
    round_trip(&[0xa2, 0x05, 0xa1, 0x01, 0x00, 0x06, 0x00]);
    round_trip(&[0xa2, 0x05, 0xa1, 0x09, 0x00, 0x06, 0x00]);
    // Sibling maps start over.
    round_trip(&[0x82, 0xa1, 0x05, 0x00, 0xa1, 0x01, 0x00]);
    // The parent's last key survives a nested map.
    for inner in [0x01, 0x09] {
        let wire = [0xa2, 0x05, 0xa1, inner, 0x00, 0x04, 0x00];
        assert_eq!(skip_all(&wire), Err(Error::KeyOrder));
    }
    // Values do not take part in the order.
    round_trip(&[0xa2, 0x01, 0x09, 0x02, 0x00]);
    // Numeric order holds across argument widths.
    round_trip(&[0xa3, 0x17, 0, 0x18, 0x18, 0, 0x19, 1, 0, 0]);
}

#[test]
fn keys_must_be_unsigned_integers() {
    for key in [
        &[0x20][..],
        &[0x40],
        &[0x60],
        &[0x80],
        &[0xa0],
        &[0xc0, 0x00],
        &[0xf4],
        &[0xf6],
    ] {
        let wire = [&[0xa1], key, &[0x00]].concat();
        assert_eq!(skip_all(&wire), Err(Error::UnexpectedType), "{wire:x?}");
    }
    let mut e = Encoder::sizing();
    e.map(1).unwrap();
    assert_eq!(e.text(""), Err(Error::UnexpectedType));
    assert_eq!(e.bytes(&[]), Err(Error::UnexpectedType));
    assert_eq!(e.array(0), Err(Error::UnexpectedType));
    assert_eq!(e.map(0), Err(Error::UnexpectedType));
    assert_eq!(e.boolean(true), Err(Error::UnexpectedType));
    assert_eq!(e.null(), Err(Error::UnexpectedType));
    e.uint(0).unwrap();
    e.null().unwrap();
    assert_eq!(e.finish(), Ok(3));
}

#[test]
fn longer_and_indefinite_spellings() {
    assert_eq!(Decoder::new(&[0xb8, 0]).map(), Err(Error::NonMinimal));
    assert_eq!(Decoder::new(&[0xb9, 0, 0]).map(), Err(Error::NonMinimal));
    assert_eq!(skip_all(&[0xa1, 0x18, 1, 0]), Err(Error::NonMinimal));
    assert_eq!(Decoder::new(&[0xbf, 0xff]).map(), Err(Error::InvalidHead));
    assert_eq!(skip_all(&[0xbf, 0xff]), Err(Error::InvalidHead));
}

#[test]
fn hostile_counts() {
    for (wire, error) in [
        (&[0xa1][..], Error::Truncated),
        (&[0xa1, 0x00], Error::Truncated),
        (&[0xb9, 0xff, 0xff, 0, 0], Error::Truncated),
        (
            &[0xbb, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            if usize::BITS == 64 {
                Error::Truncated
            } else {
                Error::LengthOverflow
            },
        ),
        (&[0xbb, 0x80, 0, 0, 0, 0, 0, 0, 0], Error::LengthOverflow),
        (
            &[0xbb, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            Error::LengthOverflow,
        ),
    ] {
        assert_eq!(Decoder::new(wire).map(), Err(error), "{wire:x?}");
        assert_eq!(skip_all(wire), Err(error), "{wire:x?}");
    }
    // Pairs still owed by an outer map count against the input.
    let mut d = Decoder::new(&[0xa2, 0x00, 0xa1, 0x00, 0x00]);
    d.map().unwrap();
    d.uint().unwrap();
    assert_eq!(d.map(), Err(Error::Truncated));
    assert_eq!(
        Encoder::sizing().map(usize::MAX),
        Err(Error::LengthOverflow)
    );
}

#[test]
fn missing_values() {
    let mut e = Encoder::sizing();
    e.map(1).unwrap();
    assert_eq!(e.finish(), Err(Error::Incomplete));
    let mut e = Encoder::sizing();
    e.map(1).unwrap();
    e.uint(0).unwrap();
    assert_eq!(e.finish(), Err(Error::Incomplete));
    let mut e = Encoder::sizing();
    e.map(0).unwrap();
    assert_eq!(e.uint(0), Err(Error::TrailingData));
}

#[test]
fn depth_limit() {
    for inner in [&[0x00][..], &[0xa0][..]] {
        let levels = MAX_DEPTH - usize::from(inner == [0xa0]);
        round_trip(&wrap(levels, inner));
    }
    let mut maps = [0xa1, 0x00].repeat(MAX_DEPTH);
    maps.push(0x00);
    round_trip(&maps);
    for inner in [&[0x80][..], &[0xa0][..]] {
        assert_eq!(skip_all(&wrap(MAX_DEPTH, inner)), Err(Error::DepthLimit));
    }
    let mut e = Encoder::sizing();
    open(&mut e, MAX_DEPTH);
    assert_eq!(e.map(0), Err(Error::DepthLimit));
    assert_eq!(e.array(0), Err(Error::DepthLimit));
    e.uint(0).unwrap();
    e.finish().unwrap();
}

#[test]
fn truncation_at_every_byte() {
    let wire = b"\xa3\x00\x82\xa1\x18\x18\x63abc\xa0\x17\x42\x01\x02\x19\x01\x00\xa1\x00\x81\xf6";
    round_trip(wire);
    for end in 0..wire.len() {
        assert_eq!(skip_all(&wire[..end]), Err(Error::Truncated), "{end}");
        let mut out = [0; 64];
        let mut d = Decoder::new(&wire[..end]);
        assert!(copy(&mut d, &mut Encoder::new(&mut out)).is_err(), "{end}");
    }
}

#[test]
fn skip_returns_one_value_in_place() {
    let wire = [0xa2, 0x01, 0x82, 0xa1, 0x00, 0x61, b'x', 0xf5, 0x02, 0x80];
    let mut d = Decoder::new(&wire);
    d.map().unwrap();
    assert_eq!(d.uint(), Ok(1));
    let value = d.skip().unwrap();
    assert!(core::ptr::eq(value, &wire[2..8]));
    assert_eq!(d.skip(), Ok(&wire[8..9]));
    assert_eq!(d.skip(), Ok(&wire[9..]));
    assert_eq!(d.skip(), Err(Error::Truncated));
    d.finish().unwrap();
}

#[test]
fn skip_is_as_strict_as_reading_and_consumes_nothing_on_failure() {
    for (value, error) in [
        (&[0x82, 0x00, 0x18, 0x01][..], Error::NonMinimal),
        (&[0x81, 0x61, 0xff], Error::InvalidUtf8),
        (&[0x81, 0x20], Error::UnexpectedType),
        (&[0x81, 0xf7], Error::UnexpectedType),
        (&[0x81, 0xa2, 0x01, 0x00, 0x00, 0x00], Error::KeyOrder),
    ] {
        let wire = [&[0x82], value, &[0x00]].concat();
        let mut d = Decoder::new(&wire);
        d.array().unwrap();
        assert_eq!(d.skip(), Err(error), "{value:x?}");
        assert_eq!(d.array().map(|_| ()), Ok(()), "{value:x?}");
    }
    // A key that is skipped still takes part in the order.
    let mut d = Decoder::new(&[0xa2, 0x02, 0x00, 0x01, 0x00]);
    d.map().unwrap();
    d.skip().unwrap();
    d.skip().unwrap();
    assert_eq!(d.skip(), Err(Error::KeyOrder));
}

#[test]
fn every_short_accepted_input_re_encodes_to_the_same_bytes() {
    const ALPHABET: [u8; 12] = [
        0x00, 0x01, 0x18, 0x41, 0x61, 0x81, 0x82, 0xa0, 0xa1, 0xa2, 0xf6, 0xff,
    ];
    let mut accepted = 0;
    for len in 1..=6 {
        for mut number in 0..ALPHABET.len().pow(len) {
            let mut input = [0; 6];
            let input = &mut input[..len as usize];
            for byte in input.iter_mut() {
                *byte = ALPHABET[number % ALPHABET.len()];
                number /= ALPHABET.len();
            }
            let mut out = [0; 6];
            let mut d = Decoder::new(input);
            let mut e = Encoder::new(&mut out);
            let typed = copy(&mut d, &mut e).and_then(|()| d.finish());
            assert_eq!(typed.is_ok(), skip_all(input).is_ok(), "{input:x?}");
            if typed.is_ok() {
                assert_eq!(e.finish(), Ok(input.len()), "{input:x?}");
                assert_eq!(&out[..input.len()], input);
                accepted += 1;
            }
        }
    }
    assert!(accepted > 1000, "{accepted}");
}

#[test]
fn skip_then_raw_gives_identical_bytes() {
    let wire = b"\xa2\x01\x82\xa1\x18\x18\x63abc\xf5\x18\x19\x42\x01\x02";
    let copy_raw = |out: &mut Encoder<'_>| {
        let mut d = Decoder::new(wire);
        out.map(d.map()?)?;
        for _ in 0..4 {
            out.raw(d.skip()?)?;
        }
        d.finish()
    };
    let mut size = Encoder::sizing();
    copy_raw(&mut size).unwrap();
    assert_eq!(size.finish(), Ok(wire.len()));
    let mut out = [0; 16];
    let mut e = Encoder::new(&mut out);
    copy_raw(&mut e).unwrap();
    assert_eq!(e.finish(), Ok(wire.len()));
    assert_eq!(&out, wire);
}

#[test]
fn raw_takes_exactly_one_value_and_writes_nothing_on_failure() {
    let mut out = [0xcc; 4];
    let mut e = Encoder::new(&mut out);
    e.array(1).unwrap();
    for (item, error) in [
        (&[][..], Error::Truncated),
        (&[0x81], Error::Truncated),
        (&[0x00, 0x00], Error::TrailingData),
        (&[0x80, 0x00], Error::TrailingData),
        (&[0x18, 0x01], Error::NonMinimal),
        (&[0x20], Error::UnexpectedType),
        (&[0xa2, 0x01, 0x00, 0x00, 0x00], Error::KeyOrder),
        (&[0x43, 1, 2, 3], Error::OutputTooSmall),
    ] {
        assert_eq!(e.raw(item), Err(error), "{item:x?}");
    }
    e.raw(&[0x00]).unwrap();
    assert_eq!(e.raw(&[0x00]), Err(Error::TrailingData));
    assert_eq!(e.finish(), Ok(2));
    assert_eq!(out, [0x81, 0x00, 0xcc, 0xcc]);
}

#[test]
fn raw_respects_the_depth_where_it_is_written() {
    for levels in 0..=MAX_DEPTH {
        let room = MAX_DEPTH - levels;
        let mut e = Encoder::sizing();
        open(&mut e, levels);
        for empty in [0x80, 0xa0] {
            let deep = wrap(room, &[empty]);
            assert_eq!(e.raw(&deep), Err(Error::DepthLimit), "{levels}");
        }
        e.raw(&wrap(room, &[0x00])).unwrap();
        e.finish().unwrap();
    }
}

#[test]
fn raw_keys_obey_the_order() {
    let mut e = Encoder::sizing();
    e.map(2).unwrap();
    assert_eq!(e.raw(&[0x60]), Err(Error::UnexpectedType));
    assert_eq!(e.raw(&[0x80]), Err(Error::UnexpectedType));
    e.raw(&[0x05]).unwrap();
    e.raw(&[0xa1, 0x09, 0x00]).unwrap();
    assert_eq!(e.raw(&[0x05]), Err(Error::KeyOrder));
    assert_eq!(e.uint(4), Err(Error::KeyOrder));
    e.raw(&[0x06]).unwrap();
    e.null().unwrap();
    assert_eq!(e.finish(), Ok(7));
}
