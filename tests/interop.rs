// RFC 8949 §§3, 4.2.1 and Appendix A. Each direction is checked against fixed wire bytes.
use keypaste_cbor::{Decoder, Encoder, Error};

fn check_encoding(wire: &[u8], emit: impl Fn(&mut Encoder<'_>)) {
    let mut size = Encoder::sizing();
    emit(&mut size);
    assert_eq!(size.finish().unwrap(), wire.len());

    let mut output = vec![0xa5; wire.len()];
    let mut encoder = Encoder::new(&mut output);
    emit(&mut encoder);
    assert_eq!(encoder.finish().unwrap(), wire.len());
    assert_eq!(output, wire);
}

#[test]
fn unsigned_integer_widths() {
    let cases: &[(u64, &[u8])] = &[
        (0, &[0x00]),
        (23, &[0x17]),
        (24, &[0x18, 0x18]),
        (255, &[0x18, 0xff]),
        (256, &[0x19, 1, 0]),
        (65_535, &[0x19, 0xff, 0xff]),
        (65_536, &[0x1a, 0, 1, 0, 0]),
        (4_294_967_295, &[0x1a, 0xff, 0xff, 0xff, 0xff]),
        (4_294_967_296, &[0x1b, 0, 0, 0, 1, 0, 0, 0, 0]),
        (0x0102_0304_0506_0708, &[0x1b, 1, 2, 3, 4, 5, 6, 7, 8]),
        (
            u64::MAX,
            &[0x1b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
        ),
    ];
    for &(value, wire) in cases {
        check_encoding(wire, |e| e.uint(value).unwrap());
        let mut d = Decoder::new(wire);
        assert_eq!(d.uint().unwrap(), value);
        d.finish().unwrap();
        for end in 0..wire.len() {
            assert_eq!(Decoder::new(&wire[..end]).uint(), Err(Error::Truncated));
        }
    }
}

#[test]
fn string_and_array_lengths() {
    // The same argument encodes byte counts for strings and element counts for arrays.
    let cases: &[(usize, [u8; 3], &[u8])] = &[
        (0, [0x40, 0x60, 0x80], &[]),
        (23, [0x57, 0x77, 0x97], &[]),
        (24, [0x58, 0x78, 0x98], &[0x18]),
        (255, [0x58, 0x78, 0x98], &[0xff]),
        (256, [0x59, 0x79, 0x99], &[1, 0]),
        (65_535, [0x59, 0x79, 0x99], &[0xff, 0xff]),
        (65_536, [0x5a, 0x7a, 0x9a], &[0, 1, 0, 0]),
    ];
    for &(len, [bytes, text, array], argument) in cases {
        let payload = "x".repeat(len);
        let mut wire = [&[bytes][..], argument, payload.as_bytes()].concat();
        check_encoding(&wire, |e| e.bytes(payload.as_bytes()).unwrap());
        let mut d = Decoder::new(&wire);
        assert_eq!(d.bytes().unwrap(), payload.as_bytes());
        d.finish().unwrap();

        wire[0] = text;
        check_encoding(&wire, |e| e.text(&payload).unwrap());
        let mut d = Decoder::new(&wire);
        assert_eq!(d.text().unwrap(), payload);
        d.finish().unwrap();

        wire[0] = array;
        wire[1 + argument.len()..].fill(0xf6);
        check_encoding(&wire, |e| {
            e.array(len).unwrap();
            for _ in 0..len {
                e.null().unwrap();
            }
        });
        let mut d = Decoder::new(&wire);
        assert_eq!(d.array().unwrap(), len);
        for _ in 0..len {
            d.null().unwrap();
        }
        d.finish().unwrap();
    }
}

#[test]
fn one_complete_nested_item() {
    let wire = b"\x84\x80\x83\xf4\xf5\xf6\x42\xc0\xae\x66\xc2\xa2\xf0\x90\x85\x91";
    check_encoding(wire, |e| {
        e.array(4).unwrap();
        e.array(0).unwrap();
        e.array(3).unwrap();
        e.boolean(false).unwrap();
        e.boolean(true).unwrap();
        e.null().unwrap();
        e.bytes(&[0xc0, 0xae]).unwrap();
        e.text("¢𐅑").unwrap();
    });
    let decode = |input: &[u8]| {
        let mut d = Decoder::new(input);
        assert_eq!(d.array()?, 4);
        assert_eq!(d.array()?, 0);
        assert_eq!(d.array()?, 3);
        assert!(!d.is_null());
        assert!(!d.boolean()?);
        assert!(d.boolean()?);
        let saw_null = d.is_null();
        d.null()?;
        assert!(saw_null);
        assert_eq!(d.bytes()?, [0xc0, 0xae]);
        assert_eq!(d.text()?, "¢𐅑");
        d.finish()
    };
    decode(wire).unwrap();
    for end in 0..wire.len() {
        assert_eq!(decode(&wire[..end]), Err(Error::Truncated), "{end} bytes");
    }
    assert_eq!(
        decode(&[&wire[..], &[0xf6]].concat()),
        Err(Error::TrailingData)
    );
    assert_eq!(
        Decoder::new(&[0x62, 0xc0, 0xae]).text(),
        Err(Error::InvalidUtf8)
    );
}

#[test]
fn incomplete_length_or_payload() {
    let mut wire = [0xff; 9];
    for end in 1..=wire.len() {
        wire[0] = 0x5b;
        assert!(Decoder::new(&wire[..end]).bytes().is_err());
        wire[0] = 0x7b;
        assert!(Decoder::new(&wire[..end]).text().is_err());
        wire[0] = 0x9b;
        assert!(Decoder::new(&wire[..end]).array().is_err());
    }
}

#[test]
fn nonminimal_lengths_with_complete_payloads() {
    for (bytes, text, array, width) in [
        (0x58, 0x78, 0x98, 1),
        (0x59, 0x79, 0x99, 2),
        (0x5a, 0x7a, 0x9a, 4),
        (0x5b, 0x7b, 0x9b, 8),
    ] {
        let mut wire = vec![0; width + 2];
        wire[width] = 1;
        wire[0] = bytes;
        assert_eq!(Decoder::new(&wire).bytes(), Err(Error::NonMinimal));
        wire[0] = text;
        assert_eq!(Decoder::new(&wire).text(), Err(Error::NonMinimal));
        wire[0] = array;
        assert_eq!(Decoder::new(&wire).array(), Err(Error::NonMinimal));
    }
}
