#![doc = include_str!("../README.md")]
#![no_std]
#![forbid(unsafe_code)]

use core::fmt;

/// Maximum number of nested arrays, including the outermost and empty arrays.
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
            Self::DepthLimit => "CBOR array nesting limit exceeded",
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
const SIMPLE: u8 = 0xe0;
const FALSE: u8 = 0xf4;
const TRUE: u8 = 0xf5;
const NULL: u8 = 0xf6;

struct Items {
    // Slot zero represents the single top-level item.
    slots: [usize; MAX_DEPTH + 1],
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
            depth: 0,
            pending: 1,
        }
    }

    fn accept(&mut self, children: Option<usize>, available: usize, shortage: Error) -> Result<()> {
        let siblings = self.pending.checked_sub(1).ok_or(Error::TrailingData)?;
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
        if let Some(count) = children {
            self.depth += 1;
            self.slots[self.depth] = count;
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
        let end = self
            .written
            .checked_add(1 + width)
            .and_then(|n| n.checked_add(data.len()))
            .ok_or(Error::LengthOverflow)?;
        let (capacity, shortage) = match &self.output {
            Some(buf) => (buf.len(), Error::OutputTooSmall),
            None => (usize::MAX, Error::LengthOverflow),
        };
        let available = capacity.checked_sub(end).ok_or(shortage)?;
        let children = if kind == ARRAY {
            Some(usize::try_from(value).map_err(|_| Error::LengthOverflow)?)
        } else {
            None
        };
        self.items.accept(children, available, shortage)?;
        if let Some(buf) = &mut self.output {
            let target = &mut buf[self.written..end];
            target[0] = kind | info;
            target[1..1 + width].copy_from_slice(&value.to_be_bytes()[8 - width..]);
            target[1 + width..].copy_from_slice(data);
        }
        self.written = end;
        Ok(())
    }

    /// Write an unsigned integer.
    pub fn uint(&mut self, value: u64) -> Result<()> {
        self.write(UINT, value, &[])
    }

    /// Start an array. Follow with exactly `count` items.
    pub fn array(&mut self, count: usize) -> Result<()> {
        self.write(ARRAY, count as u64, &[])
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

    fn advance(&mut self, rest: &'a [u8], children: Option<usize>) -> Result<()> {
        self.items.accept(children, rest.len(), Error::Truncated)?;
        self.input = rest;
        Ok(())
    }

    /// Read an unsigned integer.
    pub fn uint(&mut self) -> Result<u64> {
        let (value, rest) = argument(self.input, UINT)?;
        self.advance(rest, None)?;
        Ok(value)
    }

    /// Read an array header. Read the returned number of items next.
    pub fn array(&mut self) -> Result<usize> {
        let (count, rest) = length(self.input, ARRAY)?;
        self.advance(rest, Some(count))?;
        Ok(count)
    }

    fn string(&self, kind: u8) -> Result<(&'a [u8], &'a [u8])> {
        let (len, rest) = length(self.input, kind)?;
        rest.split_at_checked(len).ok_or(Error::Truncated)
    }

    /// Borrow an opaque byte string.
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let (data, rest) = self.string(BYTES)?;
        self.advance(rest, None)?;
        Ok(data)
    }

    /// Validate and borrow a UTF-8 text string.
    pub fn text(&mut self) -> Result<&'a str> {
        let (data, rest) = self.string(TEXT)?;
        let text = core::str::from_utf8(data).map_err(|_| Error::InvalidUtf8)?;
        self.advance(rest, None)?;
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
        self.advance(rest, None)?;
        Ok(value)
    }

    /// Read null.
    pub fn null(&mut self) -> Result<()> {
        let (&first, rest) = self.input.split_first().ok_or(Error::Truncated)?;
        if first != NULL {
            return Err(Error::UnexpectedType);
        }
        self.advance(rest, None)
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
