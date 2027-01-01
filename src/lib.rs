#![doc = include_str!("../README.md")]
#![no_std]
#![forbid(unsafe_code)]

use core::fmt;

/// Maximum number of nested arrays and maps, including the outermost and empty ones.
pub const MAX_DEPTH: usize = 16;

/// The result of one encoding or decoding operation.
pub type Result<T> = core::result::Result<T, Error>;

/// An encoding or decoding failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    OutputTooSmall,
    Truncated,
    LengthOverflow,
    UnexpectedType,
    InvalidHead,
    NonMinimal,
    InvalidUtf8,
    DepthLimit,
    KeyOrder,
    Incomplete,
    TrailingData,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OutputTooSmall => "output buffer is too small",
            Self::Truncated => "insufficient input for the declared CBOR data",
            Self::LengthOverflow => "CBOR length exceeds the platform size limit",
            Self::UnexpectedType => "unexpected or unsupported CBOR type",
            Self::InvalidHead => "reserved or indefinite CBOR argument",
            Self::NonMinimal => "CBOR argument uses more bytes than necessary",
            Self::InvalidUtf8 => "CBOR text contains invalid UTF-8",
            Self::DepthLimit => "CBOR nesting limit exceeded",
            Self::KeyOrder => "CBOR map key is not greater than the one before",
            Self::Incomplete => "expected another CBOR item",
            Self::TrailingData => "extra data after the top-level CBOR item",
        })
    }
}

impl core::error::Error for Error {}

const UINT: u8 = 0x00;
const BYTES: u8 = 0x40;
const TEXT: u8 = 0x60;
const ARRAY: u8 = 0x80;
const MAP: u8 = 0xa0;
const SIMPLE: u8 = 0xe0;
const FALSE: u8 = 0xf4;
const TRUE: u8 = 0xf5;
const NULL: u8 = 0xf6;

// What accept() needs to know about the next item.
#[derive(Clone, Copy)]
enum Item {
    Uint(u64),
    Array(usize),
    Map(usize),
    Other,
}

#[derive(Clone, Copy)]
enum Frame {
    Array,
    // Holds the last key read or written.
    Map(Option<u64>),
}

#[derive(Clone, Copy)]
struct Items {
    // Slot zero represents the single top-level item.
    slots: [usize; MAX_DEPTH + 1],
    frames: [Frame; MAX_DEPTH + 1],
    depth: usize,
    // Each pending item, including siblings in outer arrays, needs at least one byte.
    pending: usize,
}

impl Items {
    fn new() -> Self {
        let mut slots = [0; MAX_DEPTH + 1];
        slots[0] = 1;
        Self {
            slots,
            frames: [Frame::Array; MAX_DEPTH + 1],
            depth: 0,
            pending: 1,
        }
    }

    // One expected item with `depth` containers already around it.
    fn at_depth(depth: usize) -> Self {
        let mut items = Self::new();
        items.slots[0] = 0;
        items.slots[depth] = 1;
        items.depth = depth;
        items
    }

    fn accept(&mut self, item: Item, available: usize, shortage: Error) -> Result<()> {
        let siblings = self.pending.checked_sub(1).ok_or(Error::TrailingData)?;
        // A map owes two items per pair, so a key comes next when the number owed is even.
        let key = match self.frames[self.depth] {
            Frame::Map(last) if self.slots[self.depth].is_multiple_of(2) => {
                let Item::Uint(key) = item else {
                    return Err(Error::UnexpectedType);
                };
                if last.is_some_and(|last| key <= last) {
                    return Err(Error::KeyOrder);
                }
                Some(key)
            }
            _ => None,
        };
        let (frame, children) = match item {
            Item::Array(count) => (Frame::Array, Some(count)),
            Item::Map(count) => {
                let items = count.checked_mul(2).ok_or(Error::LengthOverflow)?;
                (Frame::Map(None), Some(items))
            }
            Item::Uint(_) | Item::Other => (Frame::Array, None),
        };
        if children.is_some() && self.depth == MAX_DEPTH {
            return Err(Error::DepthLimit);
        }
        let pending = siblings
            .checked_add(children.unwrap_or(0))
            .ok_or(Error::LengthOverflow)?;
        if pending > available {
            return Err(shortage);
        }

        self.pending = pending;
        self.slots[self.depth] -= 1;
        if key.is_some() {
            self.frames[self.depth] = Frame::Map(key);
        }
        if let Some(count) = children {
            self.depth += 1;
            self.slots[self.depth] = count;
            self.frames[self.depth] = frame;
        }
        while self.depth > 0 && self.slots[self.depth] == 0 {
            self.depth -= 1;
        }
        Ok(())
    }

    fn finish(self) -> Result<()> {
        if self.pending == 0 {
            Ok(())
        } else {
            Err(Error::Incomplete)
        }
    }
}

// RFC 8949 §3 encodes arguments below 24 directly in the initial byte.
fn representation(value: u64) -> (u8, usize) {
    match value {
        0..=23 => (value as u8, 0),
        24..=0xff => (24, 1),
        0x100..=0xffff => (25, 2),
        0x1_0000..=0xffff_ffff => (26, 4),
        _ => (27, 8),
    }
}

/// Writes a single CBOR item or measures its encoded length.
pub struct Encoder<'a> {
    output: Option<&'a mut [u8]>,
    written: usize,
    items: Items,
}

impl<'a> Encoder<'a> {
    /// Write into the supplied buffer, starting at byte zero.
    pub fn new(output: &'a mut [u8]) -> Self {
        Self {
            output: Some(output),
            written: 0,
            items: Items::new(),
        }
    }

    /// Count bytes without an output buffer.
    pub fn sizing() -> Encoder<'static> {
        Encoder {
            output: None,
            written: 0,
            items: Items::new(),
        }
    }

    fn write(&mut self, kind: u8, value: u64, data: &[u8]) -> Result<()> {
        let (info, width) = representation(value);
        let len = (1 + width)
            .checked_add(data.len())
            .ok_or(Error::LengthOverflow)?;
        let count = || usize::try_from(value).map_err(|_| Error::LengthOverflow);
        let item = match kind {
            UINT => Item::Uint(value),
            ARRAY => Item::Array(count()?),
            MAP => Item::Map(count()?),
            _ => Item::Other,
        };
        if let Some(target) = self.reserve(item, len)? {
            target[0] = kind | info;
            target[1..1 + width].copy_from_slice(&value.to_be_bytes()[8 - width..]);
            target[1 + width..].copy_from_slice(data);
        }
        Ok(())
    }

    // Accepts an item of `len` bytes and returns where to put them.
    fn reserve(&mut self, item: Item, len: usize) -> Result<Option<&mut [u8]>> {
        let start = self.written;
        let end = start.checked_add(len).ok_or(Error::LengthOverflow)?;
        let (capacity, shortage) = match &self.output {
            Some(buf) => (buf.len(), Error::OutputTooSmall),
            None => (usize::MAX, Error::LengthOverflow),
        };
        let available = capacity.checked_sub(end).ok_or(shortage)?;
        self.items.accept(item, available, shortage)?;
        self.written = end;
        Ok(self.output.as_mut().map(|buf| &mut buf[start..end]))
    }

    /// Write an unsigned integer.
    pub fn uint(&mut self, value: u64) -> Result<()> {
        self.write(UINT, value, &[])
    }

    /// Start an array. Follow with exactly `count` items.
    pub fn array(&mut self, count: usize) -> Result<()> {
        self.write(ARRAY, count as u64, &[])
    }

    /// Start a map. Follow with exactly `count` pairs, each a key and then its value.
    ///
    /// Write keys with [`Encoder::uint`], in strictly increasing order.
    pub fn map(&mut self, count: usize) -> Result<()> {
        self.write(MAP, count as u64, &[])
    }

    /// Write an opaque byte string.
    pub fn bytes(&mut self, data: &[u8]) -> Result<()> {
        self.write(BYTES, data.len() as u64, data)
    }

    /// Write a UTF-8 text string.
    pub fn text(&mut self, text: &str) -> Result<()> {
        self.write(TEXT, text.len() as u64, text.as_bytes())
    }

    /// Write a Boolean.
    pub fn boolean(&mut self, value: bool) -> Result<()> {
        self.write(SIMPLE, 20 + u64::from(value), &[])
    }

    /// Write null.
    pub fn null(&mut self) -> Result<()> {
        self.write(SIMPLE, 22, &[])
    }

    /// Write one already encoded value, such as one returned by [`Decoder::skip`].
    ///
    /// It must be as strict as a typed read and fit the depth left at this position.
    pub fn raw(&mut self, item: &[u8]) -> Result<()> {
        let mut check = Decoder {
            input: item,
            items: Items::at_depth(self.items.depth),
        };
        check.skip()?;
        check.finish()?;
        // Its contents are complete, so only an integer matters here, as a possible key.
        let kind = match argument(item, UINT) {
            Ok((value, _)) => Item::Uint(value),
            Err(_) => Item::Other,
        };
        if let Some(target) = self.reserve(kind, item.len())? {
            target.copy_from_slice(item);
        }
        Ok(())
    }

    /// Require one complete item and return the number of bytes written or measured.
    pub fn finish(self) -> Result<usize> {
        self.items.finish()?;
        Ok(self.written)
    }
}

fn argument(input: &[u8], kind: u8) -> Result<(u64, &[u8])> {
    let (&first, rest) = input.split_first().ok_or(Error::Truncated)?;
    if first & 0xe0 != kind {
        return Err(Error::UnexpectedType);
    }
    let info = first & 0x1f;
    let width = match info {
        0..=23 => return Ok((u64::from(info), rest)),
        24..=27 => 1 << (info - 24),
        _ => return Err(Error::InvalidHead),
    };
    let (encoded, rest) = rest.split_at_checked(width).ok_or(Error::Truncated)?;
    let mut bytes = [0; 8];
    bytes[8 - width..].copy_from_slice(encoded);
    let value = u64::from_be_bytes(bytes);
    if representation(value).0 != info {
        return Err(Error::NonMinimal);
    }
    Ok((value, rest))
}

fn length(input: &[u8], kind: u8) -> Result<(usize, &[u8])> {
    let (value, rest) = argument(input, kind)?;
    Ok((
        usize::try_from(value).map_err(|_| Error::LengthOverflow)?,
        rest,
    ))
}

/// Reads a single CBOR item, borrowing strings from the input.
pub struct Decoder<'a> {
    input: &'a [u8],
    items: Items,
}

impl<'a> Decoder<'a> {
    /// Start at the first byte of the supplied input.
    pub fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            items: Items::new(),
        }
    }

    fn advance(&mut self, rest: &'a [u8], item: Item) -> Result<()> {
        self.items.accept(item, rest.len(), Error::Truncated)?;
        self.input = rest;
        Ok(())
    }

    /// Read an unsigned integer.
    pub fn uint(&mut self) -> Result<u64> {
        let (value, rest) = argument(self.input, UINT)?;
        self.advance(rest, Item::Uint(value))?;
        Ok(value)
    }

    /// Read an array header. Read the returned number of items next.
    pub fn array(&mut self) -> Result<usize> {
        let (count, rest) = length(self.input, ARRAY)?;
        self.advance(rest, Item::Array(count))?;
        Ok(count)
    }

    /// Read a map header and return its number of pairs.
    ///
    /// Read each key with [`Decoder::uint`] and then its value.
    pub fn map(&mut self) -> Result<usize> {
        let (count, rest) = length(self.input, MAP)?;
        self.advance(rest, Item::Map(count))?;
        Ok(count)
    }

    fn string(&self, kind: u8) -> Result<(&'a [u8], &'a [u8])> {
        let (len, rest) = length(self.input, kind)?;
        rest.split_at_checked(len).ok_or(Error::Truncated)
    }

    /// Borrow an opaque byte string.
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let (data, rest) = self.string(BYTES)?;
        self.advance(rest, Item::Other)?;
        Ok(data)
    }

    /// Validate and borrow a UTF-8 text string.
    pub fn text(&mut self) -> Result<&'a str> {
        let (data, rest) = self.string(TEXT)?;
        let text = core::str::from_utf8(data).map_err(|_| Error::InvalidUtf8)?;
        self.advance(rest, Item::Other)?;
        Ok(text)
    }

    /// Read a Boolean.
    pub fn boolean(&mut self) -> Result<bool> {
        let (&first, rest) = self.input.split_first().ok_or(Error::Truncated)?;
        let value = match first {
            FALSE => false,
            TRUE => true,
            _ => return Err(Error::UnexpectedType),
        };
        self.advance(rest, Item::Other)?;
        Ok(value)
    }

    /// Read null.
    pub fn null(&mut self) -> Result<()> {
        let (&first, rest) = self.input.split_first().ok_or(Error::Truncated)?;
        if first != NULL {
            return Err(Error::UnexpectedType);
        }
        self.advance(rest, Item::Other)
    }

    /// Validate one whole value, including everything inside it, and borrow its bytes.
    pub fn skip(&mut self) -> Result<&'a [u8]> {
        // Read through a copy so that a failure consumes nothing.
        let mut next = Self {
            input: self.input,
            items: self.items,
        };
        loop {
            match next.input.first().ok_or(Error::Truncated)? & 0xe0 {
                UINT => {
                    next.uint()?;
                }
                BYTES => {
                    next.bytes()?;
                }
                TEXT => {
                    next.text()?;
                }
                ARRAY => {
                    next.array()?;
                }
                MAP => {
                    next.map()?;
                }
                SIMPLE if matches!(next.input[0], FALSE | TRUE) => {
                    next.boolean()?;
                }
                _ => next.null()?,
            }
            if next.items.depth <= self.items.depth {
                break;
            }
        }
        let value = &self.input[..self.input.len() - next.input.len()];
        *self = next;
        Ok(value)
    }

    /// Check whether the next expected item is null without consuming it.
    pub fn is_null(&self) -> bool {
        self.items.pending != 0 && self.input.first() == Some(&NULL)
    }

    /// Require one complete item and no trailing bytes.
    pub fn finish(self) -> Result<()> {
        self.items.finish()?;
        if self.input.is_empty() {
            Ok(())
        } else {
            Err(Error::TrailingData)
        }
    }
}

#[cfg(test)]
mod tests;
