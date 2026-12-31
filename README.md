# keypaste-cbor

A small Rust encoder and decoder for programs that know the shape of their
messages and need the same values to produce the same bytes.

## Why this CBOR?

- **Predictable memory use.** Write into your own buffer or measure the exact
  size first. The codec allocates nothing on the heap. It borrows text and
  byte strings directly from the input.
- **One encoding for each supported value.** The decoder rejects longer
  spellings of integers and lengths. Calling `finish()` catches incomplete
  items and trailing bytes.
- **Compact binary fields.** A 32-byte digest takes 34 bytes including its
  CBOR header. A JSON string holding the same digest in hexadecimal takes 66
  bytes including the quotes.
- **Zero dependencies.** The crate uses Rust `core`, supports `no_std` and
  forbids unsafe code.
- **Open for reuse.** The [MIT license](https://github.com/keypaste/cbor/blob/main/LICENSE) covers the implementation.
  The bytes follow a subset of the [CBOR standard](https://www.rfc-editor.org/info/rfc8949/).

Choose this crate when you know the schema and can supply a contiguous
buffer. Your program chooses the field order and checks what each field means. For maps, floats
or automatic conversion of Rust types, see the [library comparison](https://github.com/keypaste/cbor/blob/main/DESIGN.md).

## Supported values

The supported subset follows [RFC 8949 §4.2.1](https://www.rfc-editor.org/rfc/rfc8949.html#section-4.2.1).
It includes unsigned integers through `u64::MAX`, opaque byte strings, UTF-8
text, arrays, Booleans and null. Integers and lengths use their shortest
encoding. All lengths are definite. Negative integers, maps, tags, floats
and other simple values are outside the subset.

## Example

Use the same function to measure an item and write it. If you already have
enough space, you can skip the sizing pass.

```rust
use keypaste_cbor::{Decoder, Encoder, Result};

fn encode(e: &mut Encoder<'_>) -> Result<()> {
    e.array(3)?;
    e.uint(24)?;
    e.text("hi")?;
    e.null()
}

fn main() -> Result<()> {
    let mut size = Encoder::sizing();
    encode(&mut size)?;
    let mut buffer = [0; 7];
    assert_eq!(size.finish()?, buffer.len());

    let mut writer = Encoder::new(&mut buffer);
    encode(&mut writer)?;
    let written = writer.finish()?;
    assert_eq!(&buffer[..written], &[0x83, 0x18, 0x18, 0x62, b'h', b'i', 0xf6]);

    let mut reader = Decoder::new(&buffer[..written]);
    assert_eq!(reader.array()?, 3);
    assert_eq!(reader.uint()?, 24);
    assert_eq!(reader.text()?, "hi");
    assert!(reader.is_null());
    reader.null()?;
    reader.finish()
}
```

## Limits and validation

Each array header declares how many items follow. Read or write its elements
in order. The caller checks any required array lengths and field types.
The fixed stack allows 16 nested arrays, counting the outermost array and
any empty inner array. Strings and array counts must fit in `usize`. Each
pending item needs at least one byte, including siblings in outer arrays.
Both cursors reject lengths that cannot fit in the remaining space.

A failed read or write leaves the cursor and output unchanged. Earlier
successful writes remain in the buffer. Propagate each error and call
`finish()` before using the result. It checks that exactly one item is
complete. The decoder also rejects any trailing bytes.

See the [design comparison](https://github.com/keypaste/cbor/blob/main/DESIGN.md) for the alternatives and testing strategy.
