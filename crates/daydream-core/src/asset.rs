//! Reader for the DDA container written by `tools/assets/pack.py`.

use std::collections::HashMap;
use std::io::Read;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, Result};

const MAX_BODY: usize = 256 << 20;

#[derive(Deserialize)]
struct Entry {
    dtype: String,
    shape: Vec<usize>,
    offset: usize,
}

#[derive(Deserialize)]
struct Header {
    meta: serde_json::Value,
    arrays: HashMap<String, Entry>,
}

pub struct Pack {
    name: String,
    header: Header,
    body: Vec<u8>,
}

/// Element types stored in a pack, little endian.
pub trait Element: Sized + Copy {
    const NAME: &'static str;
    const SIZE: usize;
    fn read(bytes: &[u8]) -> Self;
}

macro_rules! element {
    ($t:ty, $name:literal) => {
        impl Element for $t {
            const NAME: &'static str = $name;
            const SIZE: usize = size_of::<$t>();
            fn read(bytes: &[u8]) -> Self {
                Self::from_le_bytes(bytes.try_into().expect("chunk has the element size"))
            }
        }
    };
}
element!(u8, "u1");
element!(u16, "u2");
element!(u32, "u4");
element!(i16, "i2");
element!(f32, "f4");

impl Pack {
    pub fn parse(name: &str, bytes: &[u8]) -> Result<Self> {
        let bad = |why: &str| Error::Asset(name.to_owned(), why.to_owned());
        if bytes.len() < 12 || &bytes[..4] != b"DDA1" {
            return Err(bad("not a DDA file"));
        }
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes")) as usize;
        let (header_len, body_len) = (word(4), word(8));
        let data = bytes.get(12 + header_len..).ok_or_else(|| bad("truncated header"))?;
        let header = serde_json::from_slice(&bytes[12..12 + header_len]).map_err(|e| bad(&e.to_string()))?;
        if body_len > MAX_BODY {
            return Err(bad("body too large"));
        }
        let mut body = Vec::with_capacity(body_len);
        flate2::read::ZlibDecoder::new(data).take(body_len as u64 + 1).read_to_end(&mut body)?;
        if body.len() != body_len {
            return Err(bad("body length mismatch"));
        }
        Ok(Self { name: name.to_owned(), header, body })
    }

    pub fn meta<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_value(self.header.meta.clone()).map_err(|e| Error::Asset(self.name.clone(), e.to_string()))
    }

    pub fn array<T: Element>(&self, name: &str) -> Result<Vec<T>> {
        let bad = |why: &str| Error::Asset(self.name.clone(), format!("array {name}: {why}"));
        let entry = self.header.arrays.get(name).ok_or_else(|| bad("missing"))?;
        if entry.dtype != T::NAME {
            return Err(bad("unexpected element type"));
        }
        let len = entry.shape.iter().product::<usize>() * T::SIZE;
        let raw = self.body.get(entry.offset..entry.offset + len).ok_or_else(|| bad("out of bounds"))?;
        Ok(raw.chunks_exact(T::SIZE).map(T::read).collect())
    }

    /// An array whose rows are fixed-size tuples.
    pub fn rows<T: Element, const N: usize>(&self, name: &str) -> Result<Vec<[T; N]>> {
        let flat = self.array::<T>(name)?;
        if flat.len() % N != 0 {
            return Err(Error::Asset(self.name.clone(), format!("array {name}: rows are not {N} wide")));
        }
        Ok(flat.chunks_exact(N).map(|c| c.try_into().expect("chunk has N items")).collect())
    }
}
