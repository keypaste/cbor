# Choosing a CBOR interface

This crate serves programs that already know the shape of one bounded message
and need repeatable bytes. A decoder borrows the input. A writer fills a
slice. Either cursor keeps the number of remaining elements at each array
depth. That keeps working memory independent of the number of array members.
Applications decide what each position means and bound their own allocations.

## Approaches

| Interface | Where it works well | Tradeoff for a fixed layout |
|---|---|---|
| [minicbor](https://docs.rs/minicbor/latest/minicbor/) offers typed cursors, a tokenizer and optional derives | Precise control over byte strings, types and sizes, including on small devices | Closest existing fit. A consumer still has to enforce its allowed encodings, nesting and field lengths. |
| [Ciborium](https://docs.rs/ciborium/latest/ciborium/) uses Serde over readers and writers | Mapping Rust types to a stream with little manual code | The chosen Serde representation becomes part of the wire contract. A field rename or type change needs a byte-level test. |
| [cbor4ii](https://docs.rs/cbor4ii/latest/cbor4ii/) separates a low-level core from Serde | Projects needing both borrowed input and an optional generic mapping | More interfaces to maintain if building a similar library. |
| [dCBOR](https://docs.rs/dcbor/latest/dcbor/) defines a richer deterministic profile | Interchange when both ends already use those rules | Its additional representation rules would become part of the protocol. |
| This crate uses fixed-depth, typed cursors | Small, bounded messages with an explicit schema | Every field is written and checked by hand. Input must be contiguous. Exact allocation may take two passes. |

For general-purpose CBOR, choose a library that covers the needed data model.
Extending this one to arbitrary values would lose much of its simplicity.
Maintaining a separate implementation also makes interoperability checks and
ongoing review our responsibility. These are interface comparisons. They
provide no speed ranking.

## What keeps bytes portable

The wire contract follows [RFC 8949](https://www.rfc-editor.org/info/rfc8949/)
and its [core deterministic requirements](https://www.rfc-editor.org/rfc/rfc8949.html#section-4.2.1)
within the [listed subset](README.md#limits-and-validation). A general CBOR
reader can decode the result. Some well-formed CBOR items are deliberately
rejected here. A protocol using these cursors should specify field order, fixed
byte lengths, evolution rules and a total message limit.

Run `cargo test --frozen` after changing either cursor. The integration tests
use expected bytes independent of the writer, including examples from
[Appendix A](https://www.rfc-editor.org/rfc/rfc8949.html#appendix-A).
The unit tests also exercise state after errors and the nesting limit.
Round trips alone can hide a shared reader and writer mistake.
