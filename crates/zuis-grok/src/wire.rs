//! The part of the protobuf wire format Grok's session graph uses, read by field
//! number with no schema.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

pub(crate) struct Message<'a>(Vec<(u32, Value<'a>)>);

pub(crate) fn varint(input: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        number |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(number);
        }
    }
    None
}

impl<'a> Message<'a> {
    /// `None` if the bytes are not a message.
    pub(crate) fn read(mut input: &'a [u8]) -> Option<Self> {
        let mut fields = Vec::new();
        while !input.is_empty() {
            let tag = varint(&mut input)?;
            let number = u32::try_from(tag >> 3).ok().filter(|n| *n > 0)?;
            match tag & 7 {
                0 => fields.push((number, Value::Number(varint(&mut input)?))),
                2 => {
                    let length = usize::try_from(varint(&mut input)?).ok()?;
                    let (bytes, rest) = input.split_at_checked(length)?;
                    fields.push((number, Value::Bytes(bytes)));
                    input = rest;
                }
                // Fixed sizes: nothing zuis reads has one.
                1 => input = input.get(8..)?,
                5 => input = input.get(4..)?,
                _ => return None,
            }
        }
        Some(Self(fields))
    }

    pub(crate) fn fields(&self) -> impl Iterator<Item = (u32, Value<'a>)> + '_ {
        self.0.iter().copied()
    }

    /// Every value of a repeated field, in order.
    pub(crate) fn all(&self, number: u32) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.fields().filter_map(move |(n, value)| match value {
            Value::Bytes(bytes) if n == number => Some(bytes),
            _ => None,
        })
    }

    pub(crate) fn bytes(&self, number: u32) -> Option<&'a [u8]> {
        self.all(number).next()
    }

    pub(crate) fn text(&self, number: u32) -> Option<&'a str> {
        std::str::from_utf8(self.bytes(number)?).ok()
    }

    pub(crate) fn number(&self, number: u32) -> Option<u64> {
        self.fields().find_map(|(n, value)| match value {
            Value::Number(value) if n == number => Some(value),
            _ => None,
        })
    }

    pub(crate) fn has(&self, number: u32) -> bool {
        self.fields().any(|(n, _)| n == number)
    }
}
