// SPDX-License-Identifier: CC0-1.0

//! Iterator that converts hex to bytes.

use core::borrow::Borrow;
use core::convert::TryInto;
use core::iter::FusedIterator;
use core::str;
#[cfg(feature = "std")]
use std::io;

#[cfg(feature = "alloc")]
use crate::alloc::vec::Vec;
use crate::error::{InvalidCharError, OddLengthStringError};
use crate::{Case, Char, Table};

/// Iterator over bytes decoded from a hex string slice.
///
/// This is an iterator type returned when decoding a `&str` of hex digits. Each pair of hex
/// characters is decoded into one byte.
///
/// Use [`HexToBytesIter`] if you need an iterator that is generic over the source of hex digit
/// pairs.
#[derive(Debug, Clone)]
pub struct HexSliceToBytesIter<'a>(HexToBytesIter<HexDigitsIter<'a>>);

impl<'a> HexSliceToBytesIter<'a> {
    /// Constructs a new [`HexSliceToBytesIter`] from a string slice.
    ///
    /// # Errors
    ///
    /// If the input string is of odd length.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "std")] {
    /// # use hex_conservative::HexSliceToBytesIter;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let bytes: Vec<u8> = HexSliceToBytesIter::new("deadbeef")?
    ///     .collect::<Result<_, _>>()?;
    /// assert_eq!(bytes, [0xde, 0xad, 0xbe, 0xef]);
    /// # Ok(())
    /// # }
    /// # }
    /// ```
    #[inline]
    pub fn new(s: &'a str) -> Result<Self, OddLengthStringError> {
        HexToBytesIter::new(s).map(Self)
    }
}

impl Iterator for HexSliceToBytesIter<'_> {
    type Item = Result<u8, InvalidCharError>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> { self.0.next() }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) { self.0.size_hint() }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> { self.0.nth(n) }
}

impl DoubleEndedIterator for HexSliceToBytesIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> { self.0.next_back() }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> { self.0.nth_back(n) }
}

impl ExactSizeIterator for HexSliceToBytesIter<'_> {}

impl FusedIterator for HexSliceToBytesIter<'_> {}

#[cfg(feature = "std")]
impl io::Read for HexSliceToBytesIter<'_> {
    #[inline]
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { self.0.read(buf) }
}

/// Iterator yielding bytes decoded from an iterator of pairs of hex digits.
///
/// This type is intentionally low-level. It operates on an iterator of character pairs, each
/// represented as a `[u8; 2]`. If you already have a `&str`, use [`HexSliceToBytesIter`] instead.
///
/// This iterator is not fused unless the underlying iterator is. If the underlying iterator does
/// not implement the [`FusedIterator`](core::iter::FusedIterator) trait, once
/// [`HexToBytesIter::next`] returns `None`, further calls may panic or otherwise behave
/// arbitrarily, regardless of what the underlying iterator is documented to do.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HexToBytesIter<I>
where
    I: Iterator<Item = [u8; 2]>,
{
    iter: I,
    /// Number of (high, low) char pairs consumed from the front.
    front_pos: usize,
    /// Front error held back by `read` so the bytes decoded before it can be returned first.
    pending_err: Option<(u8, usize)>,
}

impl<'a> HexToBytesIter<HexDigitsIter<'a>> {
    /// Constructs a new `HexToBytesIter` from a string slice.
    ///
    /// # Errors
    ///
    /// If the input string is of odd length.
    #[inline]
    pub(crate) fn new(s: &'a str) -> Result<Self, OddLengthStringError> {
        if s.len() % 2 != 0 {
            Err(OddLengthStringError { len: s.len() })
        } else {
            Ok(Self::new_unchecked(s))
        }
    }

    #[inline]
    pub(crate) fn new_unchecked(s: &'a str) -> Self {
        Self::from_pairs(HexDigitsIter::new_unchecked(s.as_bytes()))
    }

    /// Writes all the bytes yielded by this `HexToBytesIter` to the provided slice.
    ///
    /// Stops writing if this `HexToBytesIter` yields an `InvalidCharError`.
    ///
    /// # Panics
    ///
    /// Panics if the length of this `HexToBytesIter` is not equal to the length of the provided
    /// slice.
    pub(crate) fn drain_to_slice(self, buf: &mut [u8]) -> Result<(), InvalidCharError> {
        assert_eq!(self.len(), buf.len());
        let mut ptr = buf.as_mut_ptr();
        for byte in self {
            // SAFETY: for loop iterates `len` times, and `buf` has length `len`
            unsafe {
                core::ptr::write(ptr, byte?);
                ptr = ptr.add(1);
            }
        }
        Ok(())
    }

    /// Writes all the bytes yielded by this `HexToBytesIter` to a `Vec<u8>`.
    ///
    /// This is equivalent to the combinator chain `iter().map().collect()` but was found by
    /// benchmarking to be faster.
    #[cfg(feature = "alloc")]
    pub(crate) fn drain_to_vec(self) -> Result<Vec<u8>, InvalidCharError> {
        let len = self.len();
        let mut ret = Vec::with_capacity(len);
        let mut ptr = ret.as_mut_ptr();
        for byte in self {
            // SAFETY: for loop iterates `len` times, and `ret` has a capacity of at least `len`
            unsafe {
                // docs: "`core::ptr::write` is appropriate for initializing uninitialized memory"
                core::ptr::write(ptr, byte?);
                ptr = ptr.add(1);
            }
        }
        // SAFETY: `len` elements have been initialized, and `ret` has a capacity of at least `len`
        unsafe {
            ret.set_len(len);
        }
        Ok(ret)
    }
}

impl<I> HexToBytesIter<I>
where
    I: Iterator<Item = [u8; 2]> + ExactSizeIterator,
{
    /// Constructs a custom hex decoding iterator from another iterator.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "std")] {
    /// # use hex_conservative::HexToBytesIter;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let hex_digits: Vec<u8> = b"deadbeef".iter().copied().collect();
    /// let pairs = hex_digits.chunks_exact(2).map(|c| [c[0], c[1]]);
    /// let decoded: Vec<u8> = HexToBytesIter::from_pairs(pairs)
    ///     .collect::<Result<_, _>>()?;
    /// assert_eq!(decoded, [0xde, 0xad, 0xbe, 0xef]);
    /// # Ok(())
    /// # }
    /// # }
    /// ```
    #[inline]
    pub fn from_pairs(iter: I) -> Self { Self { front_pos: 0, iter, pending_err: None } }
}

impl<I> Iterator for HexToBytesIter<I>
where
    I: Iterator<Item = [u8; 2]> + ExactSizeIterator,
{
    type Item = Result<u8, InvalidCharError>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> { self.nth(0) }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let (min, max) = self.iter.size_hint();
        let pending = usize::from(self.pending_err.is_some());
        (min.saturating_add(pending), max.and_then(|max| max.checked_add(pending)))
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        let n = match self.pending_err.take() {
            Some((invalid, pos)) if n == 0 => return Some(Err(InvalidCharError { invalid, pos })),
            Some(_) => n - 1,
            None => n,
        };
        let [hi, lo] = self.iter.nth(n)?;
        let pos = self.front_pos.saturating_add(n).saturating_mul(2);
        self.front_pos = self.front_pos.saturating_add(n).saturating_add(1);
        Some(hex_chars_to_byte(hi, lo).map_err(|(c, is_high)| InvalidCharError {
            invalid: c,
            pos: if is_high { pos } else { pos.saturating_add(1) },
        }))
    }
}

impl<I> DoubleEndedIterator for HexToBytesIter<I>
where
    I: Iterator<Item = [u8; 2]> + DoubleEndedIterator + ExactSizeIterator,
{
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> { self.nth_back(0) }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if self.pending_err.is_some() && n >= self.iter.len() {
            let len = self.iter.len();
            let _ = self.iter.nth_back(n);
            let (invalid, pos) = self.pending_err.take()?;
            return if n == len { Some(Err(InvalidCharError { invalid, pos })) } else { None };
        }
        let [hi, lo] = self.iter.nth_back(n)?;
        let pos = (self.front_pos + self.iter.len()).saturating_mul(2);
        Some(hex_chars_to_byte(hi, lo).map_err(|(c, is_high)| InvalidCharError {
            invalid: c,
            pos: if is_high { pos } else { pos.saturating_add(1) },
        }))
    }
}

impl<I> ExactSizeIterator for HexToBytesIter<I> where I: Iterator<Item = [u8; 2]> + ExactSizeIterator
{}

impl<I> FusedIterator for HexToBytesIter<I> where
    I: Iterator<Item = [u8; 2]> + ExactSizeIterator + FusedIterator
{
}

#[cfg(feature = "std")]
impl<I> io::Read for HexToBytesIter<I>
where
    I: Iterator<Item = [u8; 2]> + ExactSizeIterator + FusedIterator,
{
    /// Reads decoded bytes into `buf`.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidData`] if the next pair is not valid hex. If bytes were
    /// decoded before the invalid pair, they are returned first and the error is returned by the
    /// next call.
    #[inline]
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut bytes_read = 0usize;
        for dst in buf {
            match self.next() {
                Some(Ok(src)) => {
                    *dst = src;
                    bytes_read += 1;
                }
                Some(Err(e)) if bytes_read == 0 =>
                    return Err(io::Error::new(io::ErrorKind::InvalidData, e)),
                Some(Err(e)) => {
                    self.pending_err = Some((e.invalid, e.pos));
                    break;
                }
                None => break,
            }
        }
        Ok(bytes_read)
    }
}

/// An internal iterator returning hex digits from a string.
///
/// Generally you shouldn't need to refer to this or bother with it and just use
/// [`HexToBytesIter::new`] consuming the returned value and use `HexSliceToBytesIter` if you need
/// to refer to the iterator in your types.
#[derive(Debug, Clone)]
pub struct HexDigitsIter<'a> {
    // Invariant: the length of the chunks is 2.
    // Technically, this is `iter::Map` but we can't use it because fn is anonymous.
    // We can swap this for actual `ArrayChunks` once it's stable.
    iter: core::slice::ChunksExact<'a, u8>,
}

impl<'a> HexDigitsIter<'a> {
    #[inline]
    fn new_unchecked(digits: &'a [u8]) -> Self { Self { iter: digits.chunks_exact(2) } }
}

impl Iterator for HexDigitsIter<'_> {
    type Item = [u8; 2];

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|digits| digits.try_into().expect("HexDigitsIter invariant"))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) { self.iter.size_hint() }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.iter.nth(n).map(|digits| digits.try_into().expect("HexDigitsIter invariant"))
    }
}

impl DoubleEndedIterator for HexDigitsIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|digits| digits.try_into().expect("HexDigitsIter invariant"))
    }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.iter.nth_back(n).map(|digits| digits.try_into().expect("HexDigitsIter invariant"))
    }
}

impl ExactSizeIterator for HexDigitsIter<'_> {}

impl core::iter::FusedIterator for HexDigitsIter<'_> {}

/// `hi` and `lo` are bytes representing hex characters.
///
/// Returns the valid byte or the invalid input byte and a bool indicating error for `hi` or `lo`.
fn hex_chars_to_byte(hi: u8, lo: u8) -> Result<u8, (u8, bool)> {
    let hih = decode_nibble(hi).ok_or((hi, true))?;
    let loh = decode_nibble(lo).ok_or((lo, false))?;
    Ok((hih << 4) | loh)
}

#[inline]
fn decode_nibble(b: u8) -> Option<u8> {
    const INVALID: u8 = 0xFF;
    static TABLE: [u8; 256] = {
        let mut table = [INVALID; 256];
        let mut i = 0;
        while i < 10 {
            table[b'0' as usize + i] = i as u8;
            i += 1;
        }
        let mut i = 0;
        while i < 6 {
            table[b'a' as usize + i] = 10 + i as u8;
            table[b'A' as usize + i] = 10 + i as u8;
            i += 1;
        }
        table
    };
    match TABLE[usize::from(b)] {
        INVALID => None,
        nibble => Some(nibble),
    }
}

/// Iterator over bytes which encodes the bytes and yields `[Char; 2]` pairs of hex characters.
///
/// Each call to [`Iterator::next`] consumes one byte and returns the two hex digits that encode
/// it as `[high_nibble, low_nibble]`.
///
/// If you want to yield a stream of [`Char`] only, call [`flatten`].
///
/// # Examples
///
/// ```
/// # #[cfg(feature = "alloc")]
/// # {
/// use hex_conservative::{BytesToHexIter, Case};
///
/// let bytes = [0xde, 0xad, 0xbe, 0xef].into_iter();
/// let hex_string: String =
///     BytesToHexIter::new(bytes, Case::Lower).flatten().map(char::from).collect();
/// assert_eq!(hex_string, "deadbeef");
/// # }
///```
///
/// [`flatten`]: Iterator::flatten
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BytesToHexIter<I>
where
    I: Iterator,
    I::Item: Borrow<u8>,
{
    /// The iterator whose next byte will be encoded to yield hex characters.
    iter: I,
    /// The byte-to-hex conversion table.
    table: &'static Table,
}

impl<I> BytesToHexIter<I>
where
    I: Iterator,
    I::Item: Borrow<u8>,
{
    /// Constructs a `BytesToHexIter` that will yield hex character pairs in the given case from a
    /// byte iterator.
    pub fn new(iter: I, case: Case) -> BytesToHexIter<I> { Self { iter, table: case.table() } }
}

impl<I> Iterator for BytesToHexIter<I>
where
    I: Iterator,
    I::Item: Borrow<u8>,
{
    type Item = [Char; 2];

    #[inline]
    fn next(&mut self) -> Option<[Char; 2]> {
        self.iter.next().map(|b| self.table.byte_to_hex_chars(*b.borrow()))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) { self.iter.size_hint() }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<[Char; 2]> {
        self.iter.nth(n).map(|b| self.table.byte_to_hex_chars(*b.borrow()))
    }
}

impl<I> DoubleEndedIterator for BytesToHexIter<I>
where
    I: DoubleEndedIterator,
    I::Item: Borrow<u8>,
{
    #[inline]
    fn next_back(&mut self) -> Option<[Char; 2]> {
        self.iter.next_back().map(|b| self.table.byte_to_hex_chars(*b.borrow()))
    }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<[Char; 2]> {
        self.iter.nth_back(n).map(|b| self.table.byte_to_hex_chars(*b.borrow()))
    }
}

impl<I> ExactSizeIterator for BytesToHexIter<I>
where
    I: ExactSizeIterator,
    I::Item: Borrow<u8>,
{
    #[inline]
    fn len(&self) -> usize { self.iter.len() }
}

impl<I> FusedIterator for BytesToHexIter<I>
where
    I: FusedIterator,
    I::Item: Borrow<u8>,
{
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "alloc")]
    use alloc::string::String;

    use super::*;

    fn nth_slow<I: Iterator>(iter: &mut I, n: usize) -> Option<I::Item> {
        for _ in 0..n {
            iter.next()?;
        }
        iter.next()
    }

    fn nth_back_slow<I: DoubleEndedIterator>(iter: &mut I, n: usize) -> Option<I::Item> {
        for _ in 0..n {
            iter.next_back()?;
        }
        iter.next_back()
    }

    #[test]
    fn encode_byte() {
        assert_eq!(Table::LOWER.byte_to_chars(0x00), ['0', '0']);
        assert_eq!(Table::LOWER.byte_to_chars(0x0a), ['0', 'a']);
        assert_eq!(Table::LOWER.byte_to_chars(0xad), ['a', 'd']);
        assert_eq!(Table::LOWER.byte_to_chars(0xff), ['f', 'f']);

        assert_eq!(Table::UPPER.byte_to_chars(0x00), ['0', '0']);
        assert_eq!(Table::UPPER.byte_to_chars(0x0a), ['0', 'A']);
        assert_eq!(Table::UPPER.byte_to_chars(0xad), ['A', 'D']);
        assert_eq!(Table::UPPER.byte_to_chars(0xff), ['F', 'F']);

        let mut buf = [0u8; 2];
        assert_eq!(Table::LOWER.byte_to_str(&mut buf, 0x00), "00");
        assert_eq!(Table::LOWER.byte_to_str(&mut buf, 0x0a), "0a");
        assert_eq!(Table::LOWER.byte_to_str(&mut buf, 0xad), "ad");
        assert_eq!(Table::LOWER.byte_to_str(&mut buf, 0xff), "ff");

        assert_eq!(Table::UPPER.byte_to_str(&mut buf, 0x00), "00");
        assert_eq!(Table::UPPER.byte_to_str(&mut buf, 0x0a), "0A");
        assert_eq!(Table::UPPER.byte_to_str(&mut buf, 0xad), "AD");
        assert_eq!(Table::UPPER.byte_to_str(&mut buf, 0xff), "FF");
    }

    #[test]
    fn decode_iter_forward() {
        let hex = "deadbeef";
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for (i, b) in HexToBytesIter::new(hex).unwrap().enumerate() {
            assert_eq!(b.unwrap(), bytes[i]);
        }

        let mut iter = HexToBytesIter::new(hex).unwrap();
        for i in (0..=bytes.len()).rev() {
            assert_eq!(iter.len(), i);
            let _ = iter.next();
        }
    }

    #[test]
    fn decode_iter_backward() {
        let hex = "deadbeef";
        let bytes = [0xef, 0xbe, 0xad, 0xde];

        for (i, b) in HexToBytesIter::new(hex).unwrap().rev().enumerate() {
            assert_eq!(b.unwrap(), bytes[i]);
        }

        let mut iter = HexToBytesIter::new(hex).unwrap().rev();
        for i in (0..=bytes.len()).rev() {
            assert_eq!(iter.len(), i);
            let _ = iter.next();
        }
    }

    #[test]
    fn hex_to_digits_size_hint() {
        let hex = "deadbeef";
        let iter = HexDigitsIter::new_unchecked(hex.as_bytes());
        // HexDigitsIter yields two digits at a time `[u8; 2]`.
        assert_eq!(iter.size_hint(), (4, Some(4)));
    }

    #[test]
    fn hex_to_bytes_size_hint() {
        let hex = "deadbeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        assert_eq!(iter.size_hint(), (4, Some(4)));
    }

    #[test]
    fn hex_to_bytes_slice_drain() {
        let hex = "deadbeef";
        let want = [0xde, 0xad, 0xbe, 0xef];
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [0u8; 4];
        iter.drain_to_slice(&mut got).unwrap();
        assert_eq!(got, want);

        let hex = "";
        let want: [u8; 0] = [];
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [];
        iter.drain_to_slice(&mut got).unwrap();
        assert_eq!(got, want);
    }

    #[test]
    #[should_panic]
    // Don't test panic message because it is from `debug_assert`.
    #[allow(clippy::should_panic_without_expect)]
    fn hex_to_bytes_slice_drain_panic_empty() {
        let hex = "deadbeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [];
        iter.drain_to_slice(&mut got).unwrap();
    }

    #[test]
    #[should_panic]
    // Don't test panic message because it is from `debug_assert`.
    #[allow(clippy::should_panic_without_expect)]
    fn hex_to_bytes_slice_drain_panic_too_small() {
        let hex = "deadbeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [0u8; 3];
        iter.drain_to_slice(&mut got).unwrap();
    }

    #[test]
    #[should_panic]
    // Don't test panic message because it is from `debug_assert`.
    #[allow(clippy::should_panic_without_expect)]
    fn hex_to_bytes_slice_drain_panic_too_big() {
        let hex = "deadbeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [0u8; 5];
        iter.drain_to_slice(&mut got).unwrap();
    }

    #[test]
    fn hex_to_bytes_slice_drain_first_char_error() {
        let hex = "geadbeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [0u8; 4];
        assert_eq!(
            iter.drain_to_slice(&mut got).unwrap_err(),
            InvalidCharError { invalid: b'g', pos: 0 }
        );
    }

    #[test]
    fn hex_to_bytes_slice_drain_middle_char_error() {
        let hex = "deadgeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [0u8; 4];
        assert_eq!(
            iter.drain_to_slice(&mut got).unwrap_err(),
            InvalidCharError { invalid: b'g', pos: 4 }
        );
    }

    #[test]
    fn hex_to_bytes_slice_drain_end_char_error() {
        let hex = "deadbeeg";
        let iter = HexToBytesIter::new_unchecked(hex);
        let mut got = [0u8; 4];
        assert_eq!(
            iter.drain_to_slice(&mut got).unwrap_err(),
            InvalidCharError { invalid: b'g', pos: 7 }
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_to_bytes_vec_drain() {
        let hex = "deadbeef";
        let want = [0xde, 0xad, 0xbe, 0xef];
        let iter = HexToBytesIter::new_unchecked(hex);
        let got = iter.drain_to_vec().unwrap();
        assert_eq!(got, want);

        let hex = "";
        let iter = HexToBytesIter::new_unchecked(hex);
        let got = iter.drain_to_vec().unwrap();
        assert!(got.is_empty());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_to_bytes_vec_drain_first_char_error() {
        let hex = "geadbeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        assert_eq!(iter.drain_to_vec().unwrap_err(), InvalidCharError { invalid: b'g', pos: 0 });
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_to_bytes_vec_drain_middle_char_error() {
        let hex = "deadgeef";
        let iter = HexToBytesIter::new_unchecked(hex);
        assert_eq!(iter.drain_to_vec().unwrap_err(), InvalidCharError { invalid: b'g', pos: 4 });
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_to_bytes_vec_drain_end_char_error() {
        let hex = "deadbeeg";
        let iter = HexToBytesIter::new_unchecked(hex);
        assert_eq!(iter.drain_to_vec().unwrap_err(), InvalidCharError { invalid: b'g', pos: 7 });
    }

    #[test]
    fn decode_error_pos_after_next_back() {
        let mut iter = HexToBytesIter::new("geadbeef").unwrap();
        iter.next_back().unwrap().unwrap();
        assert_eq!(iter.next().unwrap().unwrap_err(), InvalidCharError { invalid: b'g', pos: 0 },);
    }

    #[test]
    fn decode_error_pos_after_next() {
        let mut iter = HexToBytesIter::new("deadbeGf").unwrap();
        iter.next().unwrap().unwrap();
        assert_eq!(
            iter.next_back().unwrap().unwrap_err(),
            InvalidCharError { invalid: b'G', pos: 6 },
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn encode_iter() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];
        let lower_want = "deadbeef";
        let upper_want = "DEADBEEF";

        let lower_got: String =
            BytesToHexIter::new(bytes.iter(), Case::Lower).flatten().map(char::from).collect();
        assert_eq!(lower_got, lower_want);
        let upper_got: String =
            BytesToHexIter::new(bytes.iter(), Case::Upper).flatten().map(char::from).collect();
        assert_eq!(upper_got, upper_want);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn encode_iter_backwards() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];
        // .rev().flatten() yields pairs in reverse byte order but each pair remains [high, low].
        let lower_want = "efbeadde";
        let upper_want = "EFBEADDE";

        let lower_got: String = BytesToHexIter::new(bytes.iter(), Case::Lower)
            .rev()
            .flatten()
            .map(char::from)
            .collect();
        assert_eq!(lower_got, lower_want);
        let upper_got: String = BytesToHexIter::new(bytes.iter(), Case::Upper)
            .rev()
            .flatten()
            .map(char::from)
            .collect();
        assert_eq!(upper_got, upper_want);

        // .flatten().rev() yields pairs in reverse byte order and each pair becomes [low, high].
        let lower_want = "feebdaed";
        let upper_want = "FEEBDAED";

        let lower_got: String = BytesToHexIter::new(bytes.iter(), Case::Lower)
            .flatten()
            .rev()
            .map(char::from)
            .collect();
        assert_eq!(lower_got, lower_want);
        let upper_got: String = BytesToHexIter::new(bytes.iter(), Case::Upper)
            .flatten()
            .rev()
            .map(char::from)
            .collect();
        assert_eq!(upper_got, upper_want);
    }

    #[test]
    fn encode_iter_nth() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for n in 0..=bytes.len() + 1 {
            let mut got = BytesToHexIter::new(bytes.iter(), Case::Lower);
            let mut want = BytesToHexIter::new(bytes.iter(), Case::Lower);

            assert_eq!(got.nth(n), nth_slow(&mut want, n));
            assert_eq!(got.len(), want.len());
            assert!(got.eq(want));
        }
    }

    #[test]
    fn encode_iter_nth_after_next_back() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for n in 0..=bytes.len() {
            let mut got = BytesToHexIter::new(bytes.iter(), Case::Lower);
            let mut want = BytesToHexIter::new(bytes.iter(), Case::Lower);

            assert_eq!(got.next_back(), want.next_back());
            assert_eq!(got.nth(n), nth_slow(&mut want, n));
            assert_eq!(got.len(), want.len());
            assert!(got.eq(want));
        }
    }

    #[test]
    fn encode_iter_nth_after_next() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for n in 0..=bytes.len() {
            let mut got = BytesToHexIter::new(bytes.iter(), Case::Lower);
            let mut want = BytesToHexIter::new(bytes.iter(), Case::Lower);

            assert_eq!(got.next(), want.next());
            assert_eq!(got.nth(n), nth_slow(&mut want, n));
            assert_eq!(got.len(), want.len());
            assert!(got.eq(want));
        }
    }

    #[test]
    fn encode_iter_nth_back() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for n in 0..=bytes.len() + 1 {
            let mut got = BytesToHexIter::new(bytes.iter(), Case::Lower);
            let mut want = BytesToHexIter::new(bytes.iter(), Case::Lower);

            assert_eq!(got.nth_back(n), nth_back_slow(&mut want, n));
            assert_eq!(got.len(), want.len());
            assert!(got.eq(want));
        }
    }

    #[test]
    fn encode_iter_nth_back_after_next() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for n in 0..=bytes.len() {
            let mut got = BytesToHexIter::new(bytes.iter(), Case::Lower);
            let mut want = BytesToHexIter::new(bytes.iter(), Case::Lower);

            assert_eq!(got.next(), want.next());
            assert_eq!(got.nth_back(n), nth_back_slow(&mut want, n));
            assert_eq!(got.len(), want.len());
            assert!(got.eq(want));
        }
    }

    #[test]
    fn encode_iter_nth_back_after_next_back() {
        let bytes = [0xde, 0xad, 0xbe, 0xef];

        for n in 0..=bytes.len() {
            let mut got = BytesToHexIter::new(bytes.iter(), Case::Lower);
            let mut want = BytesToHexIter::new(bytes.iter(), Case::Lower);

            assert_eq!(got.next_back(), want.next_back());
            assert_eq!(got.nth_back(n), nth_back_slow(&mut want, n));
            assert_eq!(got.len(), want.len());
            assert!(got.eq(want));
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn roundtrip_forward() {
        let lower_want = "deadbeefcafebabe";
        let upper_want = "DEADBEEFCAFEBABE";
        let lower_bytes_iter = HexToBytesIter::new(lower_want).unwrap().map(|res| res.unwrap());
        let lower_got: String =
            BytesToHexIter::new(lower_bytes_iter, Case::Lower).flatten().map(char::from).collect();
        assert_eq!(lower_got, lower_want);
        let upper_bytes_iter = HexToBytesIter::new(upper_want).unwrap().map(|res| res.unwrap());
        let upper_got: String =
            BytesToHexIter::new(upper_bytes_iter, Case::Upper).flatten().map(char::from).collect();
        assert_eq!(upper_got, upper_want);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn roundtrip_backward() {
        let lower_want = "deadbeefcafebabe";
        let upper_want = "DEADBEEFCAFEBABE";
        let lower_bytes_iter =
            HexToBytesIter::new(lower_want).unwrap().rev().map(|res| res.unwrap());
        let lower_got: String = BytesToHexIter::new(lower_bytes_iter, Case::Lower)
            .rev()
            .flatten()
            .map(char::from)
            .collect();
        assert_eq!(lower_got, lower_want);
        let upper_bytes_iter =
            HexToBytesIter::new(upper_want).unwrap().rev().map(|res| res.unwrap());
        let upper_got: String = BytesToHexIter::new(upper_bytes_iter, Case::Upper)
            .rev()
            .flatten()
            .map(char::from)
            .collect();
        assert_eq!(upper_got, upper_want);
    }

    #[test]
    #[cfg(feature = "std")]
    fn hex_to_bytes_iter_read() {
        use std::io::Read;

        let hex = "deadbeef";
        let mut iter = HexToBytesIter::new(hex).unwrap();
        let mut buf = [0u8; 4];
        let bytes_read = iter.read(&mut buf).unwrap();
        assert_eq!(bytes_read, 4);
        assert_eq!(buf, [0xde, 0xad, 0xbe, 0xef]);

        let hex = "deadbeef";
        let mut iter = HexToBytesIter::new(hex).unwrap();
        let mut buf = [0u8; 2];
        let bytes_read = iter.read(&mut buf).unwrap();
        assert_eq!(bytes_read, 2);
        assert_eq!(buf, [0xde, 0xad]);

        let hex = "deadbeef";
        let mut iter = HexToBytesIter::new(hex).unwrap();
        let mut buf = [0u8; 6];
        let bytes_read = iter.read(&mut buf).unwrap();
        assert_eq!(bytes_read, 4);
        assert_eq!(buf[..4], [0xde, 0xad, 0xbe, 0xef]);

        let hex = "deadbeefXX";
        let mut iter = HexToBytesIter::new(hex).unwrap();
        let mut buf = [0u8; 6];
        let bytes_read = iter.read(&mut buf).unwrap();
        assert_eq!(bytes_read, 4);
        assert_eq!(buf[..4], [0xde, 0xad, 0xbe, 0xef]);
        let err = iter.read(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    #[cfg(feature = "std")]
    fn hex_to_bytes_iter_read_keeps_pending_error() {
        use std::io::Read;

        let mut buf = [0u8; 16];

        let mut iter = HexToBytesIter::new("410azz420a").unwrap();
        assert_eq!(iter.read(&mut buf).unwrap(), 2);
        assert_eq!(buf[..2], *b"A\n");
        assert_eq!(iter.len(), 3);
        assert_eq!(iter.next().unwrap().unwrap_err().pos(), 4);
        assert_eq!(iter.read(&mut buf).unwrap(), 2);
        assert_eq!(buf[..2], *b"B\n");

        let mut iter = HexToBytesIter::new("41zz42").unwrap();
        assert_eq!(iter.read(&mut buf).unwrap(), 1);
        assert_eq!(iter.next_back().unwrap().unwrap(), b'B');
        assert_eq!(iter.next_back().unwrap().unwrap_err().pos(), 2);
        assert!(iter.next_back().is_none());

        let mut iter = HexToBytesIter::new("41zz42").unwrap();
        assert_eq!(iter.read(&mut buf).unwrap(), 1);
        assert_eq!(iter.nth(1).unwrap().unwrap(), b'B');
        assert_eq!(iter.len(), 0);
    }
}
