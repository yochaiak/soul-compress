use crate::{invalid, BLOCK_BYTES};
use soul_runtime::Scope;
use std::io;

const RECORD_BYTES: usize = 16;
const CHANNEL_STEPS: usize = 16;
const _: () = assert!(CHANNEL_STEPS <= soul_runtime::STEPS);
pub(crate) const PACKED_BYTES: usize = BLOCK_BYTES / RECORD_BYTES / 8;

pub(crate) fn packed_len(decoded_len: usize) -> Option<usize> {
    if decoded_len == 0 || !decoded_len.is_multiple_of(RECORD_BYTES) {
        return None;
    }
    Some((decoded_len / RECORD_BYTES).div_ceil(8))
}

pub(crate) fn encode<'a>(source: &[u8], packed: &'a mut [u8]) -> Option<&'a [u8]> {
    let len = packed_len(source.len())?;
    let packed = &mut packed[..len];
    packed.fill(0);

    let mut channel = Scope::default();
    for (index, wanted) in source.chunks_exact(RECORD_BYTES).enumerate() {
        if index % CHANNEL_STEPS == 0 {
            channel = Scope::default();
        }

        let mut negative = channel;
        if negative.push(false).is_ok() && record(&negative).ok()?.as_slice() == wanted {
            channel = negative;
            continue;
        }

        channel.push(true).ok()?;
        if record(&channel).ok()?.as_slice() != wanted {
            return None;
        }
        packed[index / 8] |= 1 << (index % 8);
    }
    Some(packed)
}

pub(crate) fn decode(packed: &[u8], decoded: &mut [u8]) -> io::Result<()> {
    let records = decoded.len() / RECORD_BYTES;
    let used = records % 8;
    if used != 0 && packed[packed.len() - 1] >> used != 0 {
        return Err(invalid("nonzero Scope padding"));
    }

    let mut channel = Scope::default();
    for (index, target) in decoded.chunks_exact_mut(RECORD_BYTES).enumerate() {
        if index % CHANNEL_STEPS == 0 {
            channel = Scope::default();
        }
        let positive = (packed[index / 8] >> (index % 8)) & 1 != 0;
        channel
            .push(positive)
            .map_err(|_| invalid("Scope engine rejected replay"))?;
        target.copy_from_slice(&record(&channel)?);
    }
    Ok(())
}

fn record(channel: &Scope) -> io::Result<[u8; RECORD_BYTES]> {
    let coordinates = channel.readout();
    let first = i64::try_from(coordinates.first())
        .map_err(|_| invalid("first Scope coordinate exceeds archive precision"))?;
    let second = i64::try_from(coordinates.second())
        .map_err(|_| invalid("second Scope coordinate exceeds archive precision"))?;
    let mut bytes = [0; RECORD_BYTES];
    bytes[..8].copy_from_slice(&first.to_le_bytes());
    bytes[8..].copy_from_slice(&second.to_le_bytes());
    Ok(bytes)
}
