# keypaste-cbor

**A small CBOR codec for Rust that accepts only one way to write each value.**

## Why this library

A program that signs data or uses hashes as addresses needs the same value to give the same bytes each time. CBOR lets you write one value in more than one way: the number 5 can use one byte or nine. If one program accepts both and another refuses one, they do not agree about whether the same data is valid. This library refuses every form but the shortest, and every map with keys out of order.

| | This library | [minicbor](https://docs.rs/minicbor/latest/minicbor/) 2.3 |
|---|---|---|
| A number in a longer form | Refused | Accepted |
| Nesting | At most 16 levels | The caller sets the limit |
| `unsafe` code | None | Some |
| Types | The few listed below | Nearly all of CBOR, with derive macros |
| Use by others | Little so far | Wide |

Use minicbor for general CBOR. Use this library when the exact bytes matter and you know the shape of the data. Your program still checks what each field means.

It has no dependencies and supports `no_std`. Other programs can read its output with any CBOR library. The [design notes](https://github.com/keypaste/cbor/blob/main/DESIGN.md) compare more libraries.

## Supported values

The supported subset follows [RFC 8949 §4.2.1](https://www.rfc-editor.org/rfc/rfc8949.html#section-4.2.1).
It includes unsigned integers through `u64::MAX`, opaque byte strings, UTF-8
text, arrays, maps, Booleans and null. Integers and lengths use their shortest
encoding. Lengths are definite. Map keys are unsigned integers in strictly
increasing order. Negative integers, tags, floats and other simple values are
outside the subset.

## Example

Use the same function to measure an item and write it. If you already have
enough space, skip sizing.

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

Array headers count items; map headers count pairs. The caller checks
required lengths and field types. `skip()` returns one validated value;
`raw()` writes it.
The fixed stack allows 16 nested arrays and maps, including empty ones.
Lengths and item counts must fit in `usize`. Each
pending item needs at least one byte, including siblings in outer arrays.
Both cursors reject lengths that cannot fit.

A failed read or write leaves the cursor and output unchanged. Earlier
successful writes remain in the buffer. Propagate each error and call
`finish()` before using the result. It checks that exactly one item is
complete. The decoder also rejects any trailing bytes.

[MIT license](https://github.com/keypaste/cbor/blob/main/LICENSE)
